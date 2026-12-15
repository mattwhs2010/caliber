use ropey::Rope;

use super::selection::Selection;

/// Rope-backed text buffer. All indices are char indices unless stated otherwise.
#[derive(Debug, Clone)]
pub struct TextBuffer {
    rope: Rope,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self { rope: Rope::new() }
    }
}

impl TextBuffer {
    pub fn from_text(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn len_lines(&self) -> usize {
        self.rope.len_lines().max(1)
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    pub fn clamp_char_index(&self, index: usize) -> usize {
        index.min(self.len_chars())
    }

    pub fn line_col(&self, char_index: usize) -> (usize, usize) {
        let idx = self.clamp_char_index(char_index);
        let line = self.rope.char_to_line(idx);
        let line_start = self.rope.line_to_char(line);
        (line + 1, idx - line_start + 1)
    }

    pub fn char_index_from_line_col(&self, line: usize, col: usize) -> usize {
        let line_idx = line
            .saturating_sub(1)
            .min(self.len_lines().saturating_sub(1));
        let line_start = self.rope.line_to_char(line_idx);
        let line_len = self.line_len_chars(line_idx);
        line_start + col.saturating_sub(1).min(line_len)
    }

    pub fn line_len_chars(&self, line_idx: usize) -> usize {
        if line_idx >= self.rope.len_lines() {
            return 0;
        }
        let line = self.rope.line(line_idx);
        let mut len = line.len_chars();
        // Exclude line ending from logical line length.
        if len > 0 {
            let last = line.char(len - 1);
            if last == '\n' {
                len -= 1;
                if len > 0 && line.char(len - 1) == '\r' {
                    len -= 1;
                }
            } else if last == '\r' {
                len -= 1;
            }
        }
        len
    }

    pub fn insert(&mut self, char_idx: usize, text: &str) -> usize {
        let idx = self.clamp_char_index(char_idx);
        self.rope.insert(idx, text);
        idx
    }

    pub fn delete_range(&mut self, start: usize, end: usize) -> String {
        let start = self.clamp_char_index(start);
        let end = self.clamp_char_index(end);
        if start >= end {
            return String::new();
        }
        let removed = self.rope.slice(start..end).to_string();
        self.rope.remove(start..end);
        removed
    }

    pub fn replace_range(&mut self, start: usize, end: usize, text: &str) -> String {
        let removed = self.delete_range(start, end);
        let start = self.clamp_char_index(start);
        self.rope.insert(start, text);
        removed
    }

    pub fn delete_selection(&mut self, selection: Selection) -> (usize, String) {
        if selection.is_empty() {
            return (selection.cursor, String::new());
        }
        let start = selection.start();
        let removed = self.delete_range(start, selection.end());
        (start, removed)
    }

    pub fn line_text(&self, line_idx: usize) -> String {
        if line_idx >= self.rope.len_lines() {
            return String::new();
        }
        let mut s = self.rope.line(line_idx).to_string();
        while s.ends_with('\n') || s.ends_with('\r') {
            s.pop();
        }
        s
    }

    pub fn slice(&self, start: usize, end: usize) -> String {
        let start = self.clamp_char_index(start);
        let end = self.clamp_char_index(end.max(start));
        self.rope.slice(start..end).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_delete() {
        let mut b = TextBuffer::from_text("hello");
        b.insert(5, " world");
        assert_eq!(b.text(), "hello world");
        let removed = b.delete_range(5, 11);
        assert_eq!(removed, " world");
        assert_eq!(b.text(), "hello");
    }

    #[test]
    fn unicode_indices() {
        let mut b = TextBuffer::from_text("héllo 🌍");
        assert_eq!(b.len_chars(), 7); // h, é, l, l, o, space, 🌍
        assert_eq!(b.line_col(2), (1, 3));
        b.insert(6, "!");
        assert_eq!(b.text(), "héllo !🌍");
    }

    #[test]
    fn line_col_round_trip() {
        let b = TextBuffer::from_text("one\ntwo\nthree");
        assert_eq!(b.line_col(0), (1, 1));
        assert_eq!(b.line_col(4), (2, 1));
        assert_eq!(b.char_index_from_line_col(2, 2), 5);
        assert_eq!(b.char_index_from_line_col(3, 6), 13);
    }

    #[test]
    fn replace_range() {
        let mut b = TextBuffer::from_text("foo bar baz");
        let removed = b.replace_range(4, 7, "qux");
        assert_eq!(removed, "bar");
        assert_eq!(b.text(), "foo qux baz");
    }
}
