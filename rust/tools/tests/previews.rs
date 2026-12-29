#![forbid(unsafe_code)]
use loom_tools::{
    Value, json,
    protocol::{Fields, object},
    runner::{
        ast,
        previews::{Candidate, SheetLayout, Tile, candidates, decode_variants, variant_reports},
    },
    scenario::Scenarios,
};
use std::{fs, io::Write};

fn expand(input: &str, scenarios: Option<&Scenarios>) -> Result<Vec<Candidate>, String> {
    candidates(
        &decode_variants(input)?,
        "base",
        scenarios,
        &["zinc", "amber"],
        ast::apply,
    )
}

#[test]
fn variant_reports_compare_against_the_first_tile_and_cap_changes() {
    let first = [json::parse(r#"{"id":"title","kind":"text","text":"Hello"}"#).unwrap()];
    let updated = [json::parse(r#"{"id":"title","kind":"text","text":"Updated"}"#).unwrap()];
    let added: Vec<_> = (0..30)
        .map(|index| object([("id", Value::string(&format!("tile{index}")))]))
        .collect();
    let reports = variant_reports(&[
        ("Original", &first),
        ("Changed", &updated),
        ("Original again", &first),
        ("Many changes", &added),
    ]);
    assert_eq!(reports[0].string("label"), Some("Original"));
    let changes = |index: usize| reports[index].field("changes").as_list().unwrap();
    assert!(changes(0).is_empty());
    assert_eq!(changes(1)[0].string("element"), Some("title"));
    assert!(changes(2).is_empty());
    assert_eq!(changes(3).len(), 25);
    assert_eq!(changes(3)[24].field("more"), &Value::Bool(true));
}

#[test]
fn decoding_accepts_inline_arrays_and_files_of_objects() {
    let rows = decode_variants(" \n\t [{}]").unwrap();
    assert_eq!(rows.len(), 1);
    for input in ["{}", "not json", "[{} , null]", "[[]]", "[1]"] {
        assert_eq!(
            decode_variants(input).unwrap_err(),
            "Expected a JSON array of preview variants",
            "{input}"
        );
    }

    let path =
        std::env::temp_dir().join(format!("loom-preview-variants-{}.json", std::process::id()));
    let mut file = fs::File::create_new(&path).unwrap();
    file.write_all(br#"[{"theme":"both"}]"#).unwrap();
    drop(file);
    let decoded = decode_variants(path.to_str().unwrap());
    fs::remove_file(path).unwrap();
    assert_eq!(
        decoded.unwrap(),
        decode_variants(r#"[{"theme":"both"}]"#).unwrap()
    );
}

#[test]
fn variants_expand_themes_inside_sorted_skins() {
    let sheet = expand(
        r#"[{"skin":"all","theme":"both","label":"Card"},{"skin":"zinc"}]"#,
        None,
    )
    .unwrap();
    let actual = sheet
        .iter()
        .map(|c| {
            (
                c.skin.as_str(),
                c.scenario.theme.as_deref().unwrap(),
                c.label.as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            ("builtin", "light", "Card · builtin · light"),
            ("builtin", "dark", "Card · builtin · dark"),
            ("amber", "light", "Card · amber · light"),
            ("amber", "dark", "Card · amber · dark"),
            ("zinc", "light", "Card · zinc · light"),
            ("zinc", "dark", "Card · zinc · dark"),
            ("zinc", "light", "zinc · light"),
        ]
    );
}

#[test]
fn named_scenarios_apply_only_when_a_file_is_available() {
    let scenarios = Scenarios::json(
        br#"{"theme":"dark","width":320,"height":200,"scenarios":{"wide":{"width":550,"direction":"rtl"}}}"#,
    )
    .unwrap();
    let sheet = expand(
        r#"[{},{"scenario":"wide","theme":"light","height":500,"scale":2},{}]"#,
        Some(&scenarios),
    )
    .unwrap();
    let values = sheet
        .iter()
        .map(|c| {
            (
                c.scenario.theme.as_deref(),
                c.scenario.width,
                c.scenario.height,
                c.scale,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            (Some("dark"), Some(320.), Some(200.), 1.),
            (Some("light"), Some(550.), Some(500.), 2.),
            (Some("dark"), Some(320.), Some(200.), 1.),
        ]
    );
    assert_eq!(sheet[1].scenario.direction.as_deref(), Some("rtl"));

    let input = r#"[{"scenario":"missing"}]"#;
    assert_eq!(
        expand(input, Some(&scenarios)).unwrap_err(),
        "unknown scenario missing. Available: default, wide"
    );
    let sheet = expand(input, None).unwrap();
    assert_eq!(sheet[0].scenario.theme.as_deref(), Some("light"));
    assert_eq!(
        (sheet[0].scenario.width, sheet[0].scenario.height),
        (None, None)
    );
}

#[test]
fn edits_run_once_per_row_on_the_original_source() {
    let variants = decode_variants(
        r#"[{},{"theme":"both","edits":[{"old":"base","new":"one"},{"old":"one","new":"two"}]},
        {"edits":[{"old":"base","new":"three"}]},{}]"#,
    )
    .unwrap();
    let mut calls = 0;
    let sheet = candidates(&variants, "base", None, &[], |source, edits| {
        calls += 1;
        ast::apply(source, edits)
    })
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(
        sheet.iter().map(|c| c.source.as_str()).collect::<Vec<_>>(),
        ["base", "two", "two", "three", "base"]
    );
    for input in [
        r#"[{"edits":[]}]"#,
        r#"[{"edits":"text"}]"#,
        r#"[{"edits":null}]"#,
        r#"[{"edits":[{},1]}]"#,
    ] {
        assert_eq!(expand(input, None).unwrap_err(), "Expected candidate edits");
    }
    assert_eq!(
        expand(r#"[{"edits":[{}]}]"#, None).unwrap_err(),
        "edit 1 has no old text"
    );
}

#[test]
fn input_and_expanded_sheet_have_separate_limits() {
    for (count, row, expected) in [(12, "{}", 12), (6, r#"{"theme":"both"}"#, 12)] {
        let input = format!("[{}]", [row].repeat(count).join(","));
        assert_eq!(expand(&input, None).unwrap().len(), expected);
    }
    for (count, row, expected) in [
        (0, "{}", "Expected 1 to 12 variants"),
        (13, "{}", "Expected 1 to 12 variants"),
        (
            7,
            r#"{"theme":"both"}"#,
            "Expanded sheet exceeds 12 variants",
        ),
    ] {
        let input = format!("[{}]", [row].repeat(count).join(","));
        assert_eq!(expand(&input, None).unwrap_err(), expected);
    }
}

#[test]
fn names_and_numbers_match_swift_casts_and_bounds() {
    for input in [r#"[{"skin":"pink"}]"#, r#"[{"theme":"sepia"}]"#] {
        assert_eq!(expand(input, None).unwrap_err(), "Unknown skin or theme");
    }
    for input in [
        r#"[{"scale":0.4}]"#,
        r#"[{"scale":3.1}]"#,
        r#"[{"width":0}]"#,
        r#"[{"height":2049}]"#,
        r#"[{"scale":false}]"#,
    ] {
        assert_eq!(
            expand(input, None).unwrap_err(),
            "Scale must be 0.5–3 and dimensions 1–2048"
        );
    }
    let scenarios = Scenarios::json(br#"{"width":320,"height":200}"#).unwrap();
    let sheet = expand(
        r#"[{"scale":"0.4","width":"0","height":"2049","theme":1,"skin":false,"label":null},
            {"scale":0.5,"width":true,"height":2048},
            {"scale":3,"width":2048,"height":35.5}]"#,
        Some(&scenarios),
    )
    .unwrap();
    let values = sheet
        .iter()
        .map(|c| (c.scale, c.scenario.width, c.scenario.height))
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            (1., Some(320.), Some(200.)),
            (0.5, Some(1.), Some(2048.)),
            (3., Some(2048.), Some(35.5)),
        ]
    );
    assert_eq!(sheet[0].label, "builtin · light");
}

#[test]
fn label_limit_keeps_extended_graphemes_whole() {
    let prefix = format!("{}e\u{301}👩‍💻", "x".repeat(46));
    let input = format!(r#"[{{"label":"{prefix}🇺🇦"}}]"#);
    let sheet = expand(&input, None).unwrap();
    assert_eq!(sheet[0].label, format!("{prefix} · builtin · light"));
}

#[test]
fn four_tiles_form_two_columns_with_labels_above_them() {
    let tiles = [Tile {
        width: 400,
        height: 300,
    }; 4];
    let sheet = SheetLayout::new(&tiles).unwrap();
    assert_eq!((sheet.width, sheet.height), (848, 712));
    let first = sheet.label(0).unwrap();
    let third = sheet.picture(2).unwrap();
    assert_eq!(
        (first.x, first.y, first.width, first.height),
        (16., 13., 400., 18.)
    );
    assert_eq!(
        (third.x, third.y, third.width, third.height),
        (16., 390., 400., 300.)
    );
    assert!(sheet.picture(4).is_none());
}

#[test]
fn preview_sheet_shares_fractional_frames_and_keeps_cli_limits() {
    use loom_tools::preview::{Pixels, SheetLayout as PortableSheet};

    let tiles = [
        Tile {
            width: 521,
            height: 761,
        },
        Tile {
            width: 120,
            height: 1900,
        },
        Tile {
            width: 2048,
            height: 90,
        },
        Tile {
            width: 1,
            height: 1,
        },
        Tile {
            width: 801,
            height: 603,
        },
    ];
    let portable =
        PortableSheet::new(&tiles.map(|t| Pixels::new(t.width.into(), t.height.into()))).unwrap();
    let sheet = SheetLayout::new(&tiles).unwrap();
    assert_eq!(
        (i64::from(sheet.width), i64::from(sheet.height)),
        (portable.width, portable.height)
    );
    for i in 0..tiles.len() {
        for (frame, rect) in [
            (sheet.label(i).unwrap(), portable.top_down_label(i)),
            (sheet.picture(i).unwrap(), portable.top_down_picture(i)),
        ] {
            assert_eq!(
                [frame.x, frame.y, frame.width, frame.height].map(f64::to_bits),
                [rect.x, rect.y, rect.width, rect.height].map(f64::to_bits),
            );
        }
    }
    assert!(sheet.label(tiles.len()).is_none());
    assert!(SheetLayout::new(&[tiles[0]; 12]).is_some());
    assert!(SheetLayout::new(&[tiles[0]; 13]).is_none());
    assert!(
        SheetLayout::new(&[Tile {
            width: 0,
            height: 1
        }])
        .is_none()
    );
    assert!(
        SheetLayout::new(&[Tile {
            width: 1,
            height: 0
        }])
        .is_none()
    );
    let huge = Tile {
        width: u32::MAX,
        height: u32::MAX,
    };
    assert!(!SheetLayout::fits(1., 1., 1., &[huge]));
}

#[test]
fn the_pixel_budget_includes_earlier_tiles() {
    let half = Tile {
        width: 4000,
        height: 2000,
    };
    assert!(SheetLayout::fits(2000., 1000., 2., &[half]));
    assert!(!SheetLayout::fits(2001., 1000., 2., &[half]));
    assert!(!SheetLayout::fits(1., 1., 1., &[half, half]));
    assert!(!SheetLayout::fits(f64::INFINITY, 10., 1., &[]));
    assert!(SheetLayout::new(&[]).is_none());
}

#[test]
fn cli_renders_and_reports_edited_variants_from_one_source() {
    use loom_render::{Frame, picture_layer::PictureLayer};
    use loom_runtime::layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    };
    use loom_tools::runner::previews::command_with_host;

    struct Host;
    impl TextHost for Host {
        fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
            TextAnswer {
                size: Size {
                    width: (item.text.chars().count() as f64 * 8.).min(max_width),
                    height: 16.,
                },
                reusable: true,
            }
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    let folder = std::env::temp_dir().join(format!("loom-previews-cli-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let source_path = folder.join("card.loom");
    let output_path = folder.join("sheet.png");
    let source = r#"VStack { Text("base").id("caption") }"#;
    fs::write(&source_path, source).unwrap();
    let variants = r#"[
        {"label":"Before"},
        {"label":"After","edits":[{"old":"base","new":"after"}]},
        {"label":"Dark","theme":"both"}
    ]"#;
    let args = vec![
        source_path.to_string_lossy().into_owned(),
        variants.into(),
        output_path.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let mut host = Host;
    let mut captures = 0;
    let result = command_with_host(&args, |shot| {
        captures += 1;
        shot.preview_raster(&mut host, |surface, _| {
            PictureLayer::covering(Frame {
                width: f64::from(surface.width * surface.scale),
                height: f64::from(surface.height * surface.scale),
                ..Frame::default()
            })
            .map_err(|error| format!("{error:?}"))
        })
    })
    .unwrap();

    assert_eq!(captures, 8);
    let report = json::parse(&result).unwrap();
    assert_eq!(report.field("ok"), &Value::Bool(true));
    assert_eq!(report.integer("width"), Some(848));
    assert_eq!(report.integer("height"), Some(1512));
    let entries = report.field("variants").as_list().unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(
        entries[0].string("label"),
        Some("Before · builtin · light · 400×700 @1.0x")
    );
    assert!(entries[0].field("changes").as_list().unwrap().is_empty());
    assert_eq!(
        entries[1].string("label"),
        Some("After · builtin · light · 400×700 @1.0x")
    );
    assert!(!entries[1].field("changes").as_list().unwrap().is_empty());
    assert_eq!(
        entries[2].string("label"),
        Some("Dark · builtin · light · 400×700 @1.0x")
    );
    assert_eq!(
        entries[3].string("label"),
        Some("Dark · builtin · dark · 400×700 @1.0x")
    );
    assert_eq!(fs::read(&source_path).unwrap(), source.as_bytes());
    assert!(
        fs::read(&output_path)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );

    let root = folder.to_str().unwrap();
    let profile = r#"{"name":"Shop","libraries":[],"tooling":{"themeDirectory":"."}}"#;
    fs::write(folder.join("profile.json"), profile).unwrap();
    let themes = r##"{"order":["Day"],"Day":{"colors":{"background":"#ff0000"},"isDark":false}}"##;
    fs::write(folder.join("themes.json"), themes).unwrap();
    let options = ["--repo", root, "--profile", root].map(str::to_owned);
    let mut backgrounds = Vec::new();
    let _ = command_with_host(&[&args[..], &options].concat(), |shot| {
        backgrounds.extend(shot.background());
        shot.preview_raster(&mut host, |_, _| {
            PictureLayer::covering(Frame::default()).map_err(|error| format!("{error:?}"))
        })
    });
    assert_eq!(backgrounds.first(), Some(&[1., 0., 0., 1.]));

    let prelude = folder.join("prelude.png");
    let prelude_source = "component Badge() { Rect() }";
    fs::write(&prelude, prelude_source).unwrap();
    let blocked = vec![
        source_path.to_string_lossy().into_owned(),
        "[{}]".into(),
        prelude.to_string_lossy().into_owned(),
        "--prelude".into(),
        prelude.to_string_lossy().into_owned(),
    ];
    let error = command_with_host(&blocked, |_| panic!("output aliases an input"));
    assert!(error.unwrap_err().contains("would overwrite an input file"));
    assert_eq!(fs::read_to_string(prelude).unwrap(), prelude_source);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cli_loads_sidecar_libraries_json_for_screen_previews() {
    use loom_render::{Frame, picture_layer::PictureLayer};
    use loom_runtime::layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    };
    use loom_tools::runner::previews::command_with_host;

    struct Host(Vec<String>);
    impl TextHost for Host {
        fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
            self.0.push(item.text.to_owned());
            TextAnswer {
                size: Size {
                    width: (item.text.chars().count() as f64 * 8.).min(max_width),
                    height: 16.,
                },
                reusable: true,
            }
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }

    let folder = std::env::temp_dir().join(format!("loom-previews-sidecar-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let source_path = folder.join("shop.loom");
    let libraries_path = folder.join("shop.libraries.json");
    let mock_path = folder.join("shop.mock.json");
    let output_path = folder.join("sheet.png");
    let library = r#"{"name":"shop","summary":"Test shop library","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"app","summary":"Returns formatted price"}]}"#;
    fs::write(
        &source_path,
        "import shop\nVStack { Text(shop.price(1)).id(\"price\") }\n",
    )
    .unwrap();
    fs::write(&libraries_path, library).unwrap();
    fs::write(&mock_path, r#"{"libraries":{"shop.price":"42 USD"}}"#).unwrap();

    let args = vec![
        source_path.to_string_lossy().into_owned(),
        r#"[{"label":"Price"}]"#.into(),
        output_path.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let mut host = Host(Vec::new());
    let result = command_with_host(&args, |shot| {
        shot.preview_raster(&mut host, |surface, _| {
            PictureLayer::covering(Frame {
                width: f64::from(surface.width * surface.scale),
                height: f64::from(surface.height * surface.scale),
                ..Frame::default()
            })
            .map_err(|error| format!("{error:?}"))
        })
    })
    .unwrap();

    let report = json::parse(&result).unwrap();
    assert_eq!(report.field("ok"), &Value::Bool(true));
    assert_eq!(report.field("variants").as_list().unwrap().len(), 1);
    assert!(host.0.iter().any(|text| text == "42 USD"));
    assert!(
        fs::read(&output_path)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    fs::remove_dir_all(folder).unwrap();
}
