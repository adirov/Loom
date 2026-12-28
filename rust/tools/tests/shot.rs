#![forbid(unsafe_code)]
use loom_tools::{
    check::Environment, json, protocol::Fields, runner::shot::capture, scenario::Scenario,
};
use std::{fs, process::Command};

#[test]
fn captures_a_page_to_png_at_two_times_backing() {
    let file = std::env::temp_dir().join(format!("loom-shot-{}.loom", std::process::id()));
    fs::write(&file, "Rect().fill(\"#dc4242\").fillWidth().fillHeight()").unwrap();
    let scenario = Scenario {
        width: Some(120.),
        height: Some(90.),
        ..Default::default()
    };
    let result = capture(&file, &Environment::default(), &scenario);
    fs::remove_file(file).unwrap();
    let shot = result.unwrap();
    assert_eq!((shot.width, shot.height), (240, 180));
    assert!(shot.layers > 0);
    assert_eq!(&shot.png[..8], b"\x89PNG\r\n\x1a\n");
    let chunk_size = u32::from_be_bytes(shot.png[33..37].try_into().unwrap()) as usize;
    assert_eq!(&shot.png[37..41], b"IDAT");
    let row_size = 1 + 4 * shot.width as usize;
    let rgba = loom_wire_bytes::inflate_zlib(
        &shot.png[41..41 + chunk_size],
        row_size * shot.height as usize,
    )
    .unwrap();
    assert!(rgba.chunks_exact(row_size).all(|row| {
        row[0] == 0
            && row[1..]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [220, 66, 66, 255])
    }));
}

#[test]
fn captures_the_state_after_the_scenario_actions() {
    let file = std::env::temp_dir().join(format!("loom-shot-tap-{}.loom", std::process::id()));
    fs::write(
        &file,
        r##"
state picked = false
Rect().fill(picked ? "#266ac4" : "#dc4242").fillWidth().fillHeight().id("tile").onTap { picked = true }
"##,
    )
    .unwrap();
    let scenario = Scenario {
        width: Some(12.),
        height: Some(8.),
        actions: vec![json::parse(r#"{"tap":"tile"}"#).unwrap()],
        ..Default::default()
    };
    let result = capture(&file, &Environment::default(), &scenario);
    fs::remove_file(file).unwrap();
    let shot = result.unwrap();
    assert!(shot.layers > 0);
    let size = u32::from_be_bytes(shot.png[33..37].try_into().unwrap()) as usize;
    let row_size = 1 + 4 * shot.width as usize;
    let rgba =
        loom_wire_bytes::inflate_zlib(&shot.png[41..41 + size], row_size * shot.height as usize)
            .unwrap();
    assert_eq!(&rgba[1..5], &[38, 106, 196, 255]);
}

#[test]
fn the_waves_behind_a_call_are_the_same_in_every_screenshot() {
    let file = std::env::temp_dir().join(format!("loom-shot-waves-{}.loom", std::process::id()));
    let scenario = Scenario {
        width: Some(80.),
        height: Some(60.),
        ..Default::default()
    };
    let mut shot = |seed: &str| {
        let source = format!(
            r##"GlassWave(level: 0.4, {seed}rest: 18, colors: ["#ff0000", "#0000ff"]).frame(width: 80, height: 60)"##
        );
        fs::write(&file, source).unwrap();
        capture(&file, &Environment::default(), &scenario).map(|shot| shot.png)
    };
    let shots = ["", "", "seed: 1, ", "seed: 2, "].map(&mut shot);
    fs::remove_file(&file).unwrap();
    let [first, second, one, two] = shots.map(Result::unwrap);
    assert!(first == second);
    assert!(first == one);
    assert!(first != two);
}

#[test]
fn unsupported_text_is_not_a_blank_screenshot() {
    let file = std::env::temp_dir().join(format!("loom-shot-text-{}.loom", std::process::id()));
    fs::write(&file, r#"Text("hello")"#).unwrap();
    let result = capture(&file, &Environment::default(), &Scenario::default());
    fs::remove_file(file).unwrap();
    let Err(error) = result else {
        panic!("text was accepted by the box painter")
    };
    assert_eq!(error, "screenshot cannot draw text");
}

#[test]
fn cli_shot_all_uses_each_scenarios_theme_and_direction_suffix() {
    let folder = std::env::temp_dir().join(format!("loom-shot-all-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("page.loom"),
        r##"Rect().fill("#dc4242").fillWidth().fillHeight()"##,
    )
    .unwrap();
    fs::write(
        folder.join("page.mock.json"),
        r#"{"width": 24, "height": 20, "scenarios": {"night": {"theme": "dark"}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .current_dir(&folder)
        .args(["shot", "page.loom", "--all", "out", "--rtl"])
        .output()
        .unwrap();
    let mut names: Vec<_> = fs::read_dir(folder.join("out"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    fs::remove_dir_all(folder).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        names,
        [
            "page-default-dark-rtl.png",
            "page-default-rtl.png",
            "page-night-rtl.png"
        ],
    );
}

#[test]
fn cli_rejects_colliding_shot_names_before_publishing() {
    let folder = std::env::temp_dir().join(format!("loom-shot-collision-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let source = r##"Rect().fill("#dc4242").fillWidth().fillHeight()"##;
    fs::write(folder.join("page.loom"), source).unwrap();
    fs::write(
        folder.join("page.mock.json"),
        r#"{"width": 24, "height": 20, "scenarios": {"default-dark": {"theme": "dark"}}}"#,
    )
    .unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .current_dir(&folder)
            .args(args)
            .output()
            .unwrap()
    };
    let collision = cli(&["shot", "page.loom", "--all", "out"]);
    assert!(!collision.status.success());
    assert_eq!(
        String::from_utf8_lossy(&collision.stderr),
        "shot --all would write page-default-dark.png for both scenario \"default\" (dark) and scenario \"default-dark\" (dark). Rename one of the scenarios.\n",
    );
    assert_eq!(fs::read_dir(folder.join("out")).unwrap().count(), 0);
    let overwrite = cli(&["shot", "page.loom", "page.loom"]);
    assert!(!overwrite.status.success());
    assert_eq!(
        fs::read_to_string(folder.join("page.loom")).unwrap(),
        source
    );
    fs::remove_file(folder.join("page.mock.json")).unwrap();
    fs::write(folder.join("out/page-default.png"), b"previous").unwrap();
    fs::create_dir(folder.join("out/page-default-dark.png")).unwrap();
    let blocked = cli(&["shot", "page.loom", "--all", "out"]);
    assert!(!blocked.status.success());
    assert_eq!(
        fs::read(folder.join("out/page-default.png")).unwrap(),
        b"previous"
    );
    fs::remove_dir_all(folder).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn cli_writes_a_png_with_a_full_length_filename() {
    let folder = std::env::temp_dir().join(format!("loom-shot-long-name-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("page.loom"),
        r##"Rect().fill("#dc4242").frame(width: 8, height: 6)"##,
    )
    .unwrap();
    let name = "a".repeat(251) + ".png";
    let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
        .current_dir(&folder)
        .args(["shot", "page.loom", &name])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(fs::read(folder.join(name)).unwrap().starts_with(b"\x89PNG"));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cli_normalizes_output_paths_before_writing() {
    let folder = std::env::temp_dir().join(format!("loom-shot-path-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    fs::write(
        folder.join("page.loom"),
        r##"Rect().fill("#dc4242").frame(width: 8, height: 6)"##,
    )
    .unwrap();

    let run = |destination: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .current_dir(&folder)
            .args(["shot", "page.loom", "--json"])
            .args(destination)
            .output()
            .unwrap()
    };
    let single = run(&["unused/../one.png"]);
    let batch = run(&["--all", "unused/../batch"]);
    let existing = folder.join("keep.png");
    fs::write(&existing, b"keep this file").unwrap();
    let rejected = ["keep.png/", "keep.png/."].map(|destination| run(&[destination]));
    let contents = fs::read(existing).unwrap();
    let paths = [
        folder.join("one.png"),
        folder.join("batch/page-default.png"),
        folder.join("batch/page-default-dark.png"),
    ];
    let wrote_pngs = paths.iter().all(|path| path.is_file());
    let created_unused = folder.join("unused").exists();
    fs::remove_dir_all(&folder).unwrap();

    assert!(single.status.success(), "{:?}", single);
    assert!(batch.status.success(), "{:?}", batch);
    assert!(wrote_pngs);
    assert!(!created_unused);
    assert!(rejected.iter().all(|result| !result.status.success()));
    assert_eq!(contents, b"keep this file");
    let single = json::parse(std::str::from_utf8(&single.stdout).unwrap()).unwrap();
    let batch = json::parse(std::str::from_utf8(&batch.stdout).unwrap()).unwrap();
    assert_eq!(batch.field("png").as_list().unwrap().len(), 2);
    let captured =
        std::iter::once(single.field("png")).chain(batch.field("png").as_list().unwrap());
    for (reported, actual) in captured.zip(paths) {
        let reported = std::path::Path::new(reported.as_str().unwrap());
        assert!(
            !reported
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        );
        assert!(reported.ends_with(actual.strip_prefix(&folder).unwrap()));
    }
}

#[test]
fn cli_shot_reports_the_captured_scenario_for_each_png() {
    let folder = std::env::temp_dir().join(format!("loom-shot-reports-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("page.loom"),
        r##"
state picked = false
Rect().background(picked ? "#266ac4" : "#dc4242").frame(width: 12, height: 8)
    .id("tile").onTap { picked = true }
"##,
    )
    .unwrap();
    fs::write(
        folder.join("page.mock.json"),
        r#"{"width":12,"height":8,"scenarios":{"picked":{"theme":"dark","actions":[{"tap":"tile"}]}}}"#,
    )
    .unwrap();
    let cli = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .current_dir(&folder)
            .env("LOOM_SHOT_TREE", "1")
            .args(["shot", "page.loom", "--json"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap()
    };

    let single = cli(&["--scenario", "picked", "single.png"]);
    assert_eq!(single.string("scenario"), Some("picked"));
    assert_eq!(single.string("theme"), Some("dark"));
    assert_eq!(single.integer("width"), Some(24));
    assert_eq!(single.integer("height"), Some(16));
    assert!(single.integer("layers").is_some_and(|layers| layers > 0));
    let single_png = std::path::Path::new(single.string("png").unwrap());
    assert!(single_png.ends_with("single.png"));

    let batch = cli(&["--all", "batch"]);
    let batch_pngs = batch.field("png").as_list().unwrap();
    let batch_path = |name| folder.join("batch").join(name);
    assert_eq!(batch_pngs.len(), 3);
    for (png, name) in batch_pngs.iter().zip([
        "page-default.png",
        "page-default-dark.png",
        "page-picked.png",
    ]) {
        let path = std::path::Path::new(png.as_str().unwrap());
        assert!(path.ends_with(std::path::Path::new("batch").join(name)));
    }

    for (png, color) in [
        (single_png.to_path_buf(), "#266AC4FF"),
        (batch_path("page-default.png"), "#DC4242FF"),
        (batch_path("page-default-dark.png"), "#DC4242FF"),
        (batch_path("page-picked.png"), "#266AC4FF"),
    ] {
        assert!(fs::read(&png).unwrap().starts_with(b"\x89PNG"));
        let tree =
            json::parse(&fs::read_to_string(png.with_added_extension("json")).unwrap()).unwrap();
        let tile = tree
            .as_list()
            .unwrap()
            .iter()
            .find(|row| row.string("id") == Some("tile"))
            .unwrap();
        let style = tile.field("style");
        assert_eq!(style.string("background"), Some(color));
        assert!(!style.contains("backgroundFrom"));
        assert!(!tile.contains("layout"));
        assert!(!tile.contains("tappable"));
        let layout =
            json::parse(&fs::read_to_string(png.with_added_extension("layout")).unwrap()).unwrap();
        assert!(layout.as_list().unwrap().iter().any(|finding| {
            finding.string("rule") == Some("target") && finding.string("element") == Some("tile")
        }));
    }
    assert_eq!(
        fs::read(single_png).unwrap(),
        fs::read(batch_path("page-picked.png")).unwrap()
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cli_rejects_blocked_shot_reports_before_replacing_pngs() {
    let folder = std::env::temp_dir().join(format!("loom-shot-report-path-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("page.loom"),
        "Rect().frame(width: 8, height: 6)",
    )
    .unwrap();
    fs::write(folder.join("single.png"), b"previous single").unwrap();
    let mock = r#"{"width": 24, "height": 20}"#;
    fs::write(folder.join("page.mock.json"), mock).unwrap();
    fs::create_dir(folder.join("single.png.json")).unwrap();
    fs::create_dir(folder.join("batch")).unwrap();
    fs::write(folder.join("batch/page-default.png"), b"previous batch").unwrap();
    fs::create_dir(folder.join("batch/page-default-dark.png.layout")).unwrap();
    fs::create_dir(folder.join("protected")).unwrap();
    let library_path = "protected/page-default.png.json";
    let library = r#"{"name":"example","summary":"Test library","functions":[]}"#;
    fs::write(folder.join(library_path), library).unwrap();
    fs::create_dir(folder.join("host")).unwrap();
    let profile = r#"{"name":"headless","libraries":[]}"#;
    fs::write(folder.join("host/profile.json"), profile).unwrap();

    for (args, blocked) in [
        (&["single.png"][..], "single.png.json"),
        (&["--all", "batch"][..], "page-default-dark.png.layout"),
        (&["page.mock"][..], "page.mock.json"),
        (
            &["--all", "protected", "--library", library_path][..],
            "page-default.png.json",
        ),
        (&["--profile", "host", "host/profile"][..], "profile.json"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_loom-tools"))
            .current_dir(&folder)
            .env("LOOM_SHOT_TREE", "1")
            .args(["shot", "page.loom"])
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(blocked));
    }
    assert_eq!(
        fs::read(folder.join("single.png")).unwrap(),
        b"previous single"
    );
    assert_eq!(
        fs::read(folder.join("batch/page-default.png")).unwrap(),
        b"previous batch"
    );
    assert!(!folder.join("single.png.layout").exists());
    assert!(!folder.join("batch/page-default.png.json").exists());
    assert!(!folder.join("page.mock").exists());
    assert_eq!(
        fs::read_to_string(folder.join("page.mock.json")).unwrap(),
        mock
    );
    assert!(!folder.join("protected/page-default.png").exists());
    assert_eq!(
        fs::read_to_string(folder.join(library_path)).unwrap(),
        library
    );
    assert!(!folder.join("host/profile").exists());
    assert_eq!(
        fs::read_to_string(folder.join("host/profile.json")).unwrap(),
        profile
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn hosted_shot_measures_the_final_scenario_at_capture_scale() {
    use loom_render::{list::DisplayList, runtime::Display, software::paint};
    use loom_runtime::layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    };
    use std::cell::RefCell;

    struct Host<'a>(&'a RefCell<Vec<String>>);

    impl TextHost for Host<'_> {
        fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
            self.0.borrow_mut().push(item.text.to_owned());
            TextAnswer {
                size: Size {
                    width: 40.,
                    height: 15.,
                },
                reusable: true,
            }
        }

        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    let folder = std::env::temp_dir().join(format!("loom-shot-host-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let source = folder.join("host.loom");
    let output = folder.join("capture.png");
    fs::write(
        &source,
        r#"
state selected = false
Text(selected ? "after" : "before").id("caption").onTap { selected = true }
"#,
    )
    .unwrap();
    fs::write(
        folder.join("host.mock.json"),
        r#"{"width": 64, "height": 32, "scenarios": {"night": {"theme": "dark", "actions": [{"tap": "caption"}]}}}"#,
    )
    .unwrap();

    let measured = RefCell::new(Vec::new());
    let args = [
        source.display().to_string(),
        output.display().to_string(),
        "--scenario".into(),
        "night".into(),
    ];
    let result = loom_tools::runner::shot::command_with_host(&args, |shot| {
        assert_eq!(shot.scenario.theme.as_deref(), Some("dark"));
        shot.capture(&mut Host(&measured), |surface, frame| {
            assert_eq!(surface.scale, 2.);
            assert_eq!(frame.layout.layout.scale, 2.);
            assert!(frame.layout.theme.dark);
            assert!(!frame.display.layers.is_empty());
            assert!(measured.borrow().iter().any(|text| text == "after"));
            paint(surface, DisplayList::default(), &Display::default())
                .map_err(|error| format!("{error:?}"))
        })
    });
    let wrote_png = output.is_file();
    fs::remove_dir_all(folder).unwrap();
    assert!(result.unwrap().contains("128×64"));
    assert!(wrote_png);
    assert!(measured.into_inner().iter().any(|text| text == "before"));
}

#[test]
fn hosted_shot_shows_the_hint_or_the_value_of_a_field() {
    use loom_render::{
        list::DisplayList,
        runtime::{Display, Op},
        software::paint,
    };
    use loom_runtime::layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    };

    struct Host;
    impl TextHost for Host {
        fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
            panic!("unexpected text {}", item.text)
        }

        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    let folder = std::env::temp_dir().join(format!("loom-shot-fields-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let source = folder.join("fields.loom");
    let output = folder.join("fields.png");
    fs::write(
        folder.join("fields.mock.json"),
        r#"{"width": 100, "height": 90}"#,
    )
    .unwrap();
    let mut shown = Vec::new();
    for opacity in [1., 0.5] {
        fs::write(
            &source,
            format!(
                r#"
state name = ""
state value = "Anna"
VStack(spacing: 0) {{
    TextField("Name", text: $name).frame(width: 100, height: 30)
    TextField("Name", text: $value).frame(width: 100, height: 30)
    TextField("", text: $name).frame(width: 100, height: 30)
}}.opacity({opacity}).frame(width: 100, height: 90)
"#
            ),
        )
        .unwrap();
        let args = [source.display().to_string(), output.display().to_string()];
        loom_tools::runner::shot::command_with_host(&args, |shot| {
            shot.capture(&mut Host, |surface, page| {
                let tops: Vec<_> = page
                    .display
                    .ops
                    .iter()
                    .filter_map(|op| match op {
                        Op::Text { frame, .. } => Some((frame.y / 30.).floor()),
                        _ => None,
                    })
                    .collect();
                shown.push((page.display.drawing().is_some(), tops));
                paint(surface, DisplayList::default(), &Display::default())
                    .map_err(|error| format!("{error:?}"))
            })
        })
        .unwrap();
    }
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(shown, [(false, vec![0., 1.]), (true, vec![0., 1.])]);
}

#[test]
fn hosted_shot_json_reports_display_layer_count() {
    use loom_render::{list::DisplayList, runtime::Display, software::paint};
    use loom_runtime::layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    };

    struct Host;
    impl TextHost for Host {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer {
                size: Size {
                    width: 40.,
                    height: 15.,
                },
                reusable: true,
            }
        }

        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    let folder = std::env::temp_dir().join(format!("loom-shot-host-layers-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let source = folder.join("layers.loom");
    let output = folder.join("layers.png");
    fs::write(
        &source,
        r##"
VStack(spacing: 0) {
    Rect().fill("#dc4242").frame(width: 40, height: 20)
    Text("hello")
}
"##,
    )
    .unwrap();
    fs::write(
        folder.join("layers.mock.json"),
        r#"{"width": 64, "height": 48}"#,
    )
    .unwrap();

    let mut expected_layers = None;
    let args = [
        source.display().to_string(),
        output.display().to_string(),
        "--json".into(),
    ];
    let result = loom_tools::runner::shot::command_with_host(&args, |shot| {
        shot.capture(&mut Host, |surface, frame| {
            expected_layers = Some(frame.display.layers.len() as i64);
            paint(surface, DisplayList::default(), &Display::default())
                .map_err(|error| format!("{error:?}"))
        })
    });
    fs::remove_dir_all(folder).unwrap();

    let payload = json::parse(&result.unwrap()).unwrap();
    let expected = expected_layers.unwrap();
    assert!(expected > 0);
    assert_eq!(payload.integer("layers"), Some(expected));
}
