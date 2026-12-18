use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ropey::Rope;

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

/// Every change to any document gets a new number from here, so a revision also
/// tells documents apart. Caches key on it instead of hashing the whole text.
static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

fn next_revision() -> u64 {
    NEXT_REVISION.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone)]
pub struct Document {
    pub id: DocumentId,
    pub path: Option<PathBuf>,
    /// The text. Change it only through `Document` methods, so the revision,
    /// undo history and unsaved state stay right.
    pub buffer: TextBuffer,
    pub selection: Selection,
    pub history: History,
    pub line_ending: LineEnding,
    /// Last text snapshot that was saved/opened (used for dirty check).
    saved_snapshot: String,
    /// mtime/size signature at last load/save, for external-change detection.
    pub disk_signature: Option<DiskSignature>,
    pub read_only: bool,
    revision: u64,
    /// `is_dirty` for a revision, so the title and tabs do not compare the whole
    /// text every frame.
    dirty_cache: Cell<Option<(u64, bool)>>,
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
        Self::from_text(id, String::new(), None)
    }

    pub fn from_text(id: DocumentId, text: String, path: Option<PathBuf>) -> Self {
        let line_ending = if text.is_empty() {
            LineEnding::default()
        } else {
            LineEnding::detect(&text)
        };
        let normalized = normalize_to_lf(&text);
        Self {
            id,
            path,
            buffer: TextBuffer::from_text(&normalized),
            selection: Selection::collapsed(0),
            history: History::new(2000),
            line_ending,
            saved_snapshot: normalized,
            disk_signature: None,
            read_only: false,
            revision: next_revision(),
            dirty_cache: Cell::new(None),
        }
    }

    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    /// Changes whenever the text changes. Unique across all documents.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_dirty(&self) -> bool {
        if let Some((revision, dirty)) = self.dirty_cache.get() {
            if revision == self.revision {
                return dirty;
            }
        }
        let dirty = !rope_eq(self.buffer.rope(), &self.saved_snapshot);
        self.dirty_cache.set(Some((self.revision, dirty)));
        dirty
    }

    pub fn mark_saved(&mut self) {
        self.saved_snapshot = self.buffer.text();
        self.dirty_cache.set(Some((self.revision, false)));
    }

    pub fn set_text(&mut self, text: String) {
        self.line_ending = LineEnding::detect(&text);
        let normalized = normalize_to_lf(&text);
        self.buffer = TextBuffer::from_text(&normalized);
        self.saved_snapshot = normalized;
        self.selection = Selection::collapsed(0);
        self.history.clear();
        self.revision = next_revision();
    }

    /// Replaces chars `start..end` with `text`, records it for undo, and leaves the
    /// cursor after the new text. The edit merges into the previous one when
    /// `merge` allows it, so typing a word undoes in one step.
    fn apply(&mut self, start: usize, end: usize, text: &str, merge: Merge) {
        if self.read_only {
            return;
        }
        let selection_before = self.selection;
        let deleted = self.buffer.delete_range(start, end);
        if deleted.is_empty() && text.is_empty() {
            return;
        }
        if !text.is_empty() {
            self.buffer.insert(start, text);
        }
        self.selection = Selection::collapsed(start + text.chars().count());
        self.revision = next_revision();
        let selection_after = self.selection;

        if let Some(last) = self.history.last_mergeable() {
            let merged = match merge {
                Merge::Typing => {
                    let last_char = last.inserted.chars().last();
                    last.deleted.is_empty()
                        && !last.inserted.is_empty()
                        && !last.inserted.contains('\n')
                        && last.start + last.inserted.chars().count() == start
                        // A space after a word starts a new undo step.
                        && !(text.chars().all(char::is_whitespace)
                            && last_char.is_some_and(|c| !c.is_whitespace()))
                }
                // A Backspace group started with the cursor after what it deleted,
                // a Delete group with the cursor before it.
                Merge::Backspace => {
                    last.inserted.is_empty()
                        && !last.deleted.is_empty()
                        && last.start == end
                        && last.selection_before.cursor == last.start + last.deleted.chars().count()
                }
                Merge::Delete => {
                    last.inserted.is_empty()
                        && !last.deleted.is_empty()
                        && last.start == start
                        && last.selection_before.cursor == last.start
                }
                Merge::Never => false,
            };
            if merged {
                match merge {
                    Merge::Typing => last.inserted.push_str(text),
                    Merge::Backspace => {
                        last.deleted.insert_str(0, &deleted);
                        last.start = start;
                    }
                    Merge::Delete => last.deleted.push_str(&deleted),
                    Merge::Never => {}
                }
                last.selection_after = selection_after;
                return;
            }
        }
        self.history.push(Edit {
            start,
            deleted,
            inserted: text.to_owned(),
            selection_before,
            selection_after,
        });
    }

    /// Types or pastes `text` over the selection.
    pub fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let text = normalize_to_lf(text);
        let typing = self.selection.is_empty() && text.chars().count() == 1 && !text.contains('\n');
        let merge = if typing { Merge::Typing } else { Merge::Never };
        self.apply(self.selection.start(), self.selection.end(), &text, merge);
    }

    /// Deletes the selection, or if there is none, `start..end` (char indices).
    /// Used by Backspace and Delete, with or without a whole word.
    pub fn delete(&mut self, start: usize, end: usize) {
        if !self.selection.is_empty() {
            self.apply(
                self.selection.start(),
                self.selection.end(),
                "",
                Merge::Never,
            );
            return;
        }
        let cursor = self.selection.cursor;
        let merge = if end == cursor && end - start == 1 {
            Merge::Backspace
        } else if start == cursor && end - start == 1 {
            Merge::Delete
        } else {
            Merge::Never
        };
        self.apply(start, end.min(self.buffer.len_chars()), "", merge);
    }

    pub fn backspace(&mut self) {
        let cursor = self.selection.cursor;
        self.delete(cursor.saturating_sub(1), cursor);
    }

    pub fn delete_forward(&mut self) {
        let cursor = self.selection.cursor;
        self.delete(cursor, cursor + 1);
    }

    /// Replaces the whole text with `new`, recorded as one edit that covers only
    /// the part that differs, so a single Undo brings everything back.
    pub fn replace_all_text(&mut self, new: &str) {
        let new = normalize_to_lf(new);
        let old = self.buffer.text();
        if old == new {
            return;
        }
        let (prefix, old_end, new_end) = diff_range(&old, &new);
        let start = old[..prefix].chars().count();
        let end = start + old[prefix..old_end].chars().count();
        self.selection = Selection::collapsed(start);
        self.apply(start, end, &new[prefix..new_end], Merge::Never);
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
        self.revision = next_revision();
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
        self.revision = next_revision();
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Merge {
    Typing,
    Backspace,
    Delete,
    Never,
}

/// Compares a rope with a string without copying the rope.
fn rope_eq(rope: &Rope, text: &str) -> bool {
    if rope.len_bytes() != text.len() {
        return false;
    }
    let mut rest = text.as_bytes();
    for chunk in rope.chunks() {
        let (head, tail) = rest.split_at(chunk.len());
        if head != chunk.as_bytes() {
            return false;
        }
        rest = tail;
    }
    true
}

/// The part of `old` that differs from `new`: returns (prefix, old_end, new_end)
/// as byte offsets, always on character boundaries.
pub fn diff_range(old: &str, new: &str) -> (usize, usize, usize) {
    let (ob, nb) = (old.as_bytes(), new.as_bytes());
    let mut prefix = 0;
    let max = ob.len().min(nb.len());
    while prefix < max && ob[prefix] == nb[prefix] {
        prefix += 1;
    }
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let (mut old_end, mut new_end) = (ob.len(), nb.len());
    while old_end > prefix && new_end > prefix && ob[old_end - 1] == nb[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    while !old.is_char_boundary(old_end) || !new.is_char_boundary(new_end) {
        old_end += 1;
        new_end += 1;
    }
    (prefix, old_end, new_end)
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
    fn typing_undoes_a_word_at_a_time() {
        let mut doc = Document::new_empty(DocumentId(1));
        for c in "hello world".chars() {
            doc.insert_text(&c.to_string());
        }
        doc.undo();
        assert_eq!(doc.buffer.text(), "hello");
        doc.undo();
        assert_eq!(doc.buffer.text(), "");
        doc.redo();
        doc.redo();
        assert_eq!(doc.buffer.text(), "hello world");
    }

    #[test]
    fn backspaces_and_deletes_group() {
        let mut doc = Document::from_text(DocumentId(1), "abcdef".into(), None);
        doc.selection = Selection::collapsed(4);
        doc.backspace();
        doc.backspace();
        assert_eq!(doc.buffer.text(), "abef");
        doc.delete_forward();
        assert_eq!(doc.buffer.text(), "abf");
        doc.undo();
        assert_eq!(doc.buffer.text(), "abef");
        doc.undo();
        assert_eq!(doc.buffer.text(), "abcdef");
        assert_eq!(doc.selection, Selection::collapsed(4));
    }

    #[test]
    fn dirty_follows_edits_and_undo() {
        let mut doc = Document::from_text(DocumentId(1), "x".into(), None);
        assert!(!doc.is_dirty());
        let r = doc.revision();
        doc.insert_text("y");
        assert!(doc.revision() != r && doc.is_dirty());
        doc.undo();
        assert!(!doc.is_dirty());
    }

    #[test]
    fn replace_all_is_one_minimal_undo_step() {
        let mut doc = Document::from_text(DocumentId(1), "a cat, a cät".into(), None);
        doc.replace_all_text("a dog, a dög");
        assert_eq!(doc.buffer.text(), "a dog, a dög");
        assert_eq!(
            doc.history.undo().map(|e| e.deleted),
            Some("cat, a cät".into())
        );
    }

    #[test]
    fn diff_range_respects_char_boundaries() {
        assert_eq!(diff_range("aé", "aè"), (1, 3, 3));
        assert_eq!(diff_range("same", "same"), (4, 4, 4));
    }

    #[test]
    fn crlf_normalized_in_buffer() {
        let doc = Document::from_text(DocumentId(1), "a\r\nb\r\n".into(), None);
        assert_eq!(doc.buffer.text(), "a\nb\n");
        assert_eq!(doc.line_ending, LineEnding::CrLf);
        assert_eq!(doc.text_for_save(), "a\r\nb\r\n");
    }
}
