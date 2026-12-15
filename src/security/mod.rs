use std::path::{Path, PathBuf};

/// Basic path validation. We avoid surprising reads/writes outside normal files.
pub fn validate_open_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("Path is empty.".into());
    }
    // Allow any existing file path; symlink target is resolved by metadata checks at load time.
    // We mainly guard against obviously invalid inputs.
    let _ = path;
    Ok(())
}

pub fn validate_save_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("Path is empty.".into());
    }
    // Reject paths whose parent is an existing non-directory (rare but malformed).
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && parent.exists() && !parent.is_dir() {
            return Err(format!("Parent is not a directory: {}", parent.display()));
        }
    }
    Ok(path.to_path_buf())
}

/// Returns true if the path looks like a symlink (metadata, not follow).
pub fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty() {
        assert!(validate_save_path(Path::new("")).is_err());
    }
}
