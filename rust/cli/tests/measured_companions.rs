#![forbid(unsafe_code)]

use std::{
    env, fs,
    path::PathBuf,
    process::{self, Command},
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "loom-cli-measured-{}-{}-{}",
            NEXT.fetch_add(1, Ordering::Relaxed),
            process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_loomc"), path.join(format!("loomc{}", env::consts::EXE_SUFFIX))).unwrap();
        fs::write(path.join("page.loom"), "Text(\"Long output\").frame(width: 50)").unwrap();
        Self(path)
    }

    fn companion(&self) -> PathBuf {
        self.0.join(format!("loomc-runtime{}", env::consts::EXE_SUFFIX))
    }

    fn run(&self, command: &str) -> std::process::Output {
        Command::new(self.0.join(format!("loomc{}", env::consts::EXE_SUFFIX)))
            .arg(command)
            .arg(self.0.join("page.loom"))
            .arg("--json")
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn tree_and_validate_preserve_installed_native_measurement_commands() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let companion = fixture.companion();
    fs::write(&companion, "#!/bin/sh\nprintf '%s\\n' \"$@\"\nexit 37\n").unwrap();
    fs::set_permissions(companion, fs::Permissions::from_mode(0o700)).unwrap();
    for command in ["tree", "validate"] {
        let output = fixture.run(command);
        assert_eq!(output.status.code(), Some(37), "{command}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{command}\n{}\n--json\n", fixture.0.join("page.loom").display())
        );
    }
}

#[test]
fn tree_and_validate_do_not_hide_broken_installed_companions() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.companion()).unwrap();
    for command in ["tree", "validate"] {
        let output = fixture.run(command);
        assert_eq!(output.status.code(), Some(1), "{command}: {output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("loomc-runtime: "), "{output:?}");
    }
}

#[test]
fn measured_command_names_keep_file_drive_precedence() {
    let fixture = Fixture::new();
    let executable = fixture.0.join(format!("loomc{}", env::consts::EXE_SUFFIX));
    for name in ["profile", "tree", "validate"] {
        fs::write(fixture.0.join(name), "Text(\"Page\")").unwrap();
        let output = Command::new(&executable)
            .current_dir(&fixture.0)
            .args([name, "--drive"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("loomc-runtime: "), "{output:?}");
    }
}
