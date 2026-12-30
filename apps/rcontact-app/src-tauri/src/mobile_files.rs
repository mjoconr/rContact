//! File paths coming back from the iOS / Android file dialogs, plus helpers
//! for staging an export in the app's Documents folder (so the iOS save
//! picker copies a real file) and for restoring a backup into the vault list.

use std::path::{Path, PathBuf};

/// Turn a dialog result into a filesystem path.
///
/// Desktop dialogs return a plain path. iOS returns a `file://` URI.
/// Android `content://` URIs cannot be opened with normal file I/O.
pub fn dialog_fs_path(raw: &str) -> Result<PathBuf, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("Please choose a file.".into());
    }
    if s.starts_with("content:") {
        return Err(
            "That file location cannot be opened on this device. Save the file to Files, then try again."
                .into(),
        );
    }
    if let Some(rest) = s.strip_prefix("file://") {
        let decoded = percent_decode(rest);
        let path = decoded
            .strip_prefix("localhost")
            .unwrap_or(decoded.as_str());
        if path.is_empty() {
            return Err("Please choose a file.".into());
        }
        return Ok(PathBuf::from(path));
    }
    Ok(PathBuf::from(s))
}

/// Keep only a safe file name (no directories) for a staged export.
pub fn safe_export_name(suggested: &str, fallback_ext: &str) -> String {
    let raw = Path::new(suggested.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let mut name: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    name = name.trim_matches(|c| c == '_' || c == '.').to_string();
    if name.is_empty() {
        name = format!("rContact-export.{fallback_ext}");
    }
    if Path::new(&name).extension().is_none() {
        name.push('.');
        name.push_str(fallback_ext);
    }
    name
}

/// True when `path` is a file sitting directly in `dir`.
pub fn is_direct_child(dir: &Path, path: &Path) -> bool {
    path.parent() == Some(dir) && path.file_name().is_some()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Copy `src` over `dest`, replacing an empty placeholder the iOS save picker
/// may have created. Creates parent folders when needed.
pub fn copy_replacing(src: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create the destination folder: {e}"))?;
        }
    }
    if dest.exists() {
        std::fs::remove_file(dest)
            .map_err(|e| format!("Could not replace the existing file: {e}"))?;
    }
    std::fs::copy(src, dest).map_err(|e| format!("Could not save the file: {e}"))?;
    Ok(())
}

/// After the save picker returns, make sure `dest` holds the staged bytes.
/// The iOS picker copies the staged Documents file, so a matching size is
/// enough; otherwise copy (needed when the picker created an empty file).
pub fn publish_staged(staged: &Path, dest: &Path) -> Result<(), String> {
    let staged_len = std::fs::metadata(staged)
        .map_err(|_| "The export file is missing. Please try again.".to_string())?
        .len();
    if dest.exists() {
        if let Ok(meta) = std::fs::metadata(dest) {
            if meta.len() == staged_len && staged_len > 0 {
                return Ok(());
            }
        }
    }
    copy_replacing(staged, dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_file_uri_and_decodes_spaces() {
        let p = dialog_fs_path("file:///var/mobile/Documents/Home%20backup.vault").unwrap();
        assert_eq!(p, PathBuf::from("/var/mobile/Documents/Home backup.vault"));
    }

    #[test]
    fn keeps_plain_paths() {
        let p = dialog_fs_path("/tmp/Home-backup.vault").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/Home-backup.vault"));
    }

    #[test]
    fn rejects_android_content_uris() {
        assert!(dialog_fs_path("content://downloads/123").is_err());
    }

    #[test]
    fn sanitizes_export_names() {
        assert_eq!(
            safe_export_name("Home Contacts/../x-backup.vault", "vault"),
            "x-backup.vault"
        );
        assert_eq!(safe_export_name("???", "vault"), "rContact-export.vault");
        assert_eq!(
            safe_export_name("Home-backup", "vault"),
            "Home-backup.vault"
        );
    }

    #[test]
    fn publish_copies_when_dest_is_empty_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("staged.vault");
        let dest = dir.path().join("dest.vault");
        std::fs::write(&staged, b"encrypted-bytes").unwrap();
        std::fs::write(&dest, b"").unwrap();
        publish_staged(&staged, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"encrypted-bytes");
    }

    #[test]
    fn publish_keeps_dest_when_picker_already_copied() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("staged.vault");
        let dest = dir.path().join("dest.vault");
        std::fs::write(&staged, b"encrypted-bytes").unwrap();
        std::fs::write(&dest, b"encrypted-bytes").unwrap();
        publish_staged(&staged, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"encrypted-bytes");
    }
}
