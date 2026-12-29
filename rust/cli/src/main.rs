#![forbid(unsafe_code)]

use std::{
    env, io,
    process::{self, Command, ExitCode},
};

fn uses_runtime(args: &[String]) -> bool {
    loom_tools::driver::drives_file(args)
        || matches!(
            args.first().map(String::as_str),
            Some(
                "drive"
                    | "shot"
                    | "previews"
                    | "run"
                    | "query"
                    | "profile"
                    | "tree"
                    | "validate"
                    | "budget"
                    | "bench"
            )
        )
}

fn tools(args: &[String]) -> ExitCode {
    loom_tools::driver::with_deep_stack(|| loom_tools::run(args))
}

fn runtime(args: &[String]) -> io::Result<ExitCode> {
    let companion =
        env::current_exe()?.with_file_name(format!("loomc-runtime{}", env::consts::EXE_SUFFIX));
    if matches!(
        args.first().map(String::as_str),
        Some("budget" | "run" | "profile" | "tree" | "validate")
    )
        && !loom_tools::driver::drives_file(args)
        && companion
            .symlink_metadata()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    {
        return Ok(tools(args));
    }
    let status = Command::new(companion).args(args).status()?;
    process::exit(status.code().unwrap_or(1))
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("help" | "--help" | "-h")) {
        use loom_compiler::command::{HELP, USAGE};
        use loom_tools::{Value, protocol};

        if !cfg!(target_os = "macos") {
            print!("{USAGE}");
        } else if args.iter().any(|arg| arg == "--json") {
            let usage = Value::string(HELP.trim_end_matches('\n'));
            let result = protocol::object([("ok", Value::Bool(true)), ("usage", usage)]);
            println!("{}", protocol::encode(&result));
        } else {
            print!("{HELP}");
        }
        ExitCode::SUCCESS
    } else if args == ["tool"] {
        loom_compiler::command::run(Vec::new())
    } else if loom_tools::fuzz::handles(&args) {
        loom_tools::fuzz::run(&args)
    } else if uses_runtime(&args) {
        runtime(&args).unwrap_or_else(|error| {
            eprintln!("loomc-runtime: {error}");
            ExitCode::FAILURE
        })
    } else if loom_tools::handles(&args) {
        tools(&args)
    } else {
        loom_compiler::command::run_checked(args, loom_tools::driver::validate_bundled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_and_runtime_commands() {
        for command in [
            "drive", "bench", "shot", "previews", "run", "profile", "tree", "validate",
        ] {
            assert!(uses_runtime(&[command.into()]));
        }
        assert!(!uses_runtime(&["survey".into()]));
        assert!(uses_runtime(&["page.loom".into(), "--drive".into()]));
        assert!(!uses_runtime(&["export-profile".into(), "--drive".into()]));
        let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
        for ported in [
            "fuzz",
            "fuzz --targets json",
            "fuzz --targets vm,regex,date --seed 7",
            "fuzz --targets modelPayload,gltf",
            "fuzz --targets nope",
            "fuzz-run nope 7 0 10",
            "fuzz-run json 7 0 10",
            "fuzz-run gltf 7 0 10",
            "fuzz-run modelPayload 7 0 10",
            "fuzz-run zstandard 7 0 10",
        ] {
            let args = words(ported);
            assert!(loom_tools::fuzz::handles(&args), "{ported}");
            assert!(!uses_runtime(&args), "{ported}");
        }
        for command in [
            "check",
            "fmt",
            "docs",
            "graph",
            "lsp",
            "ast",
            "find",
            "export-profile",
            "survey",
            "record",
            "task",
            "test",
        ] {
            let args = [command.into()];
            assert!(!uses_runtime(&args));
            assert!(loom_tools::handles(&args));
        }
        for command in ["profile", "tree", "validate"] {
            let args = [command.into()];
            assert!(loom_tools::handles(&args));
        }
        for command in ["input.loom", "--help", "-h"] {
            let args = [command.into()];
            assert!(!uses_runtime(&args));
            assert!(!loom_tools::handles(&args));
        }
    }
}
