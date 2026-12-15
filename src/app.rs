use std::path::PathBuf;

use eframe::egui;

use crate::configuration::{Config, ThemeMode};
use crate::editor::document::{Document, DocumentId};
use crate::filesystem;
use crate::highlighting::Language;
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
}

struct DocumentState {
    doc: Document,
    /// Editable surface for egui; synced to rope-backed document on change.
    editor_text: String,
}

impl DocumentState {
    fn from_doc(doc: Document) -> Self {
        let editor_text = doc.buffer.text();
        Self { doc, editor_text }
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
        }
        self.save_active_to(path)
    }

    fn save_active_to(&mut self, path: PathBuf) -> bool {
        let state = &mut self.docs[self.active];
        state.sync_from_editor();
        let options = filesystem::saver::SaveOptions {
            expected_signature: state.doc.disk_signature.clone(),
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
                    self.pending = Some(Action::Quit);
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

        egui::CentralPanel::default().show(ctx, |ui| {
            let state = &mut self.docs[self.active];
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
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
                        if show_line_numbers {
                            let line_count = state.editor_text.lines().count().max(1)
                                + usize::from(state.editor_text.ends_with('\n'));
                            let mut gutter = String::new();
                            for i in 1..=line_count {
                                if i > 1 {
                                    gutter.push('\n');
                                }
                                gutter.push_str(&format!("{i:>4} "));
                            }
                            ui.add_sized(
                                [52.0, min_height],
                                egui::TextEdit::multiline(&mut gutter.as_str())
                                    .id(egui::Id::new(("gutter", state.doc.id.0)))
                                    .font(egui::FontId::monospace(font_size))
                                    .desired_width(52.0)
                                    .min_size(egui::vec2(52.0, min_height))
                                    .interactive(false)
                                    .frame(false),
                            );
                            ui.separator();
                        }

                        let editor_width = if show_line_numbers {
                            (ui.available_width()).max(120.0)
                        } else {
                            text_edit_width
                        };
                        let editor_size = egui::vec2(editor_width, min_height);

                        let output = egui::TextEdit::multiline(&mut state.editor_text)
                            .id(egui::Id::new(("editor", state.doc.id.0)))
                            .font(egui::TextStyle::Monospace)
                            .desired_width(editor_size.x)
                            .min_size(editor_size)
                            .lock_focus(true)
                            .code_editor()
                            .layouter(&mut layouter)
                            .show(ui);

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
                if self.save_active() {
                    self.perform_pending(action, ctx);
                } else {
                    self.pending = Some(action);
                }
            }
            Some(1) => self.perform_pending(action, ctx),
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
            self.pending = Some(Action::Quit);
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

        self.update_title(ctx);
        self.ui_menu(ctx);
        self.ui_tabs(ctx);
        self.ui_status(ctx);
        self.ui_editor(ctx);
        self.ui_unsaved_dialog(ctx);
        self.ui_error(ctx);
    }
}
