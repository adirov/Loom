//! The few `URL` path operations the live registry uses, on plain `/`-separated strings.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// A real path in the form Swift's `URL.path` has on Windows: no `\\?\` verbatim prefix, `\\?\UNC\server\share`
/// as `//server/share`, and `/` for every separator. Pure text, so it can be checked on every system.
pub fn windows_form(text: &str) -> String {
    let rest = if let Some(unc) = text
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| text.strip_prefix("//?/UNC/"))
    {
        format!("//{unc}")
    } else if let Some(plain) = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\\.\"))
        .or_else(|| text.strip_prefix("//?/"))
    {
        plain.to_string()
    } else {
        text.to_string()
    };
    rest.replace('\\', "/")
}

/// The text of a path as the live registry compares it: `/`-separated. Only Windows needs the change, as
/// `\` is an ordinary file name character elsewhere.
pub fn path_text(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        windows_form(&text)
    } else {
        text.into_owned()
    }
}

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
        return native(real);
    }
    match (
        normal
            .parent()
            .and_then(|parent| std::fs::canonicalize(parent).ok()),
        normal.file_name(),
    ) {
        (Some(parent), Some(name)) => native(parent).join(name),
        _ => normal,
    }
}

/// On Windows, a real path rewritten by [`windows_form`]; anywhere else, the path itself.
pub fn native(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path_text(&path))
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::windows_form;

    #[test]
    fn windows_forms_become_swift_paths() {
        assert_eq!(windows_form(r"\\?\C:\Users\me\Loom"), "C:/Users/me/Loom");
        assert_eq!(windows_form(r"C:\Users\me\Loom\a.loom"), "C:/Users/me/Loom/a.loom");
        assert_eq!(windows_form(r"\\?\UNC\server\share\Loom"), "//server/share/Loom");
        assert_eq!(windows_form(r"\\.\C:\Loom"), "C:/Loom");
        assert_eq!(windows_form(r"C:\Loom/a\b.loom"), "C:/Loom/a/b.loom");
        assert_eq!(windows_form("/Users/me/Loom"), "/Users/me/Loom");
        assert_eq!(windows_form(""), "");
    }
}

pub(super) fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

pub(super) fn enumerate(directory: &Path, visit: &mut dyn FnMut(&Path, bool)) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !hidden(path))
        .collect();
    entries.sort();
    for entry in entries {
        let is_directory = fs::symlink_metadata(&entry).is_ok_and(|info| info.is_dir());
        visit(&entry, is_directory);
        if is_directory {
            enumerate(&entry, visit);
        }
    }
}
