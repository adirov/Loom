#![forbid(unsafe_code)]
use loom_tools::{json, protocol::Fields, runner::drive::survey};
use std::fs;

#[test]
fn survey_selects_documents_and_restores_hidden_controls() {
    let root = std::env::temp_dir().join(format!("loom-survey-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("walk.loom"),
        r#"
state show = true
VStack {
    Button("Change") { show = false }.id("change")
    if show { Button("First") { emit("first") }.id("first") }
    else { Button("Second") { emit("second") }.id("second") }
}
"#,
    )
    .unwrap();
    fs::write(root.join("simple.loom"), r#"Text("Title")"#).unwrap();
    fs::write(root.join("walk.test.loom"), "").unwrap();
    fs::write(root.join("simple.mock.loom"), "").unwrap();
    let run = |words: &[&str]| {
        let mut args = vec![
            root.to_str().unwrap().to_owned(),
            "--json".into(),
            "--cases".into(),
            "default,long,loading".into(),
            "--duration".into(),
            "100".into(),
        ];
        args.extend(words.iter().map(|s| s.to_string()));
        survey(&args)
    };
    let result = run(&["--all"]).unwrap();
    let summary = json::parse(result.lines().last().unwrap()).unwrap();
    for (key, n) in [
        ("screens", 2),
        ("cases", 6),
        ("actions", 3),
        ("findings", 4),
        ("unavailable", 2),
    ] {
        assert_eq!(summary.field(key).as_double(), Some(n as f64), "{result}")
    }
    let contrasts = result.matches("contrast 4.13 below 4.5").count();
    assert_eq!(contrasts, 4, "{result}");
    assert!(!result.contains("refused") && !result.contains("LoomDesktop"));
    let selected = run(&["--list", "walk.loom"]).unwrap();
    assert!(!selected.contains("simple.loom"));
    assert!(selected.contains(r#""screens": 1"#));
    assert!(run(&["--list", "../outside.loom"]).is_err());
    assert!(run(&["--all", "--jobs", "13"]).is_err());
    fs::remove_dir_all(root).unwrap()
}

#[test]
fn changed_survey_keeps_tracked_paths_relative_to_the_selected_project() {
    use std::{
        path::PathBuf,
        process::{self, Command},
        time::{SystemTime, UNIX_EPOCH},
    };
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = Fixture(std::env::temp_dir().join(format!(
        "loom-survey-git-{}-{}",
        process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    let project = root.0.join("apps/star");
    fs::create_dir_all(&project).unwrap();
    let tracked = project.join("welcome.loom");
    let new = project.join("new.loom");
    let outside = root.0.join("outside.loom");
    let page = include_str!("../../../Devkit/desktop/demo/welcome.loom");
    fs::write(&tracked, page).unwrap();
    fs::write(project.join("other.loom"), "Text(\"Other\")").unwrap();
    fs::write(&outside, "Text(\"Outside\")").unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&root.0)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    git(&["init", "-q"]);
    let commit = || {
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Local fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
        ]);
    };
    commit();
    let run = |folder: &std::path::Path, pick: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .arg("survey")
            .arg(folder)
            .args([pick, "--cases", "default", "--open-only", "--json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = std::str::from_utf8(&output.stdout).unwrap();
        json::parse(text.lines().last().unwrap()).unwrap()
    };
    let counts = |summary: loom_tools::Value| {
        (summary.integer("screens"), summary.integer("cases"))
    };
    let wanted = |n| (Some(n), Some(n));
    assert_eq!(counts(run(&project, "--all")), wanted(2));
    assert_eq!(counts(run(&project, "--changed")), wanted(0));
    fs::write(&outside, "Text(\"Outside edit\")").unwrap();
    assert_eq!(counts(run(&project, "--changed")), wanted(0));
    fs::write(&new, "Text(\"New\")").unwrap();
    assert_eq!(counts(run(&project, "--changed")), wanted(1));
    fs::write(&tracked, format!("{page}\n// tracked edit\n")).unwrap();
    assert_eq!(counts(run(&root.0, "--changed")), wanted(3));
    assert_eq!(counts(run(&project, "--changed")), wanted(2));
    fs::remove_file(new).unwrap();
    assert_eq!(counts(run(&project, "--changed")), wanted(1));
    git(&["add", "apps/star/welcome.loom"]);
    assert_eq!(counts(run(&project, "--changed")), wanted(1));

    let pages = project.join("Loom");
    fs::create_dir_all(pages.join("nested")).unwrap();
    fs::write(project.join("welcome.mock.json"), "{}").unwrap();
    fs::write(pages.join("old.loom"), r#"func message() = "Title""#).unwrap();
    fs::write(
        pages.join("nested/page.loom"),
        "import old from \"../old.loom\"\nText(old.message())",
    )
    .unwrap();
    commit();
    git(&["config", "--local", "diff.renames", "true"]);
    git(&[
        "mv",
        "apps/star/welcome.mock.json",
        "apps/star/other.mock.json",
    ]);
    assert_eq!(counts(run(&project, "--changed")), wanted(2));
    git(&[
        "mv",
        "apps/star/other.mock.json",
        "apps/star/welcome.mock.json",
    ]);
    git(&["mv", "apps/star/Loom/old.loom", "apps/star/Loom/new.loom"]);
    let summary = run(&project, "--changed");
    assert_eq!(summary.integer("findings"), Some(1));
    assert_eq!(counts(summary), wanted(2));
}

#[test]
fn changed_telegram_engine_pin_checks_all_host_screens() {
    use std::{
        path::PathBuf,
        process::{self, Command},
        time::{SystemTime, UNIX_EPOCH},
    };
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = Fixture(std::env::temp_dir().join(format!(
        "loom-survey-engine-pin-{}-{}",
        process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    for path in [
        "packages/First/Sources/First/Loom/first.loom",
        "packages/Second/Sources/Loom/second.loom",
        "packages/LoomExtra/README.md",
    ] {
        let file = root.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, r#"Text("Title")"#).unwrap();
    }
    for path in ["packages/Loom", "submodules/telegram-ios"] {
        fs::create_dir_all(root.0.join(path)).unwrap();
    }
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&root.0)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    let pin = |path: &str, digit: &str| {
        git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},{}", digit.repeat(40), path),
        ]);
    };
    let commit = || {
        git(&[
            "-c",
            "user.name=Local fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
        ]);
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    pin("packages/Loom", "1");
    pin("submodules/telegram-ios", "1");
    commit();
    let run = |host: bool, pick: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
        cmd.arg("survey");
        if host {
            cmd.arg("--repo");
        }
        let output = cmd
            .arg(&root.0)
            .args(pick)
            .args(["--cases", "default", "--open-only", "--json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = std::str::from_utf8(&output.stdout).unwrap();
        let summary = json::parse(text.lines().last().unwrap()).unwrap();
        (summary.integer("screens"), summary.integer("cases"))
    };
    let wanted = |n| (Some(n), Some(n));
    assert_eq!(run(true, &["--all"]), wanted(2));
    assert_eq!(run(true, &["--changed"]), wanted(0));
    pin("submodules/telegram-ios", "2");
    assert_eq!(run(true, &["--changed"]), wanted(0));
    fs::write(root.0.join("packages/LoomExtra/README.md"), "changed").unwrap();
    assert_eq!(run(true, &["--changed"]), wanted(0));
    pin("packages/Loom", "2");
    assert_eq!(run(true, &["--changed"]), wanted(2));
    assert_eq!(run(false, &["--changed"]), wanted(0));
    assert_eq!(run(true, &["--list", "second"]), wanted(1));
    commit();
    assert_eq!(run(true, &["--changed"]), wanted(0));
    assert_eq!(run(true, &["--changed", "HEAD~1"]), wanted(2));
    git(&["update-index", "--force-remove", "packages/Loom"]);
    fs::write(root.0.join("packages/Loom/README.md"), "initial").unwrap();
    git(&["add", "packages/Loom/README.md"]);
    commit();
    fs::write(root.0.join("packages/Loom/README.md"), "changed").unwrap();
    assert_eq!(run(true, &["--changed"]), wanted(0));
}
