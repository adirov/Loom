use super::driver::{Profile, read};
use crate::{
    Prelude, Value,
    libraries::{
        Library,
        manifest::{metadata, required},
    },
};
use loom_vectors::{
    table::{MAX_ICON_SET_BYTES, MAX_ICON_SET_ENTRIES, Table},
    vector::Limits,
};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

fn file_error(error: io::Error) -> String {
    if cfg!(target_os = "macos") && error.kind() == io::ErrorKind::NotFound {
        return "Error Domain=NSPOSIXErrorDomain Code=2 \"No such file or directory\"".into();
    }
    error.to_string()
}

fn bytes(path: &Path, limit: usize, too_large: &str) -> Result<Vec<u8>, String> {
    let file = super::driver::open(path).map_err(file_error)?;
    let meta = file.metadata().map_err(file_error)?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("Invalid file size or type".into());
    }
    if meta.len() > limit as u64 {
        return Err(too_large.into());
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64 + 1).read_to_end(&mut buf).map_err(file_error)?;
    if buf.len() > limit {
        return Err(too_large.into());
    }
    Ok(buf)
}

fn json_bytes(path: &Path) -> Result<Vec<u8>, String> {
    bytes(path, 2 << 20, "Invalid file size or type")
}

fn resolve(root: &Path, path: &str) -> Result<PathBuf, String> {
    let outside = || format!("{path} is outside the profile");
    if path.is_empty() || path.starts_with(['/', '\\']) || path.chars().nth(1) == Some(':') {
        return Err(outside());
    }
    let mut current = root.to_owned();
    for component in Path::new(path).components() {
        match component {
            std::path::Component::Normal(name) => current.push(name),
            std::path::Component::CurDir => continue,
            std::path::Component::ParentDir if current != root => {
                current.pop();
            }
            _ => return Err(outside()),
        }
    }
    if current == root {
        return Err(outside());
    }
    let canonical = current.canonicalize().map_err(file_error)?;
    if canonical == root || !canonical.starts_with(root) {
        return Err(outside());
    }
    Ok(canonical)
}

fn load_directory(profile: &mut Profile, dir: &Path) -> Result<Option<String>, String> {
    let root = dir.canonicalize().map_err(file_error)?;
    let data = metadata(&json_bytes(&resolve(&root, "profile.json")?)?)?;
    required(&data, "name")?.as_str().ok_or("Expected a string")?;
    let path = |v: &Value| resolve(&root, v.as_str().ok_or("Expected a string")?);
    let file = |key: &str| data.get(key).filter(|v| !matches!(v, Value::Null)).map(path).transpose();
    let source = |name: &str| file(name)?.map(|p| read(&p, 16 << 20)).transpose();
    let prelude = source("prelude")?;
    source("preludeDocs")?;
    if let Some(v) = data.get("docs").filter(|v| !matches!(v, Value::Null)) {
        for (name, item) in v.as_record().ok_or("Expected a dictionary")?.iter() {
            if (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                read(&path(item)?, 16 << 20)?;
            }
        }
    }
    for v in required(&data, "libraries")?.as_list().ok_or("Expected an array")? {
        profile.libraries.declare(Library::from_manifest(&json_bytes(&path(v)?)?)?);
    }
    if let Some(modules) = data.get("modules").and_then(Value::as_record) {
        for (name, entry) in modules.iter() {
            if !name.split_once(':').is_some_and(|(prefix, key)| {
                !prefix.is_empty() && prefix != "loom" && !key.is_empty() && !name.contains(['/', '\\'])
            }) {
                return Err(format!("Invalid host module {name}"));
            }
            let text = read(&path(entry)?, 1 << 20)?.replace("\r\n", "\n");
            let id = name.to_string();
            profile.host.entry(id.clone()).or_insert(crate::ModuleSource { id, text });
        }
    }
    if let Some(p) = file("icons")? {
        let table = Table::open(bytes(&p, MAX_ICON_SET_BYTES, "Icon table too large")?, Limits::SKIN_ICON)?;
        if table.len() > MAX_ICON_SET_ENTRIES {
            return Err("Too many icons".into());
        }
    }
    if let Some(p) = file("contracts")? {
        let catalog = metadata(&json_bytes(&p)?)?;
        if let Some(version) = catalog.get("version").and_then(Value::as_int) {
            if version != 1 {
                return Err(format!("Unsupported contract catalog version {version}"));
            }
            required(&catalog, "contracts")?.as_record().ok_or("Expected a dictionary")?;
        }
    }
    source("referencePrelude")?;
    Ok(prelude)
}

pub fn load(
    input: &str,
    dir: Option<&Path>,
    modules: Option<&Path>,
    prelude: Option<&Path>,
    libraries: &[&Path],
) -> Result<Profile, Box<dyn std::error::Error>> {
    let mut profile = Profile::load(None, modules, None, &[])?;
    let mut source = None;
    if let Some(path) = dir {
        source = load_directory(&mut profile, path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if let Some(path) = prelude {
        source = Some(read(path, 16 << 20).map_err(|_| format!("{}: cannot read the prelude", path.display()))?);
    }
    for path in libraries {
        let library = json_bytes(path)
            .and_then(|data| Library::from_manifest(&data))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        profile.libraries.declare_if_absent(library);
    }
    if let Some(text) = source {
        profile.prelude = Some(Prelude::parse(&text).map_err(|e| {
            let snippet = read(Path::new(input), 16 << 20).ok().and_then(|source| e.excerpt(&source, 96));
            let mut result = format!("{input}:{e}");
            if let Some(s) = snippet {
                result.push('\n');
                result.push_str(&s)
            }
            result
        })?);
    }
    Ok(profile)
}
