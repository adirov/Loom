#![forbid(unsafe_code)]

use loom_compiler::command::USAGE;
use std::{
    env, fs,
    process::{self, Command},
};

#[test]
fn export_profile_matches_the_swift_command_line() {
    let root = env::temp_dir().join(format!("loom-cli-export-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("profile.json"),
        r#"{"name":"Shop","libraries":[]}"#,
    )
    .unwrap();
    let prelude = "component Badge() { Text(\"Café\") }\n";
    fs::write(root.join("badge.loom"), prelude).unwrap();
    for name in ["store", "offers"] {
        fs::write(
            root.join(format!("{name}.json")),
            format!(r#"{{"name":"{name}","summary":"Sample","functions":[]}}"#),
        )
        .unwrap();
    }
    let run = |args: &[&str], code: i32, stdout: &str, stderr: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_loomc"))
            .current_dir(&root)
            .arg("export-profile")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?}");
        assert_eq!(output.stdout, stdout.as_bytes(), "{args:?}");
        assert_eq!(output.stderr, stderr.as_bytes(), "{args:?}");
    };
    for args in [
        &[][..],
        &["--json"],
        &["--drive"],
        &["--profile", ".", "out"],
        &["--host-prelude", "out"],
        &["-o", "out"],
    ] {
        run(args, 2, "", USAGE);
    }
    run(
        &["out", "--prelude", "missing.loom", "--json"],
        1,
        "",
        "missing.loom: cannot read the prelude\n",
    );
    let out = root.join("out");
    assert!(!out.exists());
    run(
        &[
            "out",
            "--profile",
            ".",
            "--profile",
            "missing",
            "--prelude",
            "badge.loom",
            "--prelude",
            "missing.loom",
            "--library",
            "store.json",
            "--library",
            "offers.json",
            "--host-prelude",
            "--repo",
            ".",
            "--json",
        ],
        0,
        "out: Shop profile\n",
        "",
    );
    assert_eq!(
        fs::read(out.join("prelude.loom")).unwrap(),
        prelude.as_bytes()
    );
    assert_eq!(
        fs::read(out.join("profile.json")).unwrap(),
        br#"{
  "libraries" : [
    "libraries\/offers.json",
    "libraries\/store.json"
  ],
  "name" : "Shop",
  "prelude" : "prelude.loom"
}"#,
    );
    fs::remove_dir_all(root).unwrap();
}
