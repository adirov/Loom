#![forbid(unsafe_code)]

use std::{
    env, fs,
    process::{self, Command},
};

#[test]
fn check_finds_a_telegram_screen_from_a_nested_directory() {
    let root = env::temp_dir().join(format!("loom-cli-check-{}", process::id()));
    let pages = root.join("packages/Chat/Sources/Chat/Loom");
    let cwd = root.join("packages/Loom");
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(&pages).unwrap();
    fs::create_dir_all(&cwd).unwrap();
    fs::write(cwd.join("Package.swift"), "").unwrap();
    fs::write(pages.join("chat.list.loom"), r#"Text("Chat")"#).unwrap();
    fs::write(
        root.join("profile.json"),
        r#"{"name":"Telegram","libraries":[]}"#,
    )
    .unwrap();

    let check = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_loomc"))
            .current_dir(&cwd)
            .args(["check", "chat.list", "--json"])
            .args(args)
            .output()
            .unwrap()
    };
    let found = check(&["--profile", "../.."]);
    assert!(found.status.success(), "{found:?}");
    let explicit = check(&["--profile", "../..", "--repo", "../.."]);
    assert_eq!(found.stdout, explicit.stdout);
    let other = check(&["--profile", "../..", "--repo", "."]);
    assert!(!other.status.success());
    assert!(!check(&[]).status.success());
    fs::remove_dir_all(root).unwrap();
}
