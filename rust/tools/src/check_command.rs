use crate::arguments::{Arguments, OPTIONS};
use crate::{check::Environment, docs::quote};
use std::{path::Path, process::ExitCode};

fn check(args: &[String], json: bool) -> Result<(bool, String), String> {
    let parsed = Arguments::parse("check", args, OPTIONS, &["--fix", "--dry-run"])?;
    parsed.require("check", 0..=1)?;
    let fix = parsed.flags.contains("--fix");
    let dry = parsed.flags.contains("--dry-run");
    if dry && !fix {
        return Err("--dry-run needs --fix".into());
    }
    let config = parsed.runtime_environment()?;
    let env = config.env;
    let repo = config.root.as_deref();
    let words = parsed.words;
    let raw = words.first().copied().unwrap_or(".");
    if let Some(root) = repo
        && (words.is_empty() || !Path::new(raw).exists())
    {
        return repository(&env, root, words.first().copied(), fix, dry, json);
    }
    let path = Path::new(raw)
        .canonicalize()
        .map_err(|_| format!("screen or path not found: {raw}"))?;
    let report = env.run(&path, fix, dry)?;
    Ok((
        report.ok(),
        if json {
            report.json()
        } else {
            report.text(fix, dry)
        },
    ))
}

pub fn run(args: &[String]) -> ExitCode {
    let json = args.iter().any(|s| s == "--json");

    match check(args, json) {
        Ok((ok, text)) => {
            println!("{text}");
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            if json {
                println!("{{\"error\":{},\"ok\":false}}", quote(&error))
            } else {
                eprintln!("{error}")
            }
            ExitCode::FAILURE
        }
    }
}

fn repository(
    env: &Environment,
    root: &Path,
    id: Option<&str>,
    fix: bool,
    dry: bool,
    json: bool,
) -> Result<(bool, String), String> {
    let screens = crate::files::screens(root, true);
    if let Some(id) = id {
        let path = screens
            .get(id)
            .ok_or_else(|| format!("screen or path not found: {id}"))?;
        let report = env.run(&path.canonicalize().map_err(|e| e.to_string())?, fix, dry)?;
        return Ok((
            report.ok(),
            if json {
                report.json()
            } else {
                report.text(fix, dry)
            },
        ));
    }
    if screens.is_empty() {
        return Err(format!("no Loom screens in {}", root.display()));
    }
    let mut files = Vec::new();
    for file in screens.into_values() {
        files.extend(crate::check::input_files(
            &file.canonicalize().map_err(|e| e.to_string())?,
        )?)
    }
    files.sort();
    let report = env.run_files(&files, root, fix, dry)?;
    Ok((
        report.ok(),
        if json {
            report.json()
        } else {
            report.text(fix, dry)
        },
    ))
}
