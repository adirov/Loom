use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn lexical(path: &Path) -> io::Result<PathBuf> {
    let mut out = PathBuf::new();
    for component in std::path::absolute(path)?.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    Ok(out)
}

fn linked(path: &Path) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    for existing in path.ancestors() {
        match existing.canonicalize() {
            Ok(resolved) => return lexical(&resolved.join(path.strip_prefix(existing).map_err(io::Error::other)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

fn above(parent: &Path, child: &Path) -> bool {
    if child.starts_with(parent) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(a) = parent.metadata() {
            return child
                .ancestors()
                .filter_map(|p| p.metadata().ok())
                .any(|b| a.dev() == b.dev() && a.ino() == b.ino());
        }
    }
    false
}

pub(super) fn overlaps(source: &Path, destination: &Path) -> io::Result<bool> {
    let a = lexical(source)?;
    let b = lexical(destination)?;
    if above(&a, &b) || above(&b, &a) {
        return Ok(true);
    }
    let a = linked(source)?;
    let b = linked(destination)?;
    Ok(above(&a, &b) || above(&b, &a))
}

pub(super) fn settled<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for pause in [2, 8, 32, 128, 512] {
        match step() {
            Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
                std::thread::sleep(std::time::Duration::from_millis(pause))
            }
            done => return done,
        }
    }
    step()
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    match settled(|| fs::symlink_metadata(path)) {
        Ok(m) if m.is_dir() => settled(|| fs::remove_dir_all(path)),
        Ok(_) => settled(|| fs::remove_file(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub(super) fn copy(source: &Path, target: &Path) -> io::Result<()> {
    let info = fs::symlink_metadata(source)?;
    if info.is_symlink() {
        let to = fs::read_link(source)?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(to, target);
        #[cfg(windows)]
        {
            use std::os::windows::fs::{FileTypeExt, symlink_dir, symlink_file};
            return if info.file_type().is_symlink_dir() { symlink_dir(to, target) } else { symlink_file(to, target) };
        }
    }
    if info.is_dir() {
        fs::create_dir(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else {
        if !info.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        fs::copy(source, target)?;
    }
    Ok(())
}

pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let temp =
            path.with_file_name(format!(".loom-build-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let written = file.write_all(bytes);
    drop(file);
    if let Err(e) = written.and_then(|_| settled(|| fs::rename(&temp, path))) {
        let _ = fs::remove_file(temp);
        return Err(e);
    }
    Ok(())
}

fn lock_folder(shared: &Path, cache: &Path) -> io::Result<PathBuf> {
    let folder = shared.join("loom-screen-build-locks");
    match fs::create_dir_all(&folder) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            let folder = cache.with_file_name(".loom-screen-build-locks");
            fs::create_dir_all(&folder).map(|_| folder)
        }
        made => made.map(|_| folder),
    }
}

pub(super) fn locks(output: &Path, cache: &Path) -> io::Result<Vec<File>> {
    let folder = lock_folder(&std::env::temp_dir(), cache)?;
    let mut paths = Vec::new();
    for path in [output, cache] {
        let destination = linked(path)?;
        let key = destination.to_string_lossy().to_lowercase();
        let hash = crate::screen_build::digest_bytes(0xcbf29ce484222325, key.as_bytes());
        paths.push(folder.join(format!("{:02x}", hash as u8)));
    }
    paths.sort();
    paths.dedup();
    let mut locks = Vec::new();
    for path in paths {
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        file.lock()?;
        locks.push(file);
    }
    Ok(locks)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn locks_lie_beside_the_cache_when_the_shared_folder_refuses() {
        let root = std::env::temp_dir().join(format!("loom-locks-{}", std::process::id()));
        let shared = root.join("shared");
        fs::create_dir_all(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o500)).unwrap();
        let folder = lock_folder(&shared, &root.join("build/cache")).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(folder, root.join("build/.loom-screen-build-locks"));
        assert!(folder.is_dir());
        fs::remove_dir_all(root).unwrap();
    }
}
