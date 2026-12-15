use std::fs;
use std::path::{Path, PathBuf};

use crate::editor::document::{DiskSignature, LineEnding};
use crate::security;

#[derive(Debug, Clone)]
pub struct LoadedFile {
    pub path: PathBuf,
    pub text: String,
    pub line_ending: LineEnding,
    pub disk_signature: Option<DiskSignature>,
    pub lossy_utf8: bool,
}

/// Maximum size we load fully into memory by default (100 MB).
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

pub fn load_file(path: &Path) -> Result<LoadedFile, String> {
    security::validate_open_path(path)?;
    let meta = fs::metadata(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("Not a regular file: {}", path.display()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "File is too large to open safely ({} MB). Limit is {} MB.",
            meta.len() / (1024 * 1024),
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }

    let bytes = fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let (text, lossy_utf8) = decode_text(&bytes);
    let line_ending = LineEnding::detect(&text);
    let text = normalize_to_lf(&text);

    Ok(LoadedFile {
        path: path.to_path_buf(),
        text,
        line_ending,
        disk_signature: Some(DiskSignature::from_metadata(&meta)),
        lossy_utf8,
    })
}

fn decode_text(bytes: &[u8]) -> (String, bool) {
    // Handle UTF-8 BOM.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_owned(), false),
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), true),
    }
}

fn normalize_to_lf(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_invalid_utf8_lossy() {
        let (text, lossy) = decode_text(b"hi\xFFthere");
        assert!(lossy);
        assert!(text.contains("hi"));
        assert!(text.contains("there"));
    }

    #[test]
    fn strips_bom() {
        let (text, lossy) = decode_text(b"\xEF\xBB\xBFhello");
        assert!(!lossy);
        assert_eq!(text, "hello");
    }
}
