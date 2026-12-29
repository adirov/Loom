pub mod driver;
mod profile;
mod screen;

use std::{fs, io::Write, path::Path};

pub const USAGE: &str = include_str!("usage.txt");
pub const HELP: &str = concat!(include_str!("usage.txt"), include_str!("help.txt"));

fn would_overwrite(path: &Path, input: &Path) -> std::io::Result<bool> {
    if path.canonicalize().ok() == Some(input.canonicalize()?) {
        return Ok(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let source = input.metadata()?;
        if let Ok(dest) = path.metadata() {
            return Ok(source.ino() != 0 && source.ino() == dest.ino() && source.dev() == dest.dev());
        }
    }
    Ok(false)
}

fn write_output(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".loomc-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file.write_all(data);
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

type Validate = fn(&[u8]) -> Result<(), String>;

fn compile(args: &[String], validate: Validate) -> Result<u8, Box<dyn std::error::Error>> {
    let Some((input, args)) = args.split_first() else {
        eprint!("{USAGE}");
        return Ok(2);
    };
    if matches!(input.as_str(), "--help" | "-h") {
        print!("{HELP}");
        return Ok(0);
    }
    let option = |flag: &str| args.windows(2).find(|w| w[0] == flag).map(|w| Path::new(&w[1]));
    let libraries: Vec<_> = args.windows(2).filter(|w| w[0] == "--library").map(|w| Path::new(&w[1])).collect();
    let profile = profile::load(input, option("--profile"), option("--modules"), option("--prelude"), &libraries)?;
    let sources = option("--prelude").into_iter().chain(libraries);
    let out = compile_document(&profile, Path::new(""), input, args, sources, validate)?;
    eprint!("{}", out.stderr);
    print!("{}", out.stdout);
    Ok(out.status)
}

pub fn host_profile(
    libraries: crate::libraries::Libraries,
    prelude: Option<crate::Prelude>,
    modules: impl Iterator<Item = (String, String)>,
) -> driver::Profile {
    let host = modules.map(|(id, text)| (id.clone(), crate::ModuleSource { id, text })).collect();
    driver::Profile { libraries, prelude, host, performance_checks: false }
}

pub fn compile_document<'a>(
    profile: &driver::Profile,
    directory: &Path,
    input: &str,
    args: &[String],
    sources: impl Iterator<Item = &'a Path>,
    validate: Validate,
) -> Result<driver::Output, Box<dyn std::error::Error>> {
    let mut flags = args.iter().enumerate().filter(|(_, arg)| *arg == "-o");
    let output = if let Some((index, _)) = flags.next() {
        let Some(path) = args.get(index + 1).filter(|p| !p.is_empty() && !p.starts_with('-') && flags.next().is_none()) else {
            return Ok(driver::Output {
                status: 2,
                stderr: "-o requires exactly one output path\n".into(),
                ..Default::default()
            });
        };
        Some(path)
    } else {
        None
    };
    let dump = args.iter().any(|s| s == "--dump");
    let skip = args.iter().any(|s| s == "--skip-modules");
    let source = directory.join(input);
    let mut out = profile.document_at(&source, input, dump, skip, crate::Trust::App, true, None)?;
    let mut fail = |status, reason: String| {
        out.status = status;
        out.stderr.push_str(&reason);
        out.stderr.push('\n');
        out.stdout.clear();
    };
    if let Some(bytes) = out.bytes.take() {
        if let Err(error) = validate(&bytes) {
            fail(1, format!("{input}: does not decode with the bundled limits (maxDepth 128): {error}"));
        } else if let Some(raw) = output {
            let path = directory.join(raw);
            for source in std::iter::once(source).chain(sources.map(Path::to_owned)) {
                if would_overwrite(&path, &source)? {
                    fail(2, "the output path would overwrite the input source".into());
                    return Ok(out);
                }
            }
            if write_output(&path, &bytes).is_err() {
                fail(1, format!("{raw}: cannot write the output"));
            }
        }
    }
    Ok(out)
}

pub fn run(args: Vec<String>) -> std::process::ExitCode {
    run_checked(args, |_| Ok(()))
}

pub fn run_checked(args: Vec<String>, validate: Validate) -> std::process::ExitCode {
    driver::start(move || compile(&args, validate))
}
