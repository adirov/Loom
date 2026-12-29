#![forbid(unsafe_code)]

use std::{fs, process::Command};

#[test]
fn swift_compile_transcript_and_overwrite_guard() {
    let folder = std::env::temp_dir().join(format!("loom-cli-test-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let input = folder.join("one.loom");
    let target = folder.join("one.loomb");
    let source = "state x = \"\"\nText(x).onTap { x = \"done\" }\n";
    fs::write(&input, source).unwrap();
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_loomc-source"));
        cmd.arg(&input);
        cmd
    };
    let result = command().args(["--dump", "-o"]).arg(&target).output().unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        format!(
            concat!(
                "title: \nstate[0] x = \n",
                r#"expr[0] deps=[0] [LoomCore.Instr.slot(0)]
expr[1] deps=[] [LoomCore.Instr.push(LoomCore.Value.string("done"))]
action[0] [LoomCore.ActionOp.set(slot: 0, expr: 1)]
node[0] text children=[] props=["text=expr(0)", "onTap=action(0)"]
{}: 1 nodes, 2 exprs, 1 actions, 50 bytes
"#
            ),
            input.display()
        )
    );
    assert_eq!(fs::read(&target).unwrap().len(), 50);
    let result = command().arg("-o").arg(&input).output().unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(result.stderr, b"the output path would overwrite the input source\n");
    assert_eq!(fs::read_to_string(&input).unwrap(), source);
    fs::write(&input, "component Name() { Text(\"A\") }").unwrap();
    let result = command().arg("--skip-modules").output().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, format!("{}: module\n", input.display()).as_bytes());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn output_cannot_replace_the_prelude_or_a_library() {
    let dir = std::env::temp_dir().join(format!("loom-cli-inputs-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("page.loom"), "Greeting()").unwrap();
    let inputs = [
        ("base.loom", r#"component Greeting() { Text("Hello") }"#),
        ("one.json", r#"{"name":"one","summary":"","functions":[]}"#),
        ("two.json", r#"{"name":"two","summary":"","functions":[]}"#),
    ];
    for (name, text) in inputs {
        fs::write(dir.join(name), text).unwrap();
    }
    let run = |output: &str| Command::new(env!("CARGO_BIN_EXE_loomc-source"))
        .current_dir(&dir)
        .args(["page.loom", "--prelude", "base.loom", "--library", "one.json", "--library", "two.json", "-o", output])
        .output()
        .unwrap();
    assert!(run("page.loomb").status.success());
    for (name, text) in inputs {
        let result = run(&format!("./{name}"));
        assert_eq!(result.status.code(), Some(2));
        assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), text);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn swift_module_root_and_bounded_file_errors() {
    let folder = std::env::temp_dir().join(format!("loom-module-test-{}", std::process::id()));
    let root = folder.join("Loom");
    let pages = root.join("Pages");
    fs::create_dir_all(&pages).unwrap();
    let input = pages.join("one.loom");
    let module = root.join("parts.loom");
    let run = |path: &str| {
        fs::write(&input, format!("import parts from \"{path}\"\nparts.Tile(text: \"Ready\")")).unwrap();
        Command::new(env!("CARGO_BIN_EXE_loomc-source"))
            .arg(&input)
            .arg("-o")
            .arg(folder.join("one.loomb"))
            .output()
            .unwrap()
    };
    let error = |path: &str, expected: &str| {
        let result = run(path);
        assert!(!result.status.success());
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(message.contains(expected), "{message}");
    };
    error("../../parts.loom", "module path leaves the source directory");
    error("../parts.loom", "module file not found or unreadable");
    fs::write(&module, [0xff]).unwrap();
    error("../parts.loom", "module must be UTF-8 and at most 1 MiB");
    fs::write(&module, vec![b' '; 1_048_577]).unwrap();
    error("../parts.loom", "module must be a regular file of at most 1 MiB");
    fs::write(&module, "component Tile(text) { Text(text) }").unwrap();
    let result = run("../parts.loom");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    fs::write(root.join("label.loom"), "component Label(text) { Text(text) }").unwrap();
    fs::write(&module, "import label from \"./label.loom\"\ncomponent Tile(text) { label.Label(text: text) }").unwrap();
    let result = run("../parts.loom");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn compile_reads_an_aseprite_sheet_beside_the_page() {
    let folder = std::env::temp_dir().join(format!("loom-sheet-test-{}", std::process::id()));
    let pages = folder.join("Loom/Pages");
    fs::create_dir_all(&pages).unwrap();
    let sheet = include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite");
    let input = pages.join("one.loom");
    let output = folder.join("one.loomb");
    let run = |path: &str| {
        fs::write(&input, format!("spritesheet hero(aseprite: \"{path}\")\nSprite(\"hero\")")).unwrap();
        Command::new(env!("CARGO_BIN_EXE_loomc-source")).arg(&input).arg("-o").arg(&output).output().unwrap()
    };
    let error = |path: &str, expected: &str| {
        let result = run(path);
        assert!(!result.status.success());
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(message.contains(&format!("spritesheet aseprite: {expected}")), "{message}");
    };
    error("hero.aseprite", "module file not found or unreadable");
    for file in [folder.join("hero.aseprite"), folder.join("Loom/hero.aseprite"), pages.join("hero.aseprite")] {
        fs::write(file, sheet).unwrap();
    }
    error("../../hero.aseprite", "module path leaves the source directory");
    for path in ["hero.aseprite", "./hero.aseprite", "../hero.aseprite"] {
        let result = run(path);
        assert!(result.status.success(), "{path}: {}", String::from_utf8_lossy(&result.stderr));
        let document = fs::read(&output).unwrap();
        assert!(document.windows(8).any(|bytes| bytes == b"pingpong"), "{path}");
    }
    fs::write(pages.join("hero.aseprite"), vec![0; 1_048_577]).unwrap();
    error("hero.aseprite", "module must be a regular file of at most 1 MiB");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn compile_with_the_module_names_of_an_exported_profile() {
    let folder = std::env::temp_dir().join(format!("loom-profile-modules-{}", std::process::id()));
    let host = folder.join("host");
    fs::create_dir_all(host.join("modules")).unwrap();
    let manifest = host.join("profile.json");
    let module = host.join("modules/0.loom");
    let run = || Command::new(env!("CARGO_BIN_EXE_loomc-source"))
        .current_dir(&folder)
        .args(["page.loom", "--profile", "host", "-o", "page.loomb"])
        .output()
        .unwrap();
    fs::write(folder.join("page.loom"), "import parts from \"telegram:parts\"\nparts.Tile()").unwrap();
    fs::write(&manifest, r#"{"name":"App","libraries":[],"modules":{"telegram:parts":"modules/0.loom"}}"#).unwrap();
    fs::write(&module, "component Tile() { Text(\"Call\") }").unwrap();
    let result = run();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(folder.join("page.loomb").metadata().unwrap().len() > 0);
    fs::write(&module, vec![b' '; (1 << 20) + 1]).unwrap();
    assert!(!run().status.success());
    fs::write(&manifest, r#"{"name":"App","libraries":[],"modules":{"telegram:parts":"../page.loom"}}"#).unwrap();
    assert!(String::from_utf8_lossy(&run().stderr).contains("outside the profile"));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cli_profiles_and_read_write_failures() {
    let folder = std::env::temp_dir().join(format!("loom-profile-test-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_loomc-source")).args(args).current_dir(&folder).output().unwrap()
    };
    let error = |args: &[&str], code: i32, message: &str| {
        let result = run(args);
        assert_eq!(result.status.code(), Some(code));
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr, message.as_bytes());
    };
    error(&["missing.loom"], 1, "missing.loom: cannot read the source\n");
    fs::create_dir(folder.join("host")).unwrap();
    let input = folder.join("input.loom");
    let source = "Text(\"Hi\")";
    fs::write(&input, source).unwrap();
    error(&["input.loom", "-o", "host"], 1, "host: cannot write the output\n");
    #[cfg(unix)]
    {
        fs::hard_link(&input, folder.join("alias")).unwrap();
        error(&["input.loom", "-o", "alias"], 2, "the output path would overwrite the input source\n");
    }
    assert_eq!(fs::read_to_string(&input).unwrap(), source);
    let profile = folder.join("host/profile.json");
    fs::write(&profile, r#"{"name":"host","libraries":[],"prelude":"../input.loom"}"#).unwrap();
    error(&["input.loom", "--profile", "host"], 1, "host: ../input.loom is outside the profile\n");
    fs::write(&profile, r#"{"name":"host","libraries":["library.json"],"prelude":"base.loom"}"#).unwrap();
    fs::write(folder.join("host/base.loom"), "component Greeting() { Text(\"Hi\") }").unwrap();
    fs::write(&input, "Greeting()").unwrap();
    let lib = folder.join("host/library.json");
    fs::write(&lib, r#"{"name":"demo","name":"demo","summary":"","functions":[]}"#).unwrap();
    error(&["input.loom", "--profile", "host"], 1, "host: Invalid JSON\n");
    fs::write(&lib, r#"{"name":"demo","summary":"","functions":[]}"#).unwrap();
    let result = run(&["input.loom", "--profile", "host", "--dump"]);
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(String::from_utf8(result.stdout).unwrap().contains("node[0] text"));
    fs::remove_dir_all(folder).unwrap();
}
