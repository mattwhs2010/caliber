use std::path::{Path, PathBuf};

use eframe::egui;

use crate::configuration::{Config, ThemeMode};
use crate::editor::document::{Document, DocumentId};
use crate::editor::search::{self as find_engine, StepFrom};
use crate::filesystem;
use crate::highlighting::Language;
use crate::ui::search::{FindCommand, FindState};
use crate::ui::theme;

/// Name of the main shortcut modifier, as shown in menus.
const MOD: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};
const REDO_KEYS: &str = if cfg!(target_os = "macos") {
    "Shift+Z"
} else {
    "Y"
};
/// Ctrl+H is Replace on Windows and Linux. On macOS Cmd+H hides the app, so
/// Replace is Cmd+Option+F there.
const REPLACE_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+Option+F"
} else {
    "Ctrl+H"
};
const FIND_NEXT_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+G"
} else {
    "F3"
};
const FIND_PREV_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+Shift+G"
} else {
    "Shift+F3"
};

/// Adds file type filters, except on macOS: its file panels have no filter picker,
/// so the filters would only stop the user from choosing other files.
fn with_filters(dialog: rfd::FileDialog, name: &str, extensions: &[&str]) -> rfd::FileDialog {
    if cfg!(target_os = "macos") {
        return dialog;
    }
    dialog
        .add_filter(name, extensions)
        .add_filter("All files", &["*"])
}

#[derive(Clone, Copy)]
enum Action {
    New,
    Open,
    Save,
    SaveAs,
    CloseTab,
    Quit,
}

pub struct TextEditorApp {
    config: Config,
    docs: Vec<DocumentState>,
    active: usize,
    next_id: u64,
    pending: Option<Action>,
    quit_confirmed: bool,
    error: Option<String>,
    status: String,
    last_title: String,
    font_size: f32,
    find: FindState,
}

struct DocumentState {
    doc: Document,
    /// Editable surface for egui; synced to rope-backed document on change.
    editor_text: String,
    /// Text the user chose not to save while quitting. Kept as text, so editing the
    /// document afterwards makes it ask again.
    discarded_text: Option<String>,
}

impl DocumentState {
    fn from_doc(doc: Document) -> Self {
        let editor_text = doc.buffer.text();
        Self {
            doc,
            editor_text,
            discarded_text: None,
        }
    }

    /// True if quitting now would lose changes the user has not agreed to discard.
    fn blocks_quit(&self) -> bool {
        self.doc.is_dirty() && self.discarded_text.as_ref() != Some(&self.doc.buffer.text())
    }

    fn sync_from_editor(&mut self) {
        if self.editor_text == self.doc.buffer.text() {
            return;
        }
        let new_text = normalize_to_lf(&self.editor_text);
        let old_text = self.doc.buffer.text();
        if new_text == old_text {
            self.editor_text = old_text;
            return;
        }

        let (start, old_mid_end, new_mid_end) = diff_range(&old_text, &new_text);
        let deleted = old_text[start..old_mid_end].to_string();
        let inserted = new_text[start..new_mid_end].to_string();

        let selection_before = self.doc.selection;
        let start_chars = old_text[..start].chars().count();
        let deleted_chars = deleted.chars().count();
        let inserted_chars = inserted.chars().count();

        let _ = self
            .doc
            .buffer
            .delete_range(start_chars, start_chars + deleted_chars);
        if !inserted.is_empty() {
            self.doc.buffer.insert(start_chars, &inserted);
        }
        let new_cursor = start_chars + inserted_chars;
        self.doc.selection = crate::editor::selection::Selection::collapsed(new_cursor);
        self.doc.history.push(crate::editor::history::Edit {
            start: start_chars,
            deleted,
            inserted,
            selection_before,
            selection_after: self.doc.selection,
        });

        self.editor_text = new_text;
    }

    fn sync_editor_from_doc(&mut self) {
        self.editor_text = self.doc.buffer.text();
    }
}

fn normalize_to_lf(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Returns (prefix_bytes, old_mid_end_bytes, new_mid_end_bytes).
fn diff_range(old: &str, new: &str) -> (usize, usize, usize) {
    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();
    let mut prefix = 0usize;
    let max_prefix = old_bytes.len().min(new_bytes.len());
    while prefix < max_prefix && old_bytes[prefix] == new_bytes[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let mut old_suffix = old_bytes.len();
    let mut new_suffix = new_bytes.len();
    while old_suffix > prefix
        && new_suffix > prefix
        && old_bytes[old_suffix - 1] == new_bytes[new_suffix - 1]
    {
        old_suffix -= 1;
        new_suffix -= 1;
    }
    while old_suffix < old_bytes.len() && !old.is_char_boundary(old_suffix) {
        old_suffix = (old_suffix + 1).min(old_bytes.len());
    }
    while new_suffix < new_bytes.len() && !new.is_char_boundary(new_suffix) {
        new_suffix = (new_suffix + 1).min(new_bytes.len());
    }
    let old_end = if old.is_char_boundary(old_suffix) {
        old_suffix
    } else {
        old.len()
    };
    let new_end = if new.is_char_boundary(new_suffix) {
        new_suffix
    } else {
        new.len()
    };
    (prefix, old_end.max(prefix), new_end.max(prefix))
}

/// The tab to ask about next while quitting: the active one first, then left to right.
fn next_unsaved(docs: &[DocumentState], active: usize) -> Option<usize> {
    if docs.get(active).is_some_and(DocumentState::blocks_quit) {
        return Some(active);
    }
    docs.iter().position(DocumentState::blocks_quit)
}

/// Numbers each line at the position where the editor drew it. A wrapped line takes
/// several rows and gets one number, on its first row.
fn paint_line_numbers(
    ui: &egui::Ui,
    gutter: egui::Rect,
    output: &egui::text_edit::TextEditOutput,
    font_size: f32,
) {
    let visuals = ui.visuals();
    let visible = ui.clip_rect().y_range();
    let mut line = 1usize;
    let mut starts_line = true;
    for row in &output.galley.rows {
        let y = row.rect.y_range();
        let top = output.galley_pos.y + y.min;
        if top > visible.max {
            break;
        }
        if starts_line && output.galley_pos.y + y.max >= visible.min {
            ui.painter().text(
                egui::pos2(gutter.right() - 4.0, top),
                egui::Align2::RIGHT_TOP,
                line,
                egui::FontId::monospace(font_size),
                visuals.weak_text_color(),
            );
        }
        starts_line = row.ends_with_newline;
        line += usize::from(row.ends_with_newline);
    }
    ui.painter().vline(
        gutter.right() + ui.spacing().item_spacing.x / 2.0,
        output.response.rect.y_range(),
        visuals.widgets.noninteractive.bg_stroke,
    );
}

fn editor_id(doc: DocumentId) -> egui::Id {
    egui::Id::new(("editor", doc.0))
}

fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(byte, _)| byte)
}

fn byte_to_char(text: &str, byte_index: usize) -> usize {
    text[..byte_index].chars().count()
}

/// Lays out the editor text, painting a background behind each search match.
fn layout_with_matches(
    ui: &egui::Ui,
    text: &str,
    wrap_width: f32,
    font_size: f32,
    matches: &[std::ops::Range<usize>],
    current: Option<usize>,
) -> std::sync::Arc<egui::Galley> {
    let font_id = egui::FontId::monospace(font_size);
    let color = ui.visuals().text_color();
    let plain = egui::TextFormat::simple(font_id.clone(), color);
    let (other_bg, current_bg) = if ui.visuals().dark_mode {
        (
            egui::Color32::from_rgba_unmultiplied(220, 170, 0, 70),
            egui::Color32::from_rgba_unmultiplied(255, 140, 0, 170),
        )
    } else {
        (
            egui::Color32::from_rgba_unmultiplied(255, 210, 0, 110),
            egui::Color32::from_rgba_unmultiplied(255, 140, 0, 190),
        )
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let mut last = 0;
    for (i, m) in matches.iter().enumerate() {
        // Empty matches have nothing to paint behind.
        if m.is_empty() || m.start < last {
            continue;
        }
        job.append(&text[last..m.start], 0.0, plain.clone());
        let mut format = plain.clone();
        format.background = if Some(i) == current {
            current_bg
        } else {
            other_bg
        };
        job.append(&text[m.clone()], 0.0, format);
        last = m.end;
    }
    job.append(&text[last..], 0.0, plain);
    ui.fonts(|f| f.layout_job(job))
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

impl TextEditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let config = Config::load();
        theme::apply(&cc.egui_ctx, config.theme);
        let font_size = config.font_size.clamp(10.0, 48.0);

        let mut app = Self {
            config,
            docs: Vec::new(),
            active: 0,
            next_id: 1,
            pending: None,
            quit_confirmed: false,
            error: None,
            status: "Ready".to_owned(),
            last_title: String::new(),
            font_size,
            find: FindState::default(),
        };

        if let Some(path) = initial_path {
            if let Err(e) = app.open_path(path) {
                app.error = Some(e);
            }
        }
        if app.docs.is_empty() {
            app.new_document();
        }
        app
    }

    fn alloc_id(&mut self) -> DocumentId {
        let id = DocumentId(self.next_id);
        self.next_id += 1;
        id
    }

    fn active_doc(&self) -> &DocumentState {
        &self.docs[self.active]
    }

    fn active_doc_mut(&mut self) -> &mut DocumentState {
        &mut self.docs[self.active]
    }

    fn new_document(&mut self) {
        let id = self.alloc_id();
        let doc = Document::new_empty(id);
        self.docs.push(DocumentState::from_doc(doc));
        self.active = self.docs.len() - 1;
        self.status = "New document".to_owned();
    }

    fn open_path(&mut self, path: PathBuf) -> Result<(), String> {
        if let Some((i, _)) = self
            .docs
            .iter()
            .enumerate()
            .find(|(_, d)| d.doc.path.as_ref().map(|p| p == &path).unwrap_or(false))
        {
            self.active = i;
            self.status = format!("Switched to {}", self.docs[i].doc.title());
            return Ok(());
        }

        let loaded = filesystem::load_file(&path)?;
        if loaded.lossy_utf8 {
            self.status = "Opened with UTF-8 replacement (file was not valid UTF-8)".to_owned();
        } else {
            self.status = format!("Opened {}", path.display());
        }
        let mut doc = Document::from_text(self.alloc_id(), loaded.text, Some(loaded.path.clone()));
        doc.line_ending = loaded.line_ending;
        doc.disk_signature = loaded.disk_signature;
        doc.mark_saved();
        self.config.remember_recent(&loaded.path);
        let _ = self.config.save();
        self.docs.push(DocumentState::from_doc(doc));
        self.active = self.docs.len() - 1;
        Ok(())
    }

    fn pick_open(&mut self) {
        let dialog = with_filters(
            rfd::FileDialog::new().set_title("Open file"),
            "Text / code",
            &[
                "txt", "md", "rs", "py", "js", "ts", "tsx", "json", "toml", "yaml", "yml", "html",
                "css", "sql", "ps1", "sh", "xml", "csv", "log", "cfg", "ini",
            ],
        );
        if let Some(path) = dialog.pick_file() {
            if let Err(e) = self.open_path(path) {
                self.error = Some(e);
            }
        }
    }

    fn save_active(&mut self) -> bool {
        let path = self.docs[self.active].doc.path.clone();
        match path {
            Some(path) => self.save_active_to(path),
            None => self.save_active_as(),
        }
    }

    fn save_active_as(&mut self) -> bool {
        let default_name = {
            let doc = &self.docs[self.active].doc;
            if doc.path.is_some() {
                doc.title()
            } else {
                "untitled.txt".to_owned()
            }
        };
        let mut dialog = with_filters(
            rfd::FileDialog::new().set_title("Save file"),
            "Text files",
            &["txt", "md", "log"],
        )
        .set_file_name(default_name);

        if let Some(dir) = self.docs[self.active]
            .doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
        {
            dialog = dialog.set_directory(dir);
        }

        let Some(mut path) = dialog.save_file() else {
            return false;
        };
        // Names without an extension are normal on macOS and Linux (Makefile, .bashrc).
        // Changing one here would also skip the dialog's overwrite confirmation.
        if cfg!(windows) && path.extension().is_none() {
            path.set_extension("txt");
            // The dialog only asked about the name without the extension.
            if path.exists() {
                self.error = Some(format!(
                    "{} already exists. To replace it, choose Save As and enter the full name.",
                    path.display()
                ));
                return false;
            }
        }
        self.save_active_to(path)
    }

    fn save_active_to(&mut self, path: PathBuf) -> bool {
        let state = &mut self.docs[self.active];
        state.sync_from_editor();
        // The signature describes the file this document came from, so it says nothing
        // about a different file chosen in Save As.
        let same_file = state
            .doc
            .path
            .as_ref()
            .is_some_and(|current| is_same_file(current, &path));
        let options = filesystem::saver::SaveOptions {
            expected_signature: state.doc.disk_signature.clone().filter(|_| same_file),
        };
        let text = state.doc.buffer.text();
        let eol = state.doc.line_ending;
        match filesystem::save_file(&path, &text, eol, &options) {
            Ok(result) => {
                state.doc.path = Some(result.path.clone());
                state.doc.disk_signature = result.disk_signature;
                state.doc.mark_saved();
                self.config.remember_recent(&result.path);
                let _ = self.config.save();
                self.status = format!("Saved {}", result.path.display());
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    fn request(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Save => {
                self.save_active();
            }
            Action::SaveAs => {
                self.save_active_as();
            }
            Action::New => self.new_document(),
            Action::Open => self.pick_open(),
            Action::CloseTab => self.close_active_tab(ctx),
            Action::Quit => {
                if self.any_dirty() {
                    self.begin_quit();
                } else {
                    self.quit_confirmed = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn any_dirty(&self) -> bool {
        self.docs.iter().any(|d| d.doc.is_dirty())
    }

    fn begin_quit(&mut self) {
        if matches!(self.pending, Some(Action::Quit)) {
            return;
        }
        for state in &mut self.docs {
            state.discarded_text = None;
        }
        self.pending = Some(Action::Quit);
    }

    fn close_active_tab(&mut self, ctx: &egui::Context) {
        if self.docs.len() <= 1 {
            if self.docs[0].doc.is_dirty() {
                self.pending = Some(Action::CloseTab);
                return;
            }
            self.docs[0] = DocumentState::from_doc(Document::new_empty(self.alloc_id()));
            self.status = "New document".to_owned();
            return;
        }
        if self.docs[self.active].doc.is_dirty() {
            self.pending = Some(Action::CloseTab);
            return;
        }
        self.docs.remove(self.active);
        if self.active >= self.docs.len() {
            self.active = self.docs.len() - 1;
        }
        ctx.request_repaint();
    }

    fn perform_pending(&mut self, action: Action, ctx: &egui::Context) {
        self.pending = None;
        match action {
            Action::New => self.new_document(),
            Action::Open => self.pick_open(),
            Action::Save => {
                self.save_active();
            }
            Action::SaveAs => {
                self.save_active_as();
            }
            Action::CloseTab => {
                if self.docs.len() <= 1 {
                    self.docs[0] = DocumentState::from_doc(Document::new_empty(self.alloc_id()));
                } else {
                    self.docs.remove(self.active);
                    if self.active >= self.docs.len() {
                        self.active = self.docs.len() - 1;
                    }
                }
            }
            Action::Quit => {
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        ctx.input(|input| {
            for event in &input.events {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    continue;
                };
                if !modifiers.command {
                    continue;
                }
                action = match (*key, modifiers.shift) {
                    (egui::Key::N, false) => Some(Action::New),
                    (egui::Key::O, false) => Some(Action::Open),
                    (egui::Key::S, false) => Some(Action::Save),
                    (egui::Key::S, true) => Some(Action::SaveAs),
                    (egui::Key::W, false) => Some(Action::CloseTab),
                    (egui::Key::Q, false) if cfg!(not(windows)) => Some(Action::Quit),
                    _ => None,
                };
                if action.is_some() {
                    break;
                }
            }
        });
        action
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let doc = &self.docs[self.active].doc;
        let title = format!(
            "{}{} - Caliber",
            doc.title(),
            if doc.is_dirty() { " *" } else { "" }
        );
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn ui_menu(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("File", |ui| {
                    let quit_label = if cfg!(windows) {
                        "Quit".to_owned()
                    } else {
                        format!("Quit\t{MOD}+Q")
                    };
                    if ui.button(format!("New\t{MOD}+N")).clicked() {
                        self.request(Action::New, ctx);
                        ui.close_menu();
                    }
                    if ui.button(format!("Open...\t{MOD}+O")).clicked() {
                        self.request(Action::Open, ctx);
                        ui.close_menu();
                    }
                    if ui.button(format!("Save\t{MOD}+S")).clicked() {
                        self.request(Action::Save, ctx);
                        ui.close_menu();
                    }
                    if ui.button(format!("Save As...\t{MOD}+Shift+S")).clicked() {
                        self.request(Action::SaveAs, ctx);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(format!("Close Tab\t{MOD}+W")).clicked() {
                        self.request(Action::CloseTab, ctx);
                        ui.close_menu();
                    }
                    if ui.button(quit_label).clicked() {
                        self.request(Action::Quit, ctx);
                        ui.close_menu();
                    }
                });
                ui.menu_button("Edit", |ui| {
                    if ui.button(format!("Undo\t{MOD}+Z")).clicked() {
                        self.active_doc_mut().doc.undo();
                        self.active_doc_mut().sync_editor_from_doc();
                        ui.close_menu();
                    }
                    if ui.button(format!("Redo\t{MOD}+{REDO_KEYS}")).clicked() {
                        self.active_doc_mut().doc.redo();
                        self.active_doc_mut().sync_editor_from_doc();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(format!("Find...\t{MOD}+F")).clicked() {
                        self.open_find(false);
                        ui.close_menu();
                    }
                    if ui.button(format!("Replace...\t{REPLACE_KEYS}")).clicked() {
                        self.open_find(true);
                        ui.close_menu();
                    }
                    if ui.button(format!("Find Next\t{FIND_NEXT_KEYS}")).clicked() {
                        self.find_from_shortcut(FindCommand::Next);
                        ui.close_menu();
                    }
                    if ui
                        .button(format!("Find Previous\t{FIND_PREV_KEYS}"))
                        .clicked()
                    {
                        self.find_from_shortcut(FindCommand::Previous);
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.label(format!("Tip: use standard {MOD}+C / {MOD}+X / {MOD}+V."));
                });
                ui.menu_button("View", |ui| {
                    if ui.button(format!("Zoom in\t{MOD}++")).clicked() {
                        self.font_size = (self.font_size + 1.0).min(48.0);
                        ui.close_menu();
                    }
                    if ui.button(format!("Zoom out\t{MOD}+-")).clicked() {
                        self.font_size = (self.font_size - 1.0).max(10.0);
                        ui.close_menu();
                    }
                    if ui.button("Reset zoom").clicked() {
                        self.font_size = self.config.font_size;
                        ui.close_menu();
                    }
                    ui.separator();
                    let mut wrap = self.config.word_wrap;
                    if ui.checkbox(&mut wrap, "Word wrap").changed() {
                        self.config.word_wrap = wrap;
                        let _ = self.config.save();
                    }
                    let mut line_nums = self.config.show_line_numbers;
                    if ui.checkbox(&mut line_nums, "Line numbers").changed() {
                        self.config.show_line_numbers = line_nums;
                        let _ = self.config.save();
                    }
                });
                ui.menu_button("Settings", |ui| {
                    ui.label(format!("Font size: {:.0}px", self.font_size));
                    if ui.button("Save as default font size").clicked() {
                        self.config.font_size = self.font_size;
                        let _ = self.config.save();
                        self.status = "Saved default font size".to_owned();
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.label("Theme");
                    let mut changed_theme = None;
                    if ui
                        .selectable_label(self.config.theme == ThemeMode::System, "System")
                        .clicked()
                    {
                        changed_theme = Some(ThemeMode::System);
                    }
                    if ui
                        .selectable_label(self.config.theme == ThemeMode::Light, "Light")
                        .clicked()
                    {
                        changed_theme = Some(ThemeMode::Light);
                    }
                    if ui
                        .selectable_label(self.config.theme == ThemeMode::Dark, "Dark")
                        .clicked()
                    {
                        changed_theme = Some(ThemeMode::Dark);
                    }
                    if let Some(mode) = changed_theme {
                        self.config.theme = mode;
                        theme::apply(ctx, self.config.theme);
                        let _ = self.config.save();
                        self.status = format!("Theme: {:?}", self.config.theme);
                        ui.close_menu();
                    }
                    ui.separator();
                    let mut privacy = self.config.privacy_mode;
                    if ui
                        .checkbox(&mut privacy, "Privacy mode (no recent files)")
                        .changed()
                    {
                        self.config.privacy_mode = privacy;
                        if privacy {
                            self.config.recent_files.clear();
                        }
                        let _ = self.config.save();
                    }
                });
            });
        });
    }

    /// The editor selection, if it is not empty.
    fn selected_text(&self) -> Option<String> {
        let state = self.active_doc();
        let sel = state.doc.selection;
        if sel.is_empty() {
            return None;
        }
        let text = &state.editor_text;
        let start = char_to_byte(text, sel.start());
        let end = char_to_byte(text, sel.end());
        Some(text[start..end].to_owned())
    }

    fn open_find(&mut self, replace: bool) {
        let selected = self.selected_text();
        let had_query = !self.find.query.is_empty();
        let before = self.find.query.clone();
        self.find.open(replace, selected.as_deref());
        if !had_query || self.find.query != before {
            self.run_find(FindCommand::Changed);
        }
    }

    /// Find Next or Previous from a shortcut or the menu: opens the bar first if needed.
    fn find_from_shortcut(&mut self, command: FindCommand) {
        if !self.find.open || self.find.query.is_empty() {
            self.open_find(false);
        }
        if !self.find.query.is_empty() {
            self.run_find(command);
        }
    }

    fn close_find(&mut self, ctx: &egui::Context) {
        self.find.close();
        let id = editor_id(self.active_doc().doc.id);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    fn run_find(&mut self, command: FindCommand) {
        if command == FindCommand::Close {
            self.find.close();
            return;
        }
        let state = &mut self.docs[self.active];
        let text = state.editor_text.clone();
        let query = match self.find.query() {
            Some(Ok(q)) => q.clone(),
            // Nothing to search for, or the bar already shows why.
            _ => {
                self.find.current = None;
                return;
            }
        };

        let sel = state.doc.selection;
        let sel_start = char_to_byte(&text, sel.start());
        let sel_end = char_to_byte(&text, sel.end());
        let matches = self.find.matches(&text).to_vec();
        let current = self.find.current_index(&matches);

        let (from, forward) = match command {
            // Typing in the field: stay on a match at the cursor rather than skip it.
            FindCommand::Changed => (
                StepFrom::Selection {
                    start: sel_start,
                    end: sel_start,
                },
                true,
            ),
            FindCommand::Next => (
                current.map_or(
                    StepFrom::Selection {
                        start: sel_start,
                        end: sel_end,
                    },
                    StepFrom::Match,
                ),
                true,
            ),
            FindCommand::Previous => (
                current.map_or(
                    StepFrom::Selection {
                        start: sel_start,
                        end: sel_end,
                    },
                    StepFrom::Match,
                ),
                false,
            ),
            FindCommand::ReplaceOne => {
                // The first press only selects a match, so nothing is replaced unseen.
                let Some(i) = current else {
                    self.run_find(FindCommand::Next);
                    return;
                };
                let m = matches[i].clone();
                let Some(replacement) =
                    query.replacement_for(&text, m.clone(), &self.find.replacement)
                else {
                    return;
                };
                let start = byte_to_char(&text, m.start);
                let end = start + text[m.clone()].chars().count();
                state.doc.selection = crate::editor::selection::Selection {
                    anchor: start,
                    cursor: end,
                };
                if !(m.is_empty() && replacement.is_empty()) {
                    state.doc.insert_text(&replacement);
                    state.sync_editor_from_doc();
                }
                let after = m.start + replacement.len();
                // An empty match replaced by nothing leaves the text as it was; step past
                // it so the same spot is not found again.
                let stuck = m.is_empty() && replacement.is_empty();
                let new_text = state.editor_text.clone();
                let matches = self.find.matches(&new_text).to_vec();
                // Continue after the replacement, so a replacement that contains the
                // search text is not matched again. Wrap to the top at the end.
                let next = matches
                    .iter()
                    .position(|n| n.start > after || (n.start == after && !stuck))
                    .or((!matches.is_empty()).then_some(0));
                self.find.current = next.map(|i| matches[i].clone());
                self.find.reveal = true;
                self.status = if matches.is_empty() {
                    "Replaced the last match".to_owned()
                } else {
                    "Replaced 1 match".to_owned()
                };
                return;
            }
            FindCommand::ReplaceAll => {
                let (new_text, count) = query.replace_all(&text, &self.find.replacement);
                if count == 0 {
                    self.status = "No matches to replace".to_owned();
                    return;
                }
                if new_text != text {
                    state.editor_text = new_text;
                    // One edit, so a single Undo brings everything back.
                    state.sync_from_editor();
                }
                self.find.current = None;
                self.status = format!(
                    "Replaced {count} {}",
                    if count == 1 { "match" } else { "matches" }
                );
                return;
            }
            FindCommand::Close => unreachable!(),
        };

        match find_engine::step(&matches, from, forward) {
            Some((i, wrapped)) => {
                self.find.current = Some(matches[i].clone());
                self.find.reveal = true;
                if wrapped && command != FindCommand::Changed {
                    self.status = if forward {
                        "Search wrapped to the top".to_owned()
                    } else {
                        "Search wrapped to the bottom".to_owned()
                    };
                }
            }
            None => self.find.current = None,
        }
    }

    /// Find shortcuts. They are taken out of the input so the editor does not also
    /// act on them (egui's text box treats Ctrl+H as Backspace).
    fn handle_find_shortcuts(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() || self.error.is_some() {
            return;
        }
        use egui::{Key, Modifiers};
        let mac = cfg!(target_os = "macos");
        let (find, replace, next, prev, escape) = ctx.input_mut(|i| {
            let replace = if mac {
                i.consume_key(Modifiers::COMMAND | Modifiers::ALT, Key::F)
            } else {
                i.consume_key(Modifiers::COMMAND, Key::H)
            };
            let find = !replace && i.consume_key(Modifiers::COMMAND, Key::F);
            let (next, prev) = if mac {
                let prev = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
                (i.consume_key(Modifiers::COMMAND, Key::G), prev)
            } else {
                let prev = i.consume_key(Modifiers::SHIFT, Key::F3);
                (i.consume_key(Modifiers::NONE, Key::F3), prev)
            };
            let escape = self.find.open && i.consume_key(Modifiers::NONE, Key::Escape);
            (find, replace, next, prev, escape)
        });
        if find || replace {
            self.open_find(replace);
        }
        if next {
            self.find_from_shortcut(FindCommand::Next);
        }
        if prev {
            self.find_from_shortcut(FindCommand::Previous);
        }
        if escape {
            self.close_find(ctx);
        }
    }

    fn ui_find_bar(&mut self, ctx: &egui::Context) {
        if !self.find.open {
            return;
        }
        let text = self.docs[self.active].editor_text.clone();
        let mut command = None;
        egui::TopBottomPanel::top("find").show(ctx, |ui| {
            ui.add_space(2.0);
            command = self.find.ui(ui, &text, REPLACE_KEYS);
            ui.add_space(2.0);
        });
        match command {
            Some(FindCommand::Close) => self.close_find(ctx),
            Some(command) => self.run_find(command),
            None => {}
        }
    }

    fn ui_tabs(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut switch_to = None;
                for (i, state) in self.docs.iter().enumerate() {
                    let dirty = if state.doc.is_dirty() { " *" } else { "" };
                    let label = format!("{}{}", state.doc.title(), dirty);
                    let selected = i == self.active;
                    if ui.selectable_label(selected, label).clicked() {
                        switch_to = Some(i);
                    }
                }
                if let Some(i) = switch_to {
                    self.active = i;
                }
                if ui.button("+").on_hover_text("New tab").clicked() {
                    self.new_document();
                }
            });
        });
    }

    fn ui_status(&mut self, ctx: &egui::Context) {
        let (line, col) = self.docs[self.active]
            .doc
            .buffer
            .line_col(self.docs[self.active].doc.selection.cursor);
        let chars = self.docs[self.active].doc.buffer.len_chars();
        let lines = self.docs[self.active].doc.buffer.len_lines();
        let language = self.docs[self.active]
            .doc
            .path
            .as_ref()
            .map(|p| Language::from_path(p))
            .unwrap_or(Language::PlainText);
        let eol = self.docs[self.active].doc.line_ending.as_str();
        let path_display = self.docs[self.active]
            .doc
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Not saved".to_owned());
        let status = self.status.clone();
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Ln {}, Col {}", line, col));
                ui.separator();
                ui.label("UTF-8");
                ui.separator();
                ui.label(language.label());
                ui.separator();
                ui.label(eol);
                ui.separator();
                ui.label(format!("{} lines, {} chars", lines, chars));
                ui.separator();
                ui.label(format!("{:.0}%", (self.font_size / 15.0) * 100.0));
                ui.separator();
                ui.label(status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(path_display);
                });
            });
        });
    }

    fn ui_editor(&mut self, ctx: &egui::Context) {
        let font_size = self.font_size;
        let word_wrap = self.config.word_wrap;
        let show_line_numbers = self.config.show_line_numbers;

        let find = &mut self.find;
        let docs = &mut self.docs;
        let active = self.active;
        egui::CentralPanel::default().show(ctx, |ui| {
            let state = &mut docs[active];
            let id = editor_id(state.doc.id);

            // Select the match being revealed, so the editor shows it as the selection
            // once it has focus again.
            let reveal = std::mem::take(&mut find.reveal)
                .then(|| find.current.clone())
                .flatten()
                .filter(|m| m.end <= state.editor_text.len())
                .map(|m| {
                    let start = byte_to_char(&state.editor_text, m.start);
                    let end = start + state.editor_text[m].chars().count();
                    let mut edit_state =
                        egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                    edit_state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(start),
                            egui::text::CCursor::new(end),
                        )));
                    edit_state.store(ui.ctx(), id);
                    state.doc.selection = crate::editor::selection::Selection {
                        anchor: start,
                        cursor: end,
                    };
                    (start, end)
                });

            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
                        if find.open {
                            // The text may differ from last frame's if the user just typed;
                            // matches() recomputes in that case.
                            let matches = find.matches(text).to_vec();
                            let current = find.current_index(&matches);
                            return layout_with_matches(
                                ui, text, wrap_width, font_size, &matches, current,
                            );
                        }
                        let job = egui::text::LayoutJob::simple(
                            text.to_owned(),
                            egui::FontId::monospace(font_size),
                            ui.visuals().text_color(),
                            wrap_width,
                        );
                        ui.fonts(|f| f.layout_job(job))
                    };

                    let available = ui.available_size();
                    let min_height = available.y.max(200.0);
                    let text_edit_width = if word_wrap {
                        available.x.max(200.0)
                    } else {
                        available.x.max(800.0)
                    };

                    ui.horizontal_top(|ui| {
                        // Reserve the gutter now; it is painted after the editor is laid out.
                        let gutter = show_line_numbers.then(|| {
                            let digits = state.doc.buffer.len_lines().to_string().len().max(4);
                            let font = egui::FontId::monospace(font_size);
                            let digit_width = ui.fonts(|f| f.glyph_width(&font, '0'));
                            let width = digit_width * digits as f32 + 8.0;
                            ui.allocate_exact_size(
                                egui::vec2(width, min_height),
                                egui::Sense::hover(),
                            )
                            .0
                        });

                        let editor_width = if show_line_numbers {
                            (ui.available_width()).max(120.0)
                        } else {
                            text_edit_width
                        };
                        let editor_size = egui::vec2(editor_width, min_height);

                        let output = egui::TextEdit::multiline(&mut state.editor_text)
                            .id(id)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(editor_size.x)
                            .min_size(editor_size)
                            .lock_focus(true)
                            .code_editor()
                            .layouter(&mut layouter)
                            .show(ui);

                        if let Some(gutter) = gutter {
                            paint_line_numbers(ui, gutter, &output, font_size);
                        }

                        if let Some((start, end)) = reveal {
                            let galley = &output.galley;
                            let offset = output.galley_pos.to_vec2();
                            let rect = galley
                                .pos_from_ccursor(egui::text::CCursor::new(start))
                                .union(galley.pos_from_ccursor(egui::text::CCursor::new(end)))
                                .translate(offset);
                            ui.scroll_to_rect(rect, Some(egui::Align::Center));
                        }

                        if output.response.changed() {
                            state.sync_from_editor();
                        }

                        if let Some(range) = output.cursor_range {
                            state.doc.selection = crate::editor::selection::Selection {
                                cursor: range.primary.ccursor.index,
                                anchor: range.secondary.ccursor.index,
                            };
                        }
                    });
                });
        });
    }

    fn ui_unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending else {
            return;
        };
        let quitting = matches!(action, Action::Quit);
        if quitting {
            match next_unsaved(&self.docs, self.active) {
                // Show the document being asked about.
                Some(i) => self.active = i,
                // Nothing left to ask, for example after undoing the last change.
                None => {
                    self.pending = None;
                    return;
                }
            }
        }
        let mut choice: Option<u8> = None;
        let title = self.docs[self.active].doc.title();
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!("Save changes to \"{title}\"?"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        choice = Some(0);
                    }
                    if ui.button("Don't Save").clicked() {
                        choice = Some(1);
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(2);
                    }
                });
            });

        match choice {
            Some(0) => {
                // When quitting, stay pending until every unsaved tab has been handled.
                if self.save_active()
                    && !(quitting && next_unsaved(&self.docs, self.active).is_some())
                {
                    self.perform_pending(action, ctx);
                }
            }
            Some(1) => {
                if quitting {
                    let state = self.active_doc_mut();
                    state.discarded_text = Some(state.doc.buffer.text());
                }
                if !(quitting && next_unsaved(&self.docs, self.active).is_some()) {
                    self.perform_pending(action, ctx);
                }
            }
            Some(2) => self.pending = None,
            _ => {}
        }
    }

    fn ui_error(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.error.clone() else {
            return;
        };
        let mut close = false;
        egui::Window::new("Notice")
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(msg);
                ui.add_space(8.0);
                if ui.button("OK").clicked() {
                    close = true;
                }
            });
        if close {
            self.error = None;
        }
    }
}

impl eframe::App for TextEditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_confirmed && self.any_dirty()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.begin_quit();
        }

        ctx.input(|input| {
            if input.modifiers.command {
                if input.key_pressed(egui::Key::Plus) || input.key_pressed(egui::Key::Equals) {
                    self.font_size = (self.font_size + 1.0).min(48.0);
                }
                if input.key_pressed(egui::Key::Minus) {
                    self.font_size = (self.font_size - 1.0).max(10.0);
                }
            }
        });

        if let Some(action) = self.handle_shortcuts(ctx) {
            self.request(action, ctx);
        }
        self.handle_find_shortcuts(ctx);

        self.update_title(ctx);
        self.ui_menu(ctx);
        self.ui_tabs(ctx);
        self.ui_find_bar(ctx);
        self.ui_status(ctx);
        self.ui_editor(ctx);
        self.ui_unsaved_dialog(ctx);
        self.ui_error(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> DocumentState {
        let mut state = DocumentState::from_doc(Document::new_empty(DocumentId(1)));
        state.doc.insert_text(text);
        state
    }

    #[test]
    fn quit_asks_about_every_unsaved_tab() {
        let mut docs = vec![doc("a"), doc(""), doc("c")];
        assert_eq!(next_unsaved(&docs, 2), Some(2));
        docs[2].doc.mark_saved();
        assert_eq!(next_unsaved(&docs, 2), Some(0));
        docs[0].discarded_text = Some("a".to_owned());
        assert_eq!(next_unsaved(&docs, 0), None);
        // Edits made after choosing Don't Save must be asked about again.
        docs[0].doc.insert_text("more");
        assert_eq!(next_unsaved(&docs, 0), Some(0));
    }

    #[test]
    fn same_file_sees_through_path_spelling() {
        let dir = std::env::temp_dir();
        let name = format!("caliber-same-file-{}", std::process::id());
        let path = dir.join(&name);
        let other = dir.join(format!("{name}-other"));
        std::fs::write(&path, "x").unwrap();
        std::fs::write(&other, "x").unwrap();
        assert!(is_same_file(&path, &dir.join(".").join(&name)));
        assert!(!is_same_file(&path, &other));
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(other);
    }
}
