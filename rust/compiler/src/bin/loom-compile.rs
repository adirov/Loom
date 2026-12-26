#![forbid(unsafe_code)]

use loom_compiler::{
    ModuleSource, Options, Prelude, compile, dump,
    libraries::{Libraries, Library},
};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, BufRead},
    path::Path,
};

fn read(path: &Path, limit: u64) -> Result<String, String> {
    use std::io::Read;
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_string(&mut text))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if text.len() as u64 > limit {
        return Err(format!("{}: input too large", path.display()));
    }
    Ok(text)
}

fn files(dir: &Path, extension: &str) -> io::Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|s| s.to_str()) == Some(extension) {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [output, profile, modules] = &args[..] else {
        return Err("usage: loom-compile <new-output-dir> <profile-dir|-> <telegram-modules-dir|-> < paths.txt".into());
    };
    let output = Path::new(output);
    let mut libraries = Libraries::standard();
    let mut host = HashMap::new();
    let prelude = if profile != "-" {
        let dir = Path::new(profile);
        for path in files(&dir.join("libraries"), "json")? {
            let library = Library::from_json(&read(&path, 1 << 20)?).map_err(|e| format!("{}: {e}", path.display()))?;
            libraries.declare(library);
        }
        let text = read(&dir.join("prelude.loom"), 16 << 20)?;
        Some(Prelude::parse(&text).map_err(|e| format!("prelude.loom:{e}"))?)
    } else {
        None
    };
    if modules != "-" {
        for path in files(Path::new(modules), "loom")? {
            let name = path.file_stem().and_then(|s| s.to_str()).ok_or("invalid module name")?;
            if !name.ends_with(".test") {
                let id = format!("telegram:{name}");
                host.insert(id.clone(), ModuleSource { id, text: read(&path, 1 << 20)? });
            }
        }
    }
    fs::create_dir(output)?;
    for (index, line) in io::stdin().lock().lines().enumerate() {
        let input = line?;
        let path = Path::new(&input).canonicalize()?;
        let root = path.parent().ok_or("missing directory")?;
        let source = read(&path, 16 << 20)?;
        let resolve = |name: &str, importer: Option<&str>| -> Result<ModuleSource, String> {
            if let Some(module) = host.get(name) {
                return Ok(module.clone());
            }
            if !(name.starts_with("./") || name.starts_with("../")) {
                return Err(format!("unknown module {name}"));
            }
            let base = importer.and_then(|s| Path::new(s).parent()).unwrap_or(root);
            let file = base.join(name).canonicalize().map_err(|e| e.to_string())?;
            if !file.starts_with(root) {
                return Err("module path leaves the source directory".into());
            }
            Ok(ModuleSource { id: file.to_string_lossy().into_owned(), text: read(&file, 1 << 20)? })
        };
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: prelude.as_ref(),
            libraries: &libraries,
            resolver: Some(&resolve),
            source_id: path.to_str(),
            lints: true,
            pixels: false,
        };
        let target = output.join(index.to_string());
        let mut diagnostics = String::new();
        match compile(&source, &options) {
            Ok(result) => {
                for warning in &result.warnings {
                    diagnostics += &format!("{}:{warning} (warning)\n", warning.file.as_ref().unwrap_or(&input));
                }
                if env::var_os("LOOM_DUMP").is_some() {
                    fs::write(target.with_extension("dump"), dump::dump(&result.document, &result.warnings))?;
                }
                match result.document.encoded() {
                    Ok(bytes) => fs::write(target.with_extension("loomb"), bytes)?,
                    Err(message) => diagnostics += &format!("{input}: {message}\n"),
                }
            }
            Err(error) => {
                diagnostics += &format!("{}:{error}\n", error.file.as_ref().unwrap_or(&input));
                if error.file.is_none()
                    && let Some(excerpt) = error.excerpt(&source, 96)
                {
                    diagnostics += &format!("{excerpt}\n");
                }
            }
        }
        fs::write(target.with_extension("stderr"), diagnostics)?;
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match std::thread::Builder::new().stack_size(16 << 20).spawn(|| run().map_err(|e| e.to_string())) {
        Ok(worker) => match worker.join() {
            Ok(Ok(())) => return std::process::ExitCode::SUCCESS,
            Ok(Err(error)) => eprintln!("{error}"),
            Err(_) => eprintln!("compiler thread failed"),
        },
        Err(error) => eprintln!("{error}"),
    }
    std::process::ExitCode::FAILURE
}
