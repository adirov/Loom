use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn is_sidecar(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        [".test.loom", ".mock.loom", ".mock.json"]
            .iter()
            .any(|suffix| n.ends_with(suffix))
    })
}

pub fn sidecar_screen(path: &Path) -> PathBuf {
    path.with_extension("").with_extension("loom")
}

#[cfg(any(windows, test))]
fn skip_entry(attributes: u32, symlink: bool) -> bool {
    const HIDDEN: u32 = 0x2;
    const DIRECTORY: u32 = 0x10;
    const REPARSE: u32 = 0x400;
    attributes & HIDDEN != 0
        || attributes & REPARSE != 0 && (!symlink || attributes & DIRECTORY != 0)
}

pub fn input_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_file() {
        let mut found = vec![path.to_owned()];
        if !is_sidecar(path) && path.extension().is_some_and(|e| e == "loom") {
            found.extend(
                ["test.loom", "mock.loom", "mock.json"]
                    .map(|ext| path.with_extension(ext))
                    .into_iter()
                    .filter(|p| p.exists()),
            );
        }
        return Ok(found);
    }
    let mut found = Vec::new();
    let mut dirs = vec![path.to_owned()];
    while let Some(dir) = dirs.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            #[cfg(windows)]
            if entry.metadata().is_ok_and(|m| {
                use std::os::windows::fs::MetadataExt;
                skip_entry(m.file_attributes(), m.file_type().is_symlink())
            }) {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if !matches!(&*name, "submodules" | "third-party" | "node_modules") {
                    dirs.push(path)
                }
            } else if name.ends_with(".loom") || name.ends_with(".mock.json") {
                found.push(path)
            }
        }
    }
    found.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    if found.is_empty() {
        Err(format!("no Loom sources in {}", path.display()))
    } else {
        Ok(found)
    }
}

pub fn test_files(path: &Path, name: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.exists() {
        return Err(format!("file not found: {}", path.display()));
    }
    let is_test = |p: &Path| p.to_string_lossy().ends_with(".test.loom");
    if path.is_file() {
        let test = if is_test(path) {
            path.to_owned()
        } else {
            path.with_extension("test.loom")
        };
        return if test.exists() {
            Ok(vec![test])
        } else {
            Err(format!("missing test file: {}", test.display()))
        };
    }
    let mut tests = match input_files(path) {
        Ok(files) => files,
        Err(e) if e.starts_with("no Loom sources") => vec![],
        Err(e) => return Err(e),
    };
    tests.retain(|p| is_test(p));
    if tests.is_empty() {
        return Err(format!("no .test.loom files in {}", name.display()));
    }
    Ok(tests)
}

pub fn groups(mut paths: &[PathBuf], fix: bool) -> impl Iterator<Item = &[PathBuf]> {
    std::iter::from_fn(move || {
        let file = paths.first()?;
        let end = 1 + paths
            .iter()
            .skip(1)
            .take_while(|p| is_sidecar(p) && (!fix || sidecar_screen(p) == *file))
            .count();
        let (group, rest) = paths.split_at(end);
        paths = rest;
        Some(group)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_links_reach_the_write_boundary_but_directory_links_are_not_walked() {
        assert!(!skip_entry(0x400, true));
        assert!(skip_entry(0x410, true));
        assert!(skip_entry(0x410, false));
        assert!(skip_entry(0x400, false));
        assert!(skip_entry(0x402, true));
        assert!(skip_entry(0x2, false));
        assert!(!skip_entry(0x10, false));
    }

    #[test]
    fn screen_groups_keep_sidecars_with_their_screen() {
        let files = [
            "a.loom",
            "a.mock.json",
            "a.test.loom",
            "b.loom",
            "c.loom",
            "c.mock.loom",
        ]
        .map(PathBuf::from);
        let grouped = groups(&files, false).collect::<Vec<_>>();
        assert_eq!(grouped, [&files[..3], &files[3..4], &files[4..]]);
        assert_eq!(
            groups(&files[1..4], false)
                .map(<[_]>::len)
                .collect::<Vec<_>>(),
            [2, 1]
        );
        assert!(groups(&[], false).next().is_none());
    }
}
