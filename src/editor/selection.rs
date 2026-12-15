#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    /// Cursor position as a char index.
    pub cursor: usize,
    /// Anchor position as a char index. When equal to cursor, there is no selection.
    pub anchor: usize,
}

impl Selection {
    pub fn collapsed(pos: usize) -> Self {
        Self {
            cursor: pos,
            anchor: pos,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cursor == self.anchor
    }

    pub fn start(&self) -> usize {
        self.cursor.min(self.anchor)
    }

    pub fn end(&self) -> usize {
        self.cursor.max(self.anchor)
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        self.start()..self.end()
    }
}
