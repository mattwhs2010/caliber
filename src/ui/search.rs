//! The find and replace bar, and the match list it keeps for the active document.

use std::ops::Range;

use eframe::egui;
use egui::text::{CCursor, CCursorRange};

use crate::editor::search::{Query, SearchOptions, MAX_MATCHES};

/// What the user asked the bar to do this frame. The app carries it out, because it
/// needs the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindCommand {
    /// The search text or options changed: go to the first match from the cursor.
    Changed,
    Next,
    Previous,
    ReplaceOne,
    ReplaceAll,
    Close,
}

#[derive(Default)]
pub struct FindState {
    pub open: bool,
    pub show_replace: bool,
    pub query: String,
    pub replacement: String,
    pub options: SearchOptions,
    /// The match shown as current, as a byte range of the editor text. Only used
    /// while it is still in the match list, so it never points into changed text.
    pub current: Option<Range<usize>>,
    /// Set when the current match should be selected in the editor and scrolled to.
    pub reveal: bool,
    /// Which field to focus on the next frame.
    focus: Option<Field>,
    compiled: Option<Compiled>,
    cache: Option<MatchCache>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Find,
    Replace,
}

struct Compiled {
    pattern: String,
    options: SearchOptions,
    query: Result<Query, String>,
}

struct MatchCache {
    /// The document revision the matches were found in.
    key: u64,
    matches: Vec<Range<usize>>,
}

impl FindState {
    /// Opens the bar (or moves focus back to it). `selected` is the editor
    /// selection, used as the search text when it is a single line.
    pub fn open(&mut self, replace: bool, selected: Option<&str>) {
        self.open = true;
        self.show_replace |= replace;
        if let Some(sel) = selected.filter(|s| !s.is_empty() && !s.contains('\n')) {
            self.query = sel.to_owned();
        }
        self.focus = Some(if replace && !self.query.is_empty() && selected.is_some() {
            Field::Replace
        } else {
            Field::Find
        });
    }

    pub fn close(&mut self) {
        self.open = false;
        self.current = None;
        self.reveal = false;
        self.cache = None;
    }

    /// The compiled search, or None when the search text is empty.
    pub fn query(&mut self) -> Option<Result<&Query, &str>> {
        if self.query.is_empty() {
            return None;
        }
        let stale = self
            .compiled
            .as_ref()
            .is_none_or(|c| c.pattern != self.query || c.options != self.options);
        if stale {
            self.compiled = Some(Compiled {
                pattern: self.query.clone(),
                options: self.options,
                query: Query::new(&self.query, self.options),
            });
            self.cache = None;
        }
        let c = self.compiled.as_ref()?;
        Some(c.query.as_ref().map_err(String::as_str))
    }

    /// The matches in `text`, recomputed only when the text or the search changes.
    /// Empty while the bar is closed.
    /// `key` must change whenever the text does (the document revision), so the
    /// search runs once per change, not once per frame.
    pub fn matches(&mut self, key: u64, text: &str) -> &[Range<usize>] {
        if !self.open {
            return &[];
        }
        let query = match self.query() {
            Some(Ok(q)) => q.clone(),
            _ => return &[],
        };
        if self.cache.as_ref().is_none_or(|c| c.key != key) {
            self.cache = Some(MatchCache {
                key,
                matches: query.find_all(text),
            });
        }
        &self.cache.as_ref().expect("just filled").matches
    }

    /// Index of the current match in `matches`, if it is still one.
    pub fn current_index(&self, matches: &[Range<usize>]) -> Option<usize> {
        let current = self.current.as_ref()?;
        matches
            .binary_search_by(|m| m.start.cmp(&current.start).then(m.end.cmp(&current.end)))
            .ok()
    }

    /// The matches in `text` and the index of the current one.
    pub fn matches_and_current(
        &mut self,
        key: u64,
        text: &str,
    ) -> (&[Range<usize>], Option<usize>) {
        self.matches(key, text);
        let current = self
            .cache
            .as_ref()
            .and_then(|c| self.current_index(&c.matches));
        let matches = self.cache.as_ref().map_or(&[][..], |c| &c.matches[..]);
        (if self.open { matches } else { &[] }, current)
    }

    /// Draws the bar. `text` is the active document's text at revision `key`.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        key: u64,
        text: &str,
        replace_label: &str,
    ) -> Option<FindCommand> {
        let mut command = None;
        let focus = self.focus.take();
        let field_width = 260.0;
        let mut toggle_width = 0.0;

        ui.horizontal(|ui| {
            let toggle = if self.show_replace { "v" } else { ">" };
            let toggle = ui
                .small_button(toggle)
                .on_hover_text(format!("Toggle replace ({replace_label})"));
            toggle_width = toggle.rect.width();
            if toggle.clicked() {
                self.show_replace = !self.show_replace;
                if self.show_replace {
                    self.focus = Some(Field::Replace);
                }
            }

            let find = single_line(ui, "find-field", &mut self.query, "Find", field_width, focus == Some(Field::Find));
            if find.changed {
                command = Some(FindCommand::Changed);
            }
            if find.submitted {
                command = Some(if find.shift { FindCommand::Previous } else { FindCommand::Next });
            }

            let mut options_changed = false;
            options_changed |= toggle_button(ui, &mut self.options.match_case, "Aa", "Match case");
            options_changed |= toggle_button(ui, &mut self.options.whole_word, "W", "Match whole word");
            options_changed |= toggle_button(
                ui,
                &mut self.options.regex,
                ".*",
                "Use regular expression\n\nIn the replacement, $1 or ${name} inserts a group, \\n a new line and \\t a tab.",
            );
            if options_changed {
                command = Some(FindCommand::Changed);
            }

            // Summary is computed after a possible edit to the query, so it is current.
            self.summary_label(ui, key, text);

            if ui.small_button("Prev").on_hover_text("Previous match (Shift+F3, Shift+Enter)").clicked() {
                command = Some(FindCommand::Previous);
            }
            if ui.small_button("Next").on_hover_text("Next match (F3, Enter)").clicked() {
                command = Some(FindCommand::Next);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                    command = Some(FindCommand::Close);
                }
            });
        });

        if self.show_replace {
            ui.horizontal(|ui| {
                // Line the field up under the find field.
                ui.add_space(toggle_width + ui.spacing().item_spacing.x);
                let replace = single_line(
                    ui,
                    "replace-field",
                    &mut self.replacement,
                    "Replace",
                    field_width,
                    focus == Some(Field::Replace),
                );
                if replace.submitted {
                    command = Some(FindCommand::ReplaceOne);
                }
                if ui
                    .small_button("Replace")
                    .on_hover_text("Replace this match (Enter)")
                    .clicked()
                {
                    command = Some(FindCommand::ReplaceOne);
                }
                if ui.small_button("Replace All").clicked() {
                    command = Some(FindCommand::ReplaceAll);
                }
            });
        }
        command
    }

    fn summary_label(&mut self, ui: &mut egui::Ui, key: u64, text: &str) {
        let error = match self.query() {
            None => {
                ui.weak("No results");
                return;
            }
            Some(Err(e)) => Some(e.to_owned()),
            Some(Ok(_)) => None,
        };
        if let Some(e) = error {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return;
        }
        let (matches, current) = self.matches_and_current(key, text);
        let count = matches.len();
        let total = if count >= MAX_MATCHES {
            format!("{MAX_MATCHES}+")
        } else {
            count.to_string()
        };
        match (count == 0, current) {
            (true, _) => {
                ui.colored_label(ui.visuals().warn_fg_color, "No results");
            }
            (false, Some(i)) => {
                ui.label(format!("{} of {total}", i + 1));
            }
            (false, None) => {
                ui.label(format!("{total} found"));
            }
        }
    }
}

struct FieldOutput {
    changed: bool,
    /// Enter was pressed in the field.
    submitted: bool,
    shift: bool,
}

/// A one-line field that keeps focus when Enter is pressed.
fn single_line(
    ui: &mut egui::Ui,
    id: &str,
    text: &mut String,
    hint: &str,
    width: f32,
    focus: bool,
) -> FieldOutput {
    let id = ui.make_persistent_id(id);
    let mut output = egui::TextEdit::singleline(text)
        .id(id)
        .hint_text(hint)
        .desired_width(width)
        .show(ui);
    let response = &output.response;
    let (enter, shift) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
    let submitted = response.lost_focus() && enter;
    if submitted {
        response.request_focus();
    }
    if focus {
        response.request_focus();
        // Select the whole text, so typing replaces it.
        let len = text.chars().count();
        output
            .state
            .cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
        output.state.store(ui.ctx(), id);
    }
    FieldOutput {
        changed: output.response.changed(),
        submitted,
        shift,
    }
}

fn toggle_button(ui: &mut egui::Ui, value: &mut bool, label: &str, hover: &str) -> bool {
    let clicked = ui
        .selectable_label(*value, egui::RichText::new(label).monospace())
        .on_hover_text(hover)
        .clicked();
    if clicked {
        *value = !*value;
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_follow_text_and_query_changes() {
        let mut find = FindState {
            open: true,
            query: "ab".into(),
            ..Default::default()
        };
        assert_eq!(find.matches(1, "ab ab"), [0..2, 3..5]);
        assert_eq!(find.matches(2, "xab"), [1..3]);
        // Same revision: the cached result is reused.
        assert_eq!(find.matches(2, "ignored"), [1..3]);
        find.query = "x".into();
        assert_eq!(find.matches(2, "xab"), [0..1]);
        find.close();
        assert!(find.matches(3, "xab").is_empty());
    }

    #[test]
    fn current_is_dropped_once_it_is_no_longer_a_match() {
        let mut find = FindState {
            open: true,
            query: "ab".into(),
            current: Some(3..5),
            ..Default::default()
        };
        assert_eq!(find.matches_and_current(1, "ab ab").1, Some(1));
        assert_eq!(find.matches_and_current(2, "ab").1, None);
    }

    #[test]
    fn open_uses_a_single_line_selection() {
        let mut find = FindState::default();
        find.open(false, Some("word"));
        assert_eq!(find.query, "word");
        find.open(false, Some("two\nlines"));
        assert_eq!(find.query, "word");
    }
}
