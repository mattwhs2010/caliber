use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::editor::document::{DiskSignature, LineEnding};
use crate::security;

#[derive(Debug, Clone, Default)]
pub struct SaveOptions {
    /// If set, fail when the on-disk signature differs (concurrent modification).
    pub expected_signature: Option<DiskSignature>,
}

pub struct SaveResult {
    pub path: PathBuf,
    pub disk_signature: Option<DiskSignature>,
}

pub fn save_file(
    path: &Path,
    text: &str,
    line_ending: LineEnding,
    options: &SaveOptions,
) -> Result<SaveResult, String> {
    let path = security::validate_save_path(path)?;

    if let Some(expected) = &options.expected_signature {
        if path.exists() {
            let meta = fs::metadata(&path)
                .map_err(|e| format!("Could not stat {}: {e}", path.display()))?;
            let current = DiskSignature::from_metadata(&meta);
            if &current != expected {
                return Err(
                    "File changed on disk since it was opened. Save As or reload to avoid overwriting changes.".into(),
                );
            }
        }
    }

    // Write through symlinks (common for dotfiles on macOS and Linux) instead of
    // replacing the link itself with a regular file.
    let requested_path = path;
    let path = if security::is_symlink(&requested_path) {
        fs::canonicalize(&requested_path)
            .map_err(|e| format!("Could not resolve {}: {e}", requested_path.display()))?
    } else {
        requested_path.clone()
    };

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);
    if let Some(parent) = &parent {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
    }

    let contents = match line_ending {
        LineEnding::Lf => text.to_string(),
        LineEnding::CrLf => {
            if text.contains('\n') {
                text.replace('\n', "\r\n")
            } else {
                text.to_string()
            }
        }
    };

    // Preserve permissions when overwriting an existing file.
    let existing_perms = fs::metadata(&path).ok().map(|m| m.permissions());

    // Atomic-ish save: write temp file in same directory then rename.
    let tmp_name = tmp_name_for(&path);
    let tmp_path = parent
        .as_ref()
        .unwrap_or(&PathBuf::from("."))
        .join(tmp_name);

    {
        let mut f = fs::File::create(&tmp_path)
            .map_err(|e| format!("Could not write {}: {e}", tmp_path.display()))?;
        f.write_all(contents.as_bytes())
            .map_err(|e| format!("Could not write {}: {e}", tmp_path.display()))?;
        f.sync_all()
            .map_err(|e| format!("Could not flush {}: {e}", tmp_path.display()))?;
    }

    if let Some(perms) = existing_perms {
        let _ = fs::set_permissions(&tmp_path, perms);
    }

    // On Windows, remove the destination before renaming. Elsewhere rename replaces it
    // atomically, so the original is never missing if something goes wrong.
    if cfg!(windows) && path.exists() {
        // Best effort: remove destination. If this fails, try rename anyway.
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) => {
                // Clean up temp and report.
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Could not replace {}: {e}", path.display()));
            }
        }
    }

    fs::rename(&tmp_path, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Could not save {}: {e}", path.display())
    })?;

    let disk_signature = fs::metadata(&path)
        .ok()
        .map(|m| DiskSignature::from_metadata(&m));
    Ok(SaveResult {
        path: requested_path,
        disk_signature,
    })
}

fn tmp_name_for(path: &Path) -> std::ffi::OsString {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "untitled".to_owned());
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::ffi::OsString::from(format!(".{name}.tmp-{nonce}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("text-editor-test-{nonce}-{name}"))
    }

    #[test]
    fn saves_and_preserves_line_endings() {
        let path = temp_path("save.txt");
        save_file(&path, "a\nb\n", LineEnding::CrLf, &SaveOptions::default()).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, b"a\r\nb\r\n");
        let _ = fs::remove_file(path);
    }

    #[cfg(unix)]
    #[test]
    fn overwrites_through_symlink_and_keeps_permissions() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let target = temp_path("target.sh");
        let link = temp_path("link.sh");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o750)).unwrap();
        symlink(&target, &link).unwrap();

        let result = save_file(&link, "new", LineEnding::Lf, &SaveOptions::default()).unwrap();

        assert_eq!(result.path, link);
        assert!(security::is_symlink(&link));
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);
        let _ = fs::remove_file(link);
        let _ = fs::remove_file(target);
    }
}
