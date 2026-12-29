#![forbid(unsafe_code)]

use loom_compiler::{
    Record, Value,
    screen_build::{Input, ScreenHeader, cache_inputs, digest},
};

#[test]
fn changed_and_missing_inputs_survive_compaction() {
    let a = Input::new("a", Some("a"));
    let b = Input::new("b", Some("é"));
    let absent = Input::new("a", None);
    assert_eq!(a.hash, "af63dc4c8601ec8c");
    assert_eq!(b.size, 2);
    assert_eq!(absent.hash, "");
    assert_eq!(absent.size, -1);
    assert_eq!(digest(""), "cbf29ce484222325");
    assert_eq!(cache_inputs(vec![a.clone(), a.clone()]), [a.clone(), a.clone()]);
    assert_eq!(
        cache_inputs(vec![a.clone(), b.clone(), a.clone(), absent.clone(), a.clone()]),
        [a.clone(), b, absent, a]
    );
}

#[test]
fn manifest_reads_compiled_metadata_and_retains_array_order() {
    let record = Record::from_pairs([
        ("requires".into(), Value::list(vec![Value::string("peer"), Value::Null, Value::string("account")])),
        ("libraries".into(), Value::list(vec![Value::string("a/b")])),
    ]);
    let z = ScreenHeader::from_meta("z", &record);
    let a = ScreenHeader::from_meta("a", &Record::empty());
    assert_eq!(
        ScreenHeader::manifest(&[z, a]),
        br#"[{"id":"a"},{"id":"z","libraries":["a\/b"],"requires":["peer","account"]}]"#
    );
}

#[test]
fn plugin_collects_exact_inputs_and_validates_each_emitted_page() {
    use loom_compiler::command::driver::Profile;
    use std::{cell::Cell, fs};
    let dir = std::env::temp_dir().join(format!("loom-screen-build-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let module = dir.join("local.loom");
    let page = dir.join("home.loom");
    let text = "export func greeting() = \"home\"\n";
    fs::write(&module, text).unwrap();
    fs::write(&page, "import \"./local.loom\"\nText(greeting())\n").unwrap();
    let profile = Profile::load(None, None, None, &[]).unwrap();
    let called = Cell::new(false);
    let output = profile
        .compile_screen(&page, |bytes| {
            called.set(true);
            assert!(!bytes.is_empty());
            Ok(())
        })
        .unwrap();
    assert!(called.get());
    assert_eq!(output.inputs.len(), 2);
    assert_eq!(output.inputs[1].hash, digest(text));
    assert_eq!(output.header.unwrap().id, "home");
    assert!(
        profile
            .compile_screen(&page, |_| Err("document refused".into()))
            .unwrap_err()
            .ends_with(": error: document refused")
    );
    let module = profile.compile_screen(&module, |_| panic!("a module has no binary")).unwrap();
    assert!(module.header.is_none() && module.binary.is_none());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cached_folders_compile_changed_families_and_keep_viewless_modules() {
    use loom_compiler::command::driver::Profile;
    use std::fs;
    let dir = std::env::temp_dir().join(format!("loom-folder-cache-{}", std::process::id()));
    let source = dir.join("Loom");
    let output = dir.join("out");
    let cache = dir.join("cache");
    let prelude = dir.join("prelude.loom");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("plain.loom"), "Text(\"plain\")").unwrap();
    fs::write(source.join("rows.loom"), "component Row() { Badge() }").unwrap();
    fs::write(source.join("page.loom"), "import row from \"./rows.loom\"\nrow.Row()").unwrap();
    fs::write(source.join("page.mock.loom"), "invalid").unwrap();
    let build = |label| {
        fs::write(&prelude, format!("//@family badge\ncomponent Badge() {{ Text(\"{label}\") }}")).unwrap();
        let profile = Profile::load(None, None, Some(&prelude), &[]).unwrap();
        let result = profile.build_folder(&source, &output, &cache, "test", |_| Ok(()));
        assert_eq!(result.errors, Vec::<String>::new());
        assert_eq!(result.sources, 3);
        result
    };
    assert_eq!(build("first").compiled, ["page.loom", "plain.loom", "rows.loom"]);
    assert!(build("first").compiled.is_empty());
    assert_eq!(build("second").compiled, ["page.loom", "rows.loom"]);
    fs::remove_file(cache.join("plain.loomb")).unwrap();
    assert_eq!(build("second").compiled, ["plain.loom"]);
    let manifest = fs::read(output.join("screens.json")).unwrap();
    assert_eq!(manifest, br#"[{"id":"page"},{"id":"plain"}]"#);
    assert!(output.join("page.mock.loom").is_file());
    assert!(!output.join("rows.loomb").exists());
    fs::write(source.join("page.loom"), "Text(").unwrap();
    let profile = Profile::load(None, None, Some(&prelude), &[]).unwrap();
    let result = profile.build_folder(&source, &output, &cache, "test", |_| Ok(()));
    assert_eq!(result.errors.len(), 1);
    assert!(!output.join("page.loomb").exists());
    assert!(!cache.join("page.inputs").exists());
    for overlap in [&source, &dir, &source.join("new/products")] {
        let result = profile.build_folder(&source, overlap, &cache, "test", |_| Ok(()));
        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].ends_with("must not overlap the source folder"));
        assert_eq!(fs::read(source.join("plain.loom")).unwrap(), b"Text(\"plain\")");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn linked_sources_survive_cache_and_output_aliases() {
    use loom_compiler::command::driver::Profile;
    use std::{fs, os::unix::fs::symlink};
    let dir = std::env::temp_dir().join(format!("loom-folder-links-{}", std::process::id()));
    let project = dir.join("project");
    let source = project.join("screens");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("only.loom"), "Text(\"keep\")").unwrap();
    let alias = dir.join("alias");
    symlink(&project, &alias).unwrap();
    let profile = Profile::load(None, None, None, &[]).unwrap();
    for (src, out, cache) in [
        (alias.join("screens"), project.clone(), dir.join("cache")),
        (source.clone(), dir.join("out"), alias.join("screens/build/cache")),
    ] {
        let result = profile.build_folder(&src, &out, &cache, "test", |_| Ok(()));
        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].ends_with("must not overlap the source folder"));
    }
    assert_eq!(fs::read(source.join("only.loom")).unwrap(), b"Text(\"keep\")");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn build_inputs_hash_decoded_text_and_report_file_failures() {
    use loom_compiler::command::driver::Profile;
    use std::fs;
    let dir = std::env::temp_dir().join(format!("loom-folder-encoding-{}", std::process::id()));
    let source = dir.join("Loom");
    fs::create_dir_all(&source).unwrap();
    let page = source.join("page.loom");
    let module = source.join("module.loom");
    let text = "import \"./module.loom\"\nText(greeting())";
    let imported = "export func greeting() = \"hello\"";
    fs::write(&page, format!("\u{feff}{text}")).unwrap();
    fs::write(&module, format!("\u{feff}{imported}")).unwrap();
    let profile = Profile::load(None, None, None, &[]).unwrap();
    let compiled = profile.compile_screen(&page, |_| Ok(())).unwrap();
    assert_eq!(compiled.inputs[0].hash, digest(text));
    assert_eq!(compiled.inputs[1].hash, digest(imported));
    for compiled in [2, 0] {
        let result = profile.build_folder(&source, &dir.join("out"), &dir.join("cache"), "version", |_| Ok(()));
        assert!(result.errors.is_empty());
        assert_eq!(result.compiled.len(), compiled);
    }
    let missing = profile.compile_screen(&source.join("missing.loom"), |_| Ok(())).unwrap_err();
    assert!(missing.contains(if cfg!(target_os = "macos") { "there is no such file" } else { "file doesn’t exist" }));
    fs::write(&page, [255, 254, 250]).unwrap();
    assert!(profile.compile_screen(&page, |_| Ok(())).unwrap_err().contains("the correct format"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn folders_build_pages_with_aseprite_sheets_and_follow_their_changes() {
    use loom_compiler::command::driver::Profile;
    use std::fs;
    let dir = std::env::temp_dir().join(format!("loom-folder-sheet-{}", std::process::id()));
    let source = dir.join("Loom");
    fs::create_dir_all(&source).unwrap();
    let page = source.join("page.loom");
    let sheet = source.join("hero.aseprite");
    fs::write(&page, "spritesheet hero(aseprite: \"hero.aseprite\")\nSprite(\"hero\")").unwrap();
    fs::write(source.join("plain.loom"), "Text(\"plain\")").unwrap();
    fs::write(&sheet, include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite")).unwrap();
    let profile = Profile::load(None, None, None, &[]).unwrap();
    let build = || {
        let result = profile.build_folder(&source, &dir.join("out"), &dir.join("cache"), "test", |_| Ok(()));
        assert_eq!(result.errors, Vec::<String>::new());
        result.compiled
    };
    assert_eq!(build(), ["page.loom", "plain.loom"]);
    assert!(build().is_empty());
    let first = fs::read(dir.join("out/page.loomb")).unwrap();
    fs::write(&sheet, include_bytes!("../../../Tests/Fixtures/aseprite/abcd.aseprite")).unwrap();
    assert_eq!(build(), ["page.loom"]);
    assert_ne!(fs::read(dir.join("out/page.loomb")).unwrap(), first);
    assert!(build().is_empty());
    let compiled = profile.compile_screen(&page, |_| Ok(())).unwrap();
    assert_eq!(compiled.inputs.len(), 2);
    assert_eq!(compiled.inputs[1].size, fs::metadata(&sheet).unwrap().len() as i64);
    let bytes = fs::read(&sheet).unwrap();
    fs::write(&sheet, [b"\xef\xbb\xbf".as_slice(), &bytes].concat()).unwrap();
    let invalid = profile.build_folder(&source, &dir.join("out"), &dir.join("cache"), "test", |_| Ok(()));
    assert_eq!(invalid.errors.len(), 1);
    assert!(invalid.errors[0].contains("spritesheet aseprite"));
    assert!(!dir.join("out/page.loomb").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn folder_profile_combines_host_modules_and_registry_libraries() {
    use loom_compiler::command::driver::Profile;
    use std::fs;
    let dir = std::env::temp_dir().join(format!("loom-folder-profile-{}", std::process::id()));
    let modules = dir.join("modules");
    fs::create_dir_all(&modules).unwrap();
    fs::write(modules.join("labels.loom"), "func title() = \"Title\"").unwrap();
    let catalog = br#"[
        {"name":"texts","scope":"registry","functions":[{"name":"label","parameters":["text"]}]},
        {"name":"hidden","scope":"host","functions":[{"name":"label","parameters":["text"]}]}
    ]"#;
    let profile = Profile::for_folder("component Card(value) { Text(value) }", catalog, &modules).unwrap();
    let file = dir.join("screen.loom");
    fs::write(&file, "import texts\nimport labels from \"telegram:labels\"\nCard(value: texts.label(labels.title()))")
        .unwrap();
    assert!(profile.compile_screen(&file, |_| Ok(())).unwrap().binary.is_some());
    fs::write(&file, "import hidden\nText(hidden.label(\"x\"))").unwrap();
    assert!(profile.compile_screen(&file, |_| Ok(())).is_err());
    fs::remove_dir_all(dir).unwrap();
}
