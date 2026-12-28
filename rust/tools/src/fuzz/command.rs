
use super::{Target, driver};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, PartialEq, Eq)]
pub struct RunResult {
    pub exit_code: u8,
    pub stderr: String,
}

fn option<'a>(name: &str, args: &'a [String]) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).map(String::as_str)
}

pub fn handles(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("fuzz") => true,
        Some("fuzz-run" | "fuzz-input") => true,
        _ => false,
    }
}

pub fn run(args: &[String]) -> ExitCode {
    ExitCode::from(run_host(args, None, None))
}

pub fn run_host(args: &[String], directory: Option<&str>, prelude: Option<&str>) -> u8 {
    let targets = if args.first().is_some_and(|arg| arg == "fuzz") {
        option("--targets", args).and_then(Target::list).unwrap_or_else(|| Target::ALL.to_vec())
    } else {
        args.get(1).and_then(|name| Target::named(name)).into_iter().collect()
    };
    let corpus = super::HostCorpus::load(&targets, option("--repo", args), directory, prelude);
    let previous = super::HOST.replace(corpus);
    let result = run_code(args);
    super::HOST.set(previous);
    result
}

fn run_code(args: &[String]) -> u8 {
    match args.first().map(String::as_str) {
        Some("fuzz") => {
            let executable = env::current_exe().unwrap_or_else(|_| PathBuf::from(&args[0]));
            let result = run_fuzz(args, &executable, &mut |line| println!("{line}"));
            eprint!("{}", result.stderr);
            result.exit_code
        }
        Some("fuzz-input") => print_inputs(args),
        _ => run_child(args),
    }
}

pub fn run_fuzz(args: &[String], executable: &std::path::Path, log: &mut dyn FnMut(&str)) -> RunResult {
    let targets = match option("--targets", args) {
        Some(names) => Target::list(names),
        None => Some(Target::ALL.to_vec()),
    };
    let Some(targets) = targets else {
        let names = Target::ALL.map(Target::name).join(", ");
        return RunResult { exit_code: 2, stderr: format!("--targets takes a comma-separated list of {names}\n") };
    };
    let seed = match option("--seed", args) {
        Some(raw) => match raw.parse::<u64>() {
            Ok(seed) => seed,
            Err(_) => return RunResult { exit_code: 2, stderr: "--seed takes an unsigned integer\n".into() },
        },
        None => SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs()),
    };
    let seconds = match option("--seconds", args) {
        Some(raw) => match raw.parse::<f64>() {
            Ok(seconds) if seconds.is_finite() && seconds > 0.0 => seconds,
            _ => return RunResult { exit_code: 2, stderr: "--seconds takes a positive finite number\n".into() },
        },
        None => 60.0,
    };
    let out = option("--out", args).map(PathBuf::from).unwrap_or_else(|| env::temp_dir().join("loom-fuzz"));
    let names = targets.iter().map(|target| target.name()).collect::<Vec<_>>().join(", ");
    log(&format!("fuzzing {names} with seed {seed}; failures go to {}", out.display()));
    let extra = option("--repo", args).map(|root| vec!["--repo".into(), root.to_owned()]).unwrap_or_default();
    let failures = driver::run(executable, &extra, &targets, seconds, seed, &out, 10.0, 400, log);
    RunResult { exit_code: u8::from(!failures.is_empty()), stderr: String::new() }
}

pub fn run_child(args: &[String]) -> u8 {
    let parsed = (|| {
        let target = Target::named(args.get(1)?)?;
        let seed = args.get(2)?.parse::<u64>().ok()?;
        let start = args.get(3)?.parse::<i64>().ok()?;
        let count = args.get(4)?.parse::<i64>().ok()?;
        Some((target, seed, start, count))
    })();
    let Some((target, seed, start, count)) = parsed else { return 2 };
    driver::child(target, seed, start, count);
    0
}

fn print_inputs(args: &[String]) -> u8 {
    let parsed = (|| {
        let target = Target::named(args.get(1)?)?;
        let seed = args.get(2)?.parse::<u64>().ok()?;
        let start = args.get(3)?.parse::<i64>().ok()?;
        let count = args.get(4)?.parse::<i64>().ok()?;
        Some((target, seed, start, count))
    })();
    let Some((target, seed, start, count)) = parsed else { return 2 };
    let describe = args.iter().any(|arg| arg == "--describe");
    for i in start..start.saturating_add(count) {
        let bytes = if describe { Some(super::vm::describe(seed, i).into_bytes()) } else { super::input(target, seed, i) };
        let Some(bytes) = bytes else { return 2 };
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        println!("{i}\t{hex}");
    }
    0
}
