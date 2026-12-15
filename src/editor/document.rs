use std::path::PathBuf;

use super::buffer::TextBuffer;
use super::history::{Edit, History};
use super::selection::Selection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
        }
    }

    pub fn sequence(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }

    pub fn detect(text: &str) -> Self {
        if text.contains("\r\n") {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }
}

impl Default for LineEnding {
    fn default() -> Self {
        // Prefer platform-friendly default on Windows.
        if cfg!(windows) {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocumentId(pub u64);

#[derive(Debug, Clone)]
pub struct Document {
    pub id: DocumentId,
    pub path: Option<PathBuf>,
    pub buffer: TextBuffer,
    pub selection: Selection,
    pub history: History,
    pub line_ending: LineEnding,
    /// Last text snapshot that was saved/opened (used for dirty check).
    saved_snapshot: String,
    /// mtime/size signature at last load/save, for external-change detection.
    pub disk_signature: Option<DiskSignature>,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSignature {
    pub len: u64,
    pub modified_ms: Option<i64>,
}

impl DiskSignature {
    pub fn from_metadata(meta: &std::fs::Metadata) -> Self {
        let modified_ms = meta.modified().ok().and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_millis() as i64)
        });
        Self {
            len: meta.len(),
            modified_ms,
        }
    }
}

impl Document {
    pub fn new_empty(id: DocumentId) -> Self {
        Self {
            id,
            path: None,
            buffer: TextBuffer::default(),
            selection: Selection::collapsed(0),
            history: History::new(2000),
            line_ending: LineEnding::default(),
            saved_snapshot: String::new(),
            disk_signature: None,
            read_only: false,
        }
    }

    pub fn from_text(id: DocumentId, text: String, path: Option<PathBuf>) -> Self {
        let line_ending = LineEnding::detect(&text);
        let normalized = normalize_to_lf(&text);
        let saved_snapshot = normalized.clone();
        Self {
            id,
            path,
            buffer: TextBuffer::from_text(&normalized),
            selection: Selection::collapsed(0),
            history: History::new(2000),
            line_ending,
            saved_snapshot,
            disk_signature: None,
            read_only: false,
        }
    }

    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.text() != self.saved_snapshot
    }

    pub fn mark_saved(&mut self) {
        self.saved_snapshot = self.buffer.text();
    }

    pub fn set_text(&mut self, text: String) {
        self.line_ending = LineEnding::detect(&text);
        let normalized = normalize_to_lf(&text);
        self.saved_snapshot = normalized.clone();
        self.buffer = TextBuffer::from_text(&normalized);
        self.selection = Selection::collapsed(0);
        self.history.clear();
    }

    pub fn insert_text(&mut self, text: &str) {
        if text.is_empty() || self.read_only {
            return;
        }
        let text = normalize_to_lf(text);
        let selection_before = self.selection;
        let start;
        let deleted;
        if self.selection.is_empty() {
            start = self.selection.cursor;
            deleted = String::new();
            self.buffer.insert(start, &text);
        } else {
            start = self.selection.start();
            deleted = self.buffer.delete_range(start, self.selection.end());
            self.buffer.insert(start, &text);
        }
        let new_cursor = start + text.chars().count();
        self.selection = Selection::collapsed(new_cursor);
        self.history.push(Edit {
            start,
            deleted,
            inserted: text,
            selection_before,
            selection_after: self.selection,
        });
    }

    pub fn backspace(&mut self) {
        if self.read_only {
            return;
        }
        let selection_before = self.selection;
        if !self.selection.is_empty() {
            let start = self.selection.start();
            let deleted = self.buffer.delete_range(start, self.selection.end());
            self.selection = Selection::collapsed(start);
            self.history.push(Edit {
                start,
                deleted,
                inserted: String::new(),
                selection_before,
                selection_after: self.selection,
            });
            return;
        }
        let cursor = self.selection.cursor;
        if cursor == 0 {
            return;
        }
        let start = cursor - 1;
        let deleted = self.buffer.delete_range(start, cursor);
        self.selection = Selection::collapsed(start);
        self.history.push(Edit {
            start,
            deleted,
            inserted: String::new(),
            selection_before,
            selection_after: self.selection,
        });
    }

    pub fn delete_forward(&mut self) {
        if self.read_only {
            return;
        }
        let selection_before = self.selection;
        if !self.selection.is_empty() {
            let start = self.selection.start();
            let deleted = self.buffer.delete_range(start, self.selection.end());
            self.selection = Selection::collapsed(start);
            self.history.push(Edit {
                start,
                deleted,
                inserted: String::new(),
                selection_before,
                selection_after: self.selection,
            });
            return;
        }
        let cursor = self.selection.cursor;
        if cursor >= self.buffer.len_chars() {
            return;
        }
        let deleted = self.buffer.delete_range(cursor, cursor + 1);
        self.selection = Selection::collapsed(cursor);
        self.history.push(Edit {
            start: cursor,
            deleted,
            inserted: String::new(),
            selection_before,
            selection_after: self.selection,
        });
    }

    pub fn undo(&mut self) {
        let Some(edit) = self.history.undo() else {
            return;
        };
        // Undo: remove inserted, restore deleted.
        let end = edit.start + edit.inserted.chars().count();
        self.buffer.delete_range(edit.start, end);
        if !edit.deleted.is_empty() {
            self.buffer.insert(edit.start, &edit.deleted);
        }
        self.selection = edit.selection_before;
    }

    pub fn redo(&mut self) {
        let Some(edit) = self.history.redo() else {
            return;
        };
        let end = edit.start + edit.deleted.chars().count();
        self.buffer.delete_range(edit.start, end);
        if !edit.inserted.is_empty() {
            self.buffer.insert(edit.start, &edit.inserted);
        }
        self.selection = edit.selection_after;
    }

    pub fn text_for_save(&self) -> String {
        let text = self.buffer.text();
        match self.line_ending {
            LineEnding::Lf => text,
            LineEnding::CrLf => text.replace('\n', "\r\n"),
        }
    }

    pub fn line_col(&self) -> (usize, usize) {
        self.buffer.line_col(self.selection.cursor)
    }
}

pub fn normalize_to_lf(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_undo_redo() {
        let mut doc = Document::new_empty(DocumentId(1));
        doc.insert_text("hello");
        assert_eq!(doc.buffer.text(), "hello");
        assert!(doc.is_dirty());
        doc.undo();
        assert_eq!(doc.buffer.text(), "");
        doc.redo();
        assert_eq!(doc.buffer.text(), "hello");
    }

    #[test]
    fn crlf_normalized_in_buffer() {
        let doc = Document::from_text(DocumentId(1), "a\r\nb\r\n".into(), None);
        assert_eq!(doc.buffer.text(), "a\nb\n");
        assert_eq!(doc.line_ending, LineEnding::CrLf);
        assert_eq!(doc.text_for_save(), "a\r\nb\r\n");
    }
}
