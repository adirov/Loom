//! The few `URL` path operations the live registry uses, on plain `/`-separated strings.

use std::path::{Component, Path, PathBuf};

/// `URL.lastPathComponent`.
pub fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "" } else { "/" };
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// `URL.deletingLastPathComponent().path`.
pub fn directory_of(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) => "/".to_string(),
        Some(at) => trimmed[..at].to_string(),
        None if trimmed.is_empty() && !path.is_empty() => "/".to_string(),
        None => ".".to_string(),
    }
}

/// `URL.deletingPathExtension().path`: a name made only of a leading dot has no extension.
pub fn delete_extension(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(at) if at > 0 => {
            let keep = path.trim_end_matches('/');
            keep[..keep.len() - (name.len() - at)].to_string()
        }
        _ => path.to_string(),
    }
}

/// `URL.resolvedFile`: standardize, then resolve the symbolic links that exist.
pub fn resolved_file(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                if !normal.pop() {
                    normal.push("..");
                }
            }
            Component::CurDir => {}
            other => normal.push(other.as_os_str()),
        }
    }
    if let Ok(real) = std::fs::canonicalize(&normal) {
        return real;
    }
    match (
        normal
            .parent()
            .and_then(|parent| std::fs::canonicalize(parent).ok()),
        normal.file_name(),
    ) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => normal,
    }
}
