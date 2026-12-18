use super::selection::Selection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub deleted: String,
    pub inserted: String,
    pub selection_before: Selection,
    pub selection_after: Selection,
}

#[derive(Debug, Default, Clone)]
pub struct History {
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Max number of undo entries.
    limit: usize,
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn push(&mut self, edit: Edit) {
        if edit.deleted.is_empty() && edit.inserted.is_empty() {
            return;
        }
        self.undo.push(edit);
        if self.undo.len() > self.limit {
            let overflow = self.undo.len() - self.limit;
            self.undo.drain(0..overflow);
        }
        self.redo.clear();
    }

    /// The latest edit, for merging a new keystroke into it. None after an undo,
    /// so a merge never rewrites history the user can still redo.
    pub fn last_mergeable(&mut self) -> Option<&mut Edit> {
        if self.redo.is_empty() {
            self.undo.last_mut()
        } else {
            None
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Option<Edit> {
        let edit = self.undo.pop()?;
        self.redo.push(edit.clone());
        Some(edit)
    }

    pub fn redo(&mut self) -> Option<Edit> {
        let edit = self.redo.pop()?;
        self.undo.push(edit.clone());
        Some(edit)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(ins: &str, del: &str) -> Edit {
        Edit {
            start: 0,
            deleted: del.into(),
            inserted: ins.into(),
            selection_before: Selection::collapsed(0),
            selection_after: Selection::collapsed(ins.chars().count()),
        }
    }

    #[test]
    fn undo_redo_roundtrip() {
        let mut h = History::new(100);
        h.push(edit("hi", ""));
        assert!(h.can_undo());
        let e = h.undo().unwrap();
        assert_eq!(e.inserted, "hi");
        assert!(h.can_redo());
        let e2 = h.redo().unwrap();
        assert_eq!(e2.inserted, "hi");
        assert!(!h.can_redo());
    }

    #[test]
    fn push_clears_redo() {
        let mut h = History::new(100);
        h.push(edit("a", ""));
        h.undo();
        assert!(h.can_redo());
        h.push(edit("b", ""));
        assert!(!h.can_redo());
    }

    #[test]
    fn bounded() {
        let mut h = History::new(2);
        h.push(edit("a", ""));
        h.push(edit("b", ""));
        h.push(edit("c", ""));
        let e = h.undo().unwrap();
        assert_eq!(e.inserted, "c");
        let e = h.undo().unwrap();
        assert_eq!(e.inserted, "b");
        assert!(!h.can_undo());
    }
}
