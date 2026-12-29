use loom_compiler::ModuleSource;
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub(crate) fn shown_path(path: &str) -> &str {
    let short = path.strip_prefix("/private").filter(|path| {
        cfg!(target_os = "macos")
            && ["/var", "/tmp", "/etc"]
                .iter()
                .any(|folder| Path::new(path).starts_with(folder))
    });
    short.unwrap_or(path)
}

pub(crate) fn report_path(path: PathBuf) -> PathBuf {
    if cfg!(target_os = "macos")
        && let Some(text) = path.to_str()
    {
        let short = shown_path(text);
        if !short.is_ascii() {
            return loom_strings::macos_file_name(short).into();
        }
        if short != text {
            return short.into();
        }
    }
    path
}

#[test]
fn path_aliases_match_whole_directory_names() {
    for path in ["/tmp", "/var/folders/a", "/etc/example"] {
        let full = format!("/private{path}");
        let expected = if cfg!(target_os = "macos") {
            path
        } else {
            &full
        };
        assert_eq!(shown_path(&full), expected);
    }
    for path in [
        "/private/tmpfile",
        "/private/variants",
        "/other/private/tmp",
    ] {
        assert_eq!(shown_path(path), path);
    }
}

pub(crate) fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    let mut parts = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        if part == Component::ParentDir {
            parts.pop();
        } else {
            parts.push(part)
        }
    }
    Ok(parts)
}

fn posix(error: std::io::Error) -> String {
    if cfg!(unix)
        && let Some(code) = error.raw_os_error()
    {
        let description = error.to_string();
        let text = description
            .split_once(" (os error ")
            .map_or(description.as_str(), |(s, _)| s);
        return format!("Error Domain=NSPOSIXErrorDomain Code={code} \"{text}\"");
    }
    error.to_string()
}

pub fn bytes(path: &Path, limit: usize, allow_empty: bool) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(posix)?;
    if !meta.is_file() || (!allow_empty && meta.len() == 0) || meta.len() > limit as u64 {
        return Err("Invalid file size or type".into());
    }
    let file = fs::File::open(path).map_err(posix)?;
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(posix)?;
    if data.len() > limit {
        return Err("File exceeds its size limit".into());
    }
    Ok(data)
}

pub fn profile_path(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let fail = || format!("{raw} is outside the profile");
    if raw.is_empty() || raw.starts_with(['/', '\\']) || raw.as_bytes().get(1) == Some(&b':') {
        return Err(fail());
    }
    let mut depth = 0usize;
    for part in Path::new(raw).components() {
        match part {
            std::path::Component::ParentDir => depth = depth.checked_sub(1).ok_or_else(fail)?,
            std::path::Component::Normal(_) => depth += 1,
            std::path::Component::CurDir => {}
            _ => return Err(fail()),
        }
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = root.join(raw).canonicalize().map_err(|e| e.to_string())?;
    if path == root || !path.starts_with(root) {
        return Err(fail());
    }
    Ok(path)
}

pub fn module_root(file: &Path) -> &Path {
    let dir = file.parent().unwrap_or(file);
    dir.ancestors()
        .find(|p| p.file_name().is_some_and(|s| s == "Loom"))
        .unwrap_or(dir)
}

pub(crate) fn read_error(path: &Path, e: std::io::Error) -> String {
    if cfg!(target_os = "macos") && e.kind() == std::io::ErrorKind::NotFound {
        loom_compiler::command::driver::missing_module(path)
    } else {
        e.to_string()
    }
}

pub(crate) fn module_file(
    root: &Path,
    name: &str,
    importer: Option<&str>,
) -> Result<(PathBuf, Vec<u8>), String> {
    module_file_observing(root, name, importer, &|_| {})
}

fn module_file_observing(
    root: &Path,
    name: &str,
    importer: Option<&str>,
    observe: &dyn Fn(&Path),
) -> Result<(PathBuf, Vec<u8>), String> {
    if name
        .split_once(':')
        .is_some_and(|(prefix, _)| !prefix.contains('/'))
    {
        return Err("expected a relative .loom module path or a built-in loom: module".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let directory = if let Some(importer) = importer {
        let parent = Path::new(importer)
            .parent()
            .ok_or("module importer leaves the source directory")?;
        let parent = parent.canonicalize().map_err(|e| e.to_string())?;
        if !parent.starts_with(&root) {
            return Err("module importer leaves the source directory".into());
        }
        parent
    } else {
        root.clone()
    };
    let path = directory.join(name);
    let path = path.canonicalize().map_err(|e| read_error(&path, e))?;
    if path == root || !path.starts_with(&root) {
        return Err("module path leaves the source directory".into());
    }
    observe(&path);
    let data = bytes(&path, 1 << 20, true)
        .map_err(|_| "module must be a regular file of at most 1 MiB")?;
    Ok((path, data))
}

pub(crate) fn module_text(data: Vec<u8>) -> Result<String, String> {
    let mut text = String::from_utf8(data).map_err(|_| "module must be UTF-8 and at most 1 MiB")?;
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

pub fn module(root: &Path, name: &str, importer: Option<&str>) -> Result<ModuleSource, String> {
    module_observing(root, name, importer, &|_| {})
}

pub(crate) fn module_observing(
    root: &Path,
    name: &str,
    importer: Option<&str>,
    observe: &dyn Fn(&Path),
) -> Result<ModuleSource, String> {
    let (path, data) = module_file_observing(root, name, importer, observe)?;
    let text = module_text(data)?;
    Ok(ModuleSource {
        id: path.to_string_lossy().into_owned(),
        text,
    })
}

pub fn text_resource(file: &Path, name: &str) -> Option<String> {
    let folder = file.parent().unwrap_or(file);
    let path = profile_path(folder, name).ok()?;
    String::from_utf8(bytes(&path, loom_svg::Limits::APP.max_source_bytes, true).ok()?).ok()
}

pub fn compile_checked(
    source: &str,
    options: &loom_compiler::Options<'_>,
) -> Result<loom_compiler::Compiled, loom_compiler::CompileError> {
    compile_file(source, options, true)
}

pub fn compile_file(
    source: &str,
    options: &loom_compiler::Options<'_>,
    performance_checks: bool,
) -> Result<loom_compiler::Compiled, loom_compiler::CompileError> {
    let Some(file) = options.source_id.map(Path::new) else {
        return if performance_checks {
            loom_compiler::compile_with_performance_checks(source, options)
        } else {
            loom_compiler::compile(source, options)
        };
    };
    with_assets(file, |resource, binary| {
        loom_compiler::compile_with_assets(
            source,
            options,
            resource,
            binary,
            None,
            performance_checks,
        )
    })
}

pub fn compile_symbols(
    file: &Path,
    source: &str,
    options: &loom_compiler::Options<'_>,
) -> Result<loom_compiler::Compiled, loom_compiler::CompileError> {
    with_assets(file, |resource, binary| {
        loom_compiler::compile_with_symbols(source, options, resource, binary)
    })
}

fn with_assets<T>(
    file: &Path,
    compile: impl FnOnce(loom_compiler::Resources<'_>, loom_compiler::BinaryAssets<'_>) -> T,
) -> T {
    let root = module_root(file);
    let resource = |name: &str| text_resource(file, name);
    let binary = |name: &str, importer: Option<&str>| {
        module_file(root, name, importer).map(|(_, bytes)| bytes)
    };
    compile(&resource, &binary)
}

pub fn check(
    source: &str,
    options: &loom_compiler::Options<'_>,
    on_parsed: &mut dyn FnMut(),
) -> Result<loom_compiler::Compiled, loom_compiler::CompileError> {
    let Some(file) = options.source_id.map(Path::new) else {
        return loom_compiler::check(source, options, on_parsed);
    };
    with_assets(file, |resource, binary| {
        loom_compiler::check_with_assets(source, options, resource, binary, on_parsed)
    })
}

pub fn is_module(source: &str) -> bool {
    parse_module(source).is_some()
}

pub fn parse_module(source: &str) -> Option<loom_compiler::syntax::FileAst> {
    use loom_compiler::{Lexer, Parser, syntax::Stmt};
    let tokens = Lexer::new(source, 0, 1).tokens().ok()?;
    let file = Parser::new(tokens, false).file(false).ok()?;
    let is_module = file.roots.is_empty()
        && file.handlers.is_empty()
        && file.sources.is_empty()
        && file.meta.is_empty()
        && file.requirements.is_empty()
        && file.shaders.is_empty()
        && file.voxels.is_empty()
        && file.game_assets.is_empty()
        && file.title.is_empty()
        && file
            .state
            .iter()
            .all(|(name, _, _)| file.constant_names.contains(name))
        && (!file.components.is_empty()
            || !file.functions.is_empty()
            || file.action_functions.values().any(|f| {
                !f.is_async
                    && matches!(
                        f.body.as_slice(),
                        [Stmt::Host(..) | Stmt::CallAction { .. }]
                    )
            })
            || !file.state.is_empty()
            || !file.types.is_empty()
            || !file.module_imports.is_empty());
    is_module.then_some(file)
}

pub fn screens(root: &Path, exclude_modules: bool) -> std::collections::BTreeMap<String, PathBuf> {
    matching_screens(root, exclude_modules, None)
}

pub(crate) fn matching_screens(
    root: &Path,
    exclude_modules: bool,
    id: Option<&str>,
) -> std::collections::BTreeMap<String, PathBuf> {
    let mut screens = std::collections::BTreeMap::new();
    if let Ok(packages) = fs::read_dir(root.join("packages")) {
        for package in packages.flatten() {
            let sources = package.path().join("Sources");
            if let Ok(targets) = fs::read_dir(&sources) {
                let folders = targets.flatten().map(|target| target.path());
                for folder in std::iter::once(sources).chain(folders) {
                    if let Ok(items) = fs::read_dir(folder.join("Loom")) {
                        for file in items.flatten() {
                            let path = file.path();
                            if path.extension().is_some_and(|e| e == "loom")
                                && let Some(stem) = path.file_stem().and_then(|n| n.to_str())
                                && id.is_none_or(|name| name == stem)
                                && !stem.ends_with(".test")
                                && !stem.ends_with(".mock")
                            {
                                if exclude_modules
                                    && !path.with_extension("loomb").exists()
                                    && !path.is_symlink()
                                    && bytes(&path, 1 << 20, true)
                                        .and_then(module_text)
                                        .is_ok_and(|text| is_module(&text))
                                {
                                    continue;
                                }
                                screens.insert(stem.to_owned(), path);
                            }
                        }
                    }
                }
            }
        }
    }
    screens
}

#[test]
fn checking_one_id_keeps_the_same_module_and_sidecar_rules() {
    let root = std::env::temp_dir().join(format!("loom-check-id-{}", std::process::id()));
    let pages = root.join("packages/Chat/Sources/Chat/Loom");
    fs::create_dir_all(&pages).unwrap();
    for name in ["chat", "chat.list", "chat.list.test", "chat.list.mock"] {
        fs::write(pages.join(format!("{name}.loom")), r#"Text("Chat")"#).unwrap();
    }
    fs::write(
        pages.join("row.loom"),
        "component Row(label) { Text(label) }",
    )
    .unwrap();
    let select = |id| matching_screens(&root, true, Some(id));
    let selected = select("chat.list");
    assert_eq!(selected.len(), 1);
    assert_eq!(selected["chat.list"], pages.join("chat.list.loom"));
    for id in ["row", "chat.list.mock", "chat.list.test", "missing"] {
        assert!(select(id).is_empty());
    }
    assert_eq!(screens(&root, true).len(), 2);
    fs::remove_dir_all(root).unwrap();
}

pub(crate) fn entry_path(path: &Path) -> std::io::Result<PathBuf> {
    if path.is_symlink()
        && path.is_file()
        && let Some(name) = path.file_name()
    {
        return Ok(path.with_file_name(".").canonicalize()?.join(name));
    }
    path.canonicalize()
}

pub(crate) fn named_screen(root: Option<&Path>, raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    let input = if cfg!(target_os = "macos")
        && path.is_absolute()
        && path.components().any(|part| part == Component::ParentDir)
    {
        path.canonicalize().or_else(|_| absolute(path))
    } else {
        absolute(path)
    };
    if let Ok(file) = input
        && file.exists()
    {
        return Some(report_path(file));
    }
    let screens = matching_screens(root?, false, Some(raw));
    entry_path(screens.get(raw)?).ok()
}

pub fn screen(root: Option<&Path>, raw: &str) -> Option<PathBuf> {
    Path::new(raw)
        .canonicalize()
        .ok()
        .or_else(|| screens(root?, false).get(raw)?.canonicalize().ok())
}

pub fn valid_id(id: &str) -> bool {
    (1..=96).contains(&id.len())
        && !id.contains("..")
        && !id.starts_with('.')
        && id != "components"
        && !id.ends_with(".default")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
