#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    /// 0-based char index into the buffer.
    pub index: usize,
}

impl Cursor {
    pub fn new(index: usize) -> Self {
        Self { index }
    }
}
