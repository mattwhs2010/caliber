use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;

use crate::configuration::{Config, ThemeMode};
use crate::editor::document::{Document, DocumentId};
use crate::editor::search::{self as find_engine, StepFrom};
use crate::editor::selection::Selection;
use crate::filesystem;
use crate::highlighting::{Highlighter, Highlights, Language, MAX_HIGHLIGHT_BYTES};
use crate::ui::editor_view::{self, Decorations, EditorFonts, Options, Reveal, ViewState};
use crate::ui::fonts::{self, EditorFont};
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
    highlighter: Highlighter,
}

struct DocumentState {
    doc: Document,
    view: ViewState,
    /// The whole text as one string, for coloring and search, made at most once
    /// per change to the document.
    snapshot: Option<(u64, Arc<String>)>,
    /// Text the user chose not to save while quitting. Kept as text, so editing the
    /// document afterwards makes it ask again.
    discarded_text: Option<String>,
}

impl DocumentState {
    fn from_doc(doc: Document) -> Self {
        Self {
            doc,
            view: ViewState::default(),
            snapshot: None,
            discarded_text: None,
        }
    }

    /// True if quitting now would lose changes the user has not agreed to discard.
    fn blocks_quit(&self) -> bool {
        self.doc.is_dirty() && self.discarded_text.as_ref() != Some(&self.doc.buffer.text())
    }

    /// The text as one string, reused until the document changes.
    fn text(&mut self) -> Arc<String> {
        let revision = self.doc.revision();
        match &self.snapshot {
            Some((r, text)) if *r == revision => text.clone(),
            _ => {
                let text = Arc::new(self.doc.buffer.text());
                self.snapshot = Some((revision, text.clone()));
                text
            }
        }
    }

    /// Selects a byte range of the text, as find reports matches.
    fn select_bytes(&mut self, range: std::ops::Range<usize>) {
        let rope = self.doc.buffer.rope();
        let end = range.end.min(rope.len_bytes());
        let start = range.start.min(end);
        self.doc.selection = Selection {
            anchor: rope.byte_to_char(start),
            cursor: rope.byte_to_char(end),
        };
    }
}

/// The tab to ask about next while quitting: the active one first, then left to right.
fn next_unsaved(docs: &[DocumentState], active: usize) -> Option<usize> {
    if docs.get(active).is_some_and(DocumentState::blocks_quit) {
        return Some(active);
    }
    docs.iter().position(DocumentState::blocks_quit)
}

fn editor_id(doc: DocumentId) -> egui::Id {
    egui::Id::new(("editor", doc.0))
}

/// The file name for status messages. The status bar already shows the full path.
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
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
        fonts::install(&cc.egui_ctx);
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
            highlighter: Highlighter::default(),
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
            self.status = format!("Opened {}", file_name(&path));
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
                self.status = format!("Saved {}", file_name(&result.path));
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
                        self.active_doc_mut().view.reveal = Some(Reveal::Nearest);
                        ui.close_menu();
                    }
                    if ui.button(format!("Redo\t{MOD}+{REDO_KEYS}")).clicked() {
                        self.active_doc_mut().doc.redo();
                        self.active_doc_mut().view.reveal = Some(Reveal::Nearest);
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
                    ui.menu_button("Font", |ui| {
                        let groups = [
                            ("For writing", EditorFont::WRITING.as_slice()),
                            ("For code", EditorFont::CODE.as_slice()),
                        ];
                        for (i, (heading, fonts)) in groups.into_iter().enumerate() {
                            if i > 0 {
                                ui.separator();
                            }
                            ui.weak(heading);
                            for &font in fonts {
                                if ui
                                    .selectable_label(self.config.editor_font == font, font.label())
                                    .on_hover_text(font.description())
                                    .clicked()
                                {
                                    self.config.editor_font = font;
                                    let _ = self.config.save();
                                    ui.close_menu();
                                }
                            }
                        }
                    });
                    let mut colors = self.config.syntax_highlighting;
                    if ui
                        .checkbox(&mut colors, "Syntax colors")
                        .on_hover_text("Color HTML, CSS and JavaScript files")
                        .changed()
                    {
                        self.config.syntax_highlighting = colors;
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
        let sel = self.active_doc().doc.selection;
        (!sel.is_empty()).then(|| self.active_doc().doc.buffer.slice(sel.start(), sel.end()))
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
        let query = match self.find.query() {
            Some(Ok(q)) => q.clone(),
            // Nothing to search for, or the bar already shows why.
            _ => {
                self.find.current = None;
                return;
            }
        };
        let text = state.text();
        let key = state.doc.revision();
        let rope = state.doc.buffer.rope();
        let sel = state.doc.selection;
        let sel_start = rope.char_to_byte(sel.start());
        let sel_end = rope.char_to_byte(sel.end());
        let (matches, current) = self.find.matches_and_current(key, &text);
        let matches = matches.to_vec();

        let (from, forward) = match command {
            // Typing in the field: stay on a match at the cursor rather than skip it.
            FindCommand::Changed => (
                StepFrom::Selection {
                    start: sel_start,
                    end: sel_start,
                },
                true,
            ),
            FindCommand::Next | FindCommand::Previous => (
                current.map_or(
                    StepFrom::Selection {
                        start: sel_start,
                        end: sel_end,
                    },
                    StepFrom::Match,
                ),
                command == FindCommand::Next,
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
                // An empty match replaced by nothing leaves the text as it was; step
                // past it so the same spot is not found again.
                let stuck = m.is_empty() && replacement.is_empty();
                if !stuck {
                    state.select_bytes(m.clone());
                    state.doc.insert_text(&replacement);
                }
                let after = m.start + replacement.len();
                let text = state.text();
                let matches = self.find.matches(state.doc.revision(), &text);
                // Continue after the replacement, so a replacement that contains the
                // search text is not matched again. Wrap to the top at the end.
                let next = matches
                    .iter()
                    .position(|n| n.start > after || (n.start == after && !stuck))
                    .or((!matches.is_empty()).then_some(0));
                let none_left = matches.is_empty();
                self.find.current = next.map(|i| matches[i].clone());
                self.find.reveal = true;
                self.status = if none_left {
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
                // One edit, so a single Undo brings everything back.
                state.doc.replace_all_text(&new_text);
                state.view.reveal = Some(Reveal::Nearest);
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
        let state = &mut self.docs[self.active];
        let text = state.text();
        let key = state.doc.revision();
        let mut command = None;
        egui::TopBottomPanel::top("find").show(ctx, |ui| {
            ui.add_space(2.0);
            command = self.find.ui(ui, key, &text, REPLACE_KEYS);
            ui.add_space(2.0);
        });
        match command {
            Some(FindCommand::Close) => self.close_find(ctx),
            Some(command) => self.run_find(command),
            None => {}
        }
    }

    fn editor_fonts(&self) -> EditorFonts {
        let (regular, bold) = self.config.editor_font.ids(self.font_size);
        EditorFonts { regular, bold }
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
                // Both are cut off with "…" when they do not fit, so neither draws over
                // the other. Hovering shows the full text.
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() / 2.0).max(0.0));
                    ui.add(egui::Label::new(status).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(path_display).truncate());
                });
            });
        });
    }

    fn ui_editor(&mut self, ctx: &egui::Context) {
        let options = Options {
            fonts: self.editor_fonts(),
            word_wrap: self.config.word_wrap,
            line_numbers: self.config.show_line_numbers,
        };
        let highlight = self.config.syntax_highlighting;
        let state = &mut self.docs[self.active];
        let language = state
            .doc
            .path
            .as_deref()
            .map_or(Language::PlainText, Language::from_path);

        // Select the match find moved to, and bring it into view.
        if std::mem::take(&mut self.find.reveal) {
            if let Some(m) = self.find.current.clone() {
                state.select_bytes(m);
                state.view.reveal = Some(Reveal::Center);
            }
        }

        let id = editor_id(state.doc.id);
        let find = &mut self.find;
        let highlighter = &mut self.highlighter;
        egui::CentralPanel::default().show(ctx, |ui| {
            // Keys first, so the colors and matches below describe the new text
            // and the frame is drawn once, not again to catch up.
            editor_view::handle_input(ui, id, &mut state.doc, &mut state.view, &options);

            // Coloring and search need the text as one string; skip making it when
            // neither is in use.
            let revision = state.doc.revision();
            let colors = highlight && state.doc.buffer.rope().len_bytes() <= MAX_HIGHLIGHT_BYTES;
            let text = (colors || find.open).then(|| state.text());
            let empty = Highlights::default();
            let highlights = match (&text, colors) {
                (Some(text), true) => highlighter.highlights(revision, language, text),
                _ => &empty,
            };
            let (matches, current) = match &text {
                Some(text) if find.open => find.matches_and_current(revision, text),
                _ => (&[][..], None),
            };
            let deco = Decorations {
                revision,
                highlights,
                matches,
                current,
            };
            editor_view::show(ui, id, &mut state.doc, &mut state.view, &options, &deco);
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
