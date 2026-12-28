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
    let output = option("-o");
    let count = args.iter().filter(|s| s.as_str() == "-o").count();
    if count > 1
        || count == 1 && output.is_none_or(|p| p.as_os_str().is_empty() || p.to_string_lossy().starts_with('-'))
    {
        eprintln!("-o requires exactly one output path");
        return Ok(2);
    }
    let dump = args.iter().any(|s| s == "--dump");
    let skip = args.iter().any(|s| s == "--skip-modules");
    let out = profile.document(input, dump, skip, crate::Trust::App, true)?;
    eprint!("{}", out.stderr);
    if let Some(bytes) = &out.bytes
        && let Err(error) = validate(bytes)
    {
        eprintln!("{input}: does not decode with the bundled limits (maxDepth 128): {error}");
        return Ok(1);
    }
    if let (Some(path), Some(bytes)) = (output, out.bytes) {
        let sources = std::iter::once(Path::new(input)).chain(option("--prelude")).chain(libraries);
        for source in sources {
            if would_overwrite(path, source)? {
                eprintln!("the output path would overwrite the input source");
                return Ok(2);
            }
        }
        write_output(path, &bytes).map_err(|_| format!("{}: cannot write the output", path.display()))?;
    }
    print!("{}", out.stdout);
    Ok(out.status)
}

pub fn run(args: Vec<String>) -> std::process::ExitCode {
    run_checked(args, |_| Ok(()))
}

pub fn run_checked(args: Vec<String>, validate: Validate) -> std::process::ExitCode {
    driver::start(move || compile(&args, validate))
}
