#![forbid(unsafe_code)]

use loom_compiler::command::{HELP, USAGE};
use std::process::Command;

#[test]
fn help_matches_the_swift_command_line() {
    for name in ["help", "-h", "--help"] {
        for json in [false, true] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_loomc"));
            command.arg(name);
            if json {
                command.arg("--json");
            }
            let output = command.output().unwrap();
            let expected = if !cfg!(target_os = "macos") {
                USAGE.to_owned()
            } else if json {
                let quoted = loom_tools::docs::quote(HELP.strip_suffix('\n').unwrap());
                format!("{{\"ok\":true,\"usage\":{quoted}}}\n")
            } else {
                HELP.to_owned()
            };
            assert_eq!(output.status.code(), Some(0), "{name}, json={json}");
            assert!(output.stderr.is_empty());
            assert_eq!(output.stdout, expected.as_bytes(), "{name}, json={json}");
        }
    }
}
