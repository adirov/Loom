#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    preview::{
        Candidate, CompilationFailure, ConsentState, DevicePreset, EventLog, Pixels, PreviewSymbol, Rect, SessionState, SessionTransition,
        SheetLayout, Size, StageLayout, candidates, decode_variants, reply, tile_label, variant_reports,
    },
    protocol::Fields,
    scenario::Scenarios,
};
use std::{fs, path::PathBuf};

fn temporary_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("loom-preview-{}-{name}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn rows(text: &str) -> Vec<Value> {
    decode_variants(text).unwrap()
}

fn sheet(variants: &str, scenarios: Option<&Scenarios>) -> Result<Vec<Candidate>, String> {
    candidates(&rows(variants), "base", scenarios, &["zinc".into(), "amber".into()], |edits, source| {
        Ok(source.to_string() + &edits.iter().filter_map(|e| e.string("new")).collect::<String>())
    })
}

fn labels(sheet: &[Candidate]) -> Vec<&str> {
    sheet.iter().map(|c| c.label.as_str()).collect()
}

// PreviewVariantsTests

#[test]
fn skins_and_themes_expand_in_a_stable_order() {
    let sheet = sheet(r#"[{"skin": "all", "theme": "both", "label": "Card"}]"#, None).unwrap();
    assert_eq!(
        labels(&sheet),
        ["Card · builtin · light", "Card · builtin · dark", "Card · amber · light", "Card · amber · dark", "Card · zinc · light", "Card · zinc · dark"]
    );
    assert_eq!(sheet.iter().map(|c| c.skin.as_str()).collect::<Vec<_>>(), ["builtin", "builtin", "amber", "amber", "zinc", "zinc"]);
    assert_eq!(
        sheet.iter().map(|c| c.scenario.theme.as_deref().unwrap()).collect::<Vec<_>>(),
        ["light", "dark", "light", "dark", "light", "dark"]
    );
}

#[test]
fn matching_a_skin_keeps_the_requested_spelling() {
    let skins = ["Café".to_string()];
    let expand = |text| {
        loom_tools::preview::expanded(&rows(text), "base", None, &skins, |_, _| unreachable!())
    };
    let tiles = expand(r#"[{}, {"skin":"Cafe\u0301","theme":"both"}]"#).unwrap();
    assert_eq!(
        tiles
            .iter()
            .map(|(i, c)| (*i, c.skin.as_str(), c.label.as_str()))
            .collect::<Vec<_>>(),
        [
            (0, "builtin", "builtin · light"),
            (1, "Cafe\u{301}", "Cafe\u{301} · light"),
            (1, "Cafe\u{301}", "Cafe\u{301} · dark"),
        ]
    );
    assert!(expand(r#"[{"skin":"Cafe"}]"#).is_err());
    assert!(expand(r#"[{"skin":"CAFÉ"}]"#).is_err());
}

#[test]
fn preview_labels_count_whole_characters() {
    let title = "پیام‌ها و درخواست‌های اخیر گروه‌های بایگانی‌شده ۱";
    let boundary = "กำ".repeat(48);
    let input = format!(r#"[{{"label":"{title}"}},{{"label":"{boundary}!"}}]"#);
    let tiles = sheet(&input, None).unwrap();
    assert_eq!(tiles[0].label, format!("{title} · builtin · light"));
    assert_eq!(tiles[1].label, format!("{boundary} · builtin · light"));
}

#[test]
fn a_variant_overrides_its_scenario() {
    let scenarios = Scenarios::json(br#"{"theme": "dark", "width": 320, "height": 200}"#).unwrap();
    let sheet = sheet(r#"[{}, {"theme": "light", "width": 500, "scale": 2}]"#, Some(&scenarios)).unwrap();
    assert_eq!(sheet.iter().map(|c| c.scenario.theme.as_deref().unwrap()).collect::<Vec<_>>(), ["dark", "light"]);
    assert_eq!(sheet.iter().map(|c| c.scenario.width).collect::<Vec<_>>(), [Some(320.), Some(500.)]);
    assert_eq!(sheet.iter().map(|c| c.scenario.height).collect::<Vec<_>>(), [Some(200.), Some(200.)]);
    assert_eq!(sheet.iter().map(|c| c.scale).collect::<Vec<_>>(), [1., 2.]);
    assert!(self::sheet(r#"[{"scenario": "missing"}]"#, Some(&scenarios)).is_err());
}

#[test]
fn edits_apply_to_their_own_variant() {
    let sheet = sheet(r#"[{}, {"edits": [{"new": "+one"}, {"new": "+two"}]}, {}]"#, None).unwrap();
    assert_eq!(sheet.iter().map(|c| c.source.as_str()).collect::<Vec<_>>(), ["base", "base+one+two", "base"]);
    assert!(self::sheet(r#"[{"edits": []}]"#, None).is_err());
    assert!(self::sheet(r#"[{"edits": "text"}]"#, None).is_err());
}

#[test]
fn limits_count_expanded_variants() {
    let many = |item: &str, count: usize| format!("[{}]", vec![item; count].join(","));
    assert_eq!(sheet(&many(r#"{"theme": "both"}"#, 6), None).unwrap().len(), 12);
    assert!(sheet(&many(r#"{"theme": "both"}"#, 7), None).is_err());
    assert_eq!(sheet(&many("{}", 12), None).unwrap().len(), 12);
    assert!(sheet(&many("{}", 13), None).is_err());
    assert!(sheet("[]", None).is_err());
}

#[test]
fn unknown_names_and_sizes_out_of_range_are_refused() {
    for variant in [r#"{"skin": "pink"}"#, r#"{"theme": "sepia"}"#, r#"{"scale": 0.4}"#, r#"{"scale": 3.1}"#, r#"{"width": 0}"#, r#"{"height": 2049}"#] {
        assert!(sheet(&format!("[{variant}]"), None).is_err(), "{variant}");
    }
    let long = sheet(&format!(r#"[{{"label": "{}"}}]"#, "x".repeat(60)), None).unwrap();
    assert_eq!(long[0].label, "x".repeat(48) + " · builtin · light");
}

#[test]
fn decode_variants_label_reports_and_reply() {
    let parsed = decode_variants(r#"[{"theme":"light","label":"Day"},{"theme":"dark","label":"Night"}]"#).unwrap();
    assert_eq!(parsed.len(), 2);
    assert!(decode_variants(r#"{"not":"array"}"#).is_err());
    assert!(decode_variants("not json").is_err());

    let folder = temporary_folder("variants");
    let file = folder.join("preview-variants.json");
    fs::write(&file, r#"[{"theme":"both"}]"#).unwrap();
    assert_eq!(decode_variants(file.to_str().unwrap()).unwrap().len(), 1);

    let expanded = sheet(r#"[{"theme": "both", "label": "Card"}]"#, None).unwrap();
    assert_eq!(tile_label(&expanded[0], 360., 640.), "Card · builtin · light · 360×640 @1.0x");

    let row = |text: &str| loom_tools::json::parse(&format!(r#"[{{"id": "title", "kind": "text", "text": "{text}", "frame": {{"x": 0.0, "y": 0.0, "w": 100.0, "h": 20.0}}}}]"#)).unwrap();
    let (a, b) = (row("Hello"), row("Updated"));
    let reports = variant_reports(&[("A".into(), a.as_list().unwrap().to_vec()), ("B".into(), b.as_list().unwrap().to_vec())]);
    assert_eq!(reports[0].field("changes").as_list().unwrap().len(), 0);
    assert!(!reports[1].field("changes").as_list().unwrap().is_empty());

    let layout = SheetLayout::new(&[Pixels::new(300, 200)]).unwrap();
    let png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    let out = folder.join("preview-out.png");
    let written = reply(reports.clone(), &layout, Some(&out), &png).unwrap();
    assert_eq!(written.string("png"), Some(out.to_str().unwrap()));
    assert_eq!(fs::read(&out).unwrap(), png);

    let inline = reply(reports.clone(), &layout, None, &png).unwrap();
    let images = inline.field("images").as_list().unwrap();
    assert_eq!(images[0].string("base64"), Some("iVBORw0KGgo="));
    assert!(reply(reports, &layout, None, &vec![0; (2 << 20) + 1]).is_err());
}

// PreviewSheetLayoutTests

fn layout(count: usize, width: i64, height: i64) -> SheetLayout {
    SheetLayout::new(&vec![Pixels::new(width, height); count]).unwrap()
}

#[test]
fn the_grid_has_up_to_three_columns_and_four_tiles_make_a_square() {
    assert!(SheetLayout::new(&[]).is_none());
    for (count, columns, rows) in [(1, 1, 1), (2, 2, 1), (3, 3, 1), (4, 2, 2), (5, 3, 2), (6, 3, 2), (7, 3, 3), (12, 3, 4)] {
        let sheet = layout(count, 400, 300);
        assert_eq!(sheet.width, columns * 416 + 16, "{count}");
        assert_eq!(sheet.height, rows * 350 + 12, "{count}");
    }
}

#[test]
fn cells_stay_wide_enough_for_the_label_and_below_their_limits() {
    let small = layout(1, 50, 40);
    assert_eq!([small.width, small.height], [322, 102]);
    assert_eq!(small.label(0), Rect::new(16., 71., 290., 18.));
    assert_eq!(small.picture(0), Rect::new(136., 22., 50., 40.));
    let large = layout(1, 1040, 3040);
    assert_eq!([large.width, large.height], [552, 822]);
    assert_eq!(large.picture(0), Rect::new(146., 22., 260., 760.));
}

#[test]
fn tiles_of_one_sheet_never_overlap_and_stay_inside() {
    let tiles: Vec<Pixels> = [(800, 600), (120, 1900), (520, 760), (2048, 90), (300, 300)].iter().map(|&(w, h)| Pixels::new(w, h)).collect();
    let sheet = SheetLayout::new(&tiles).unwrap();
    let bounds = Rect::new(0., 0., sheet.width as f64, sheet.height as f64);
    let frames: Vec<Rect> = (0..tiles.len()).flat_map(|i| [sheet.label(i), sheet.picture(i)]).collect();
    for (index, frame) in frames.iter().enumerate() {
        assert!(bounds.contains(frame), "{index}");
        for other in &frames[..index] {
            assert!(!frame.intersects(other), "{index}");
        }
    }
    assert_eq!(sheet.label(3).min_x(), sheet.label(0).min_x());
    assert!(sheet.label(3).max_y() < sheet.picture(0).min_y());

    let top_down: Vec<Rect> = (0..tiles.len()).flat_map(|i| [sheet.top_down_label(i), sheet.top_down_picture(i)]).collect();
    for (index, frame) in top_down.iter().enumerate() {
        assert!(bounds.contains(frame), "{index}");
        for other in &top_down[..index] {
            assert!(!frame.intersects(other), "{index}");
        }
    }
    assert!(sheet.top_down_label(0).max_y() < sheet.top_down_picture(0).min_y());
    assert!(sheet.top_down_label(3).min_y() > sheet.top_down_picture(0).max_y());
}

#[test]
fn the_pixel_budget_counts_earlier_tiles() {
    let half = Pixels::new(4000, 2000);
    assert!(SheetLayout::fits(Size::new(2000., 1000.), 2., &[half]));
    assert!(!SheetLayout::fits(Size::new(2001., 1000.), 2., &[half]));
    assert!(!SheetLayout::fits(Size::new(1., 1.), 1., &[half, half]));
    assert!(!SheetLayout::fits(Size::new(0., 10.), 1., &[]));
    assert!(!SheetLayout::fits(Size::new(f64::INFINITY, 10.), 1., &[]));
}

// PreviewStageLayoutTests

const BOUNDS: Size = Size { width: 900., height: 600. };

#[test]
fn fit_fills_the_pane_at_every_zoom() {
    for zoom in [0.5, 1., 2.] {
        let layout = StageLayout::new(BOUNDS, DevicePreset::Fit, None, zoom);
        assert_eq!(layout.stage, Rect::of_size(BOUNDS));
        assert_eq!(layout.header.height, 0.);
        assert_eq!(layout.body, Rect::of_size(BOUNDS));
        assert_eq!(layout.preview.size(), Size::new(900. / zoom, 600. / zoom));
        assert_eq!(layout.body_bounds.size(), layout.preview.size());
        assert_eq!(layout.corner, 0.);
    }
}

#[test]
fn panel_keeps_its_header_above_the_document() {
    let layout = StageLayout::new(BOUNDS, DevicePreset::FloatingPanel, None, 0.5);
    assert_eq!(layout.stage, Rect::new(360., 173., 180., 254.));
    assert_eq!(layout.header, Rect::new(0., 0., 180., 14.));
    assert_eq!(layout.body, Rect::new(0., 14., 180., 240.));
    assert_eq!(layout.preview, Rect::new(0., 0., 360., 480.));
    assert_eq!(layout.body_bounds, layout.preview);
    assert_eq!(layout.corner, 14.);
    assert_eq!(layout.body_corner, 0.);
}

#[test]
fn stage_larger_than_the_pane_starts_at_the_padding() {
    let layout = StageLayout::new(Size::new(300., 200.), DevicePreset::WidgetLarge, None, 2.);
    assert_eq!(layout.stage, Rect::new(18., 18., 580., 640.));
    assert_eq!(layout.corner, 18.);
    assert_eq!(layout.body_corner, 9.);
}

#[test]
fn sheet_width_is_limited_by_the_pane_only_when_it_was_chosen() {
    let narrow = Size::new(336., 400.);
    let chosen = StageLayout::new(narrow, DevicePreset::Wide640, Some(640.), 2.);
    assert_eq!(chosen.preview.size(), Size::new(150., 182.));
    assert_eq!(chosen.stage, Rect::new(18., 18., 300., 364.));
    assert_eq!(StageLayout::new(narrow, DevicePreset::Wide640, None, 2.).preview.width, 640.);
    assert_eq!(StageLayout::new(narrow, DevicePreset::WidgetCompact, Some(640.), 2.).preview.width, 290.);
}

#[test]
fn tiny_pane_still_lays_out_a_usable_document() {
    for preset in DevicePreset::ALL {
        let layout = StageLayout::new(Size::ZERO, preset, preset.size().map(|s| s.width), 1.);
        assert!(layout.preview.width >= 120., "{}", preset.name());
        assert!(layout.preview.height >= 120., "{}", preset.name());
    }
}

#[test]
fn width_picks_the_preset() {
    use DevicePreset::*;
    for (width, preset) in [(320., Compact320), (380.9, Sheet380), (479.1, Panel480), (640., Wide640), (500., Sheet380), (321., Sheet380)] {
        assert_eq!(StageLayout::preset(Some(width), FloatingPanel), Some(preset), "{width}");
    }
    assert_eq!(StageLayout::preset(None, Panel480), Some(Fit));
    assert_eq!(StageLayout::preset(None, SidePanel), None, "a device keeps its preset");
}

#[test]
fn zoom_is_limited() {
    assert_eq!([0., 0.5, 1.15, 9.].map(StageLayout::zoom), [0.5, 0.5, 1.15, 2.]);
}

#[test]
fn inspector_label_stays_in_the_pane() {
    let label = Size::new(120., 16.);
    assert_eq!(StageLayout::inspector_label(label, Rect::new(100., 200., 50., 30.), BOUNDS), Rect::new(100., 174., 120., 20.));
    assert_eq!(StageLayout::inspector_label(label, Rect::new(100., 10., 50., 30.), BOUNDS), Rect::new(100., 46., 120., 20.), "no room above");
    assert_eq!(StageLayout::inspector_label(label, Rect::new(880., 0., 50., 600.), BOUNDS), Rect::new(772., 572., 120., 20.));
    assert_eq!(
        StageLayout::inspector_label(Size::new(400., 16.), Rect::new(-40., 200., 50., 30.), Size::new(200., 600.)),
        Rect::new(8., 174., 184., 20.)
    );
}

#[test]
fn performance_label_sits_in_the_top_right_corner() {
    assert_eq!(StageLayout::performance_label(100., BOUNDS), Rect::new(774., 8., 116., 22.));
    assert_eq!(StageLayout::performance_label(400., Size::new(200., 100.)), Rect::new(8., 8., 184., 22.));
}

// PreviewPaneModelTests

#[derive(Clone)]
struct Compilation {
    source: &'static str,
    id: i32,
}

struct Failure {
    message: &'static str,
    line: i64,
    column: i64,
}

impl CompilationFailure for Failure {
    fn message(&self) -> &str {
        self.message
    }
    fn line(&self) -> i64 {
        self.line
    }
    fn column(&self) -> i64 {
        self.column
    }
}

fn session() -> SessionState<Compilation> {
    SessionState::new(|c: &Compilation| c.source.to_string())
}

fn show(transition: SessionTransition) {
    assert_eq!(transition, SessionTransition::Show);
}

#[test]
fn event_log_default_formatting_redaction_trim_and_clear() {
    let mut log = EventLog::default();
    assert_eq!(log.max_events(), 200);
    let redact = |value: &Value| (value == &Value::string("secret")).then(|| Value::string("<redacted>"));
    log.append("emit", &[Value::string("secret"), Value::Int(42)], Some(&redact), Some(1.));
    assert_eq!(log.events().len(), 1);
    assert_eq!(log.events()[0].arguments, "\"<redacted>\", 42");
    log.set_max_events(2);
    for n in 1..=3 {
        log.append("emit", &[Value::Int(n)], None, Some(n as f64 + 1.));
    }
    assert_eq!(log.events().iter().map(|e| e.arguments.as_str()).collect::<Vec<_>>(), ["2", "3"]);
    log.set_max_events(0);
    assert!(log.events().is_empty());
    log.append("emit", &[Value::Int(4)], None, None);
    assert!(log.events().is_empty());
    log.set_max_events(-1);
    log.append("emit", &[Value::Int(5)], None, None);
    assert!(log.events().is_empty());
    log.clear();
    assert!(log.events().is_empty());
}

#[test]
fn session_validation_error_keeps_previous_state_and_formats_diagnostics() {
    let mut session = session();
    let first = Compilation { source: "first", id: 1 };
    show(session.evaluate(first.clone(), false, None, &ConsentState::Allowed));
    session.activate(first);
    session.fail(&Failure { message: "bad", line: 3, column: 7 });
    assert_eq!(session.error(), Some("3:7: bad"));
    assert_eq!(session.compilation().map(|c| c.id), Some(1));
    assert_eq!(session.source("fallback"), "first");
    session.fail(&Failure { message: "plain", line: 0, column: 0 });
    assert_eq!(session.error(), Some("plain"));
    assert_eq!(session.compilation().map(|c| c.id), Some(1));
}

#[test]
fn session_validation_before_and_after_consent() {
    let first = Compilation { source: "first", id: 1 };
    let mut before = session();
    assert_eq!(before.evaluate(first.clone(), true, Some("invalid"), &ConsentState::Allowed), SessionTransition::Error("invalid".into()));
    assert_eq!(before.error(), Some("invalid"));
    assert!(before.compilation().is_none());
    let mut after = session();
    show(after.evaluate(first.clone(), false, None, &ConsentState::Allowed));
    after.activate(first);
    after.fail(&Failure { message: "invalid", line: 0, column: 0 });
    assert_eq!(after.error(), Some("invalid"));
    assert_eq!(after.compilation().map(|c| c.id), Some(1));
}

#[test]
fn session_blocked_review_recheck_source_priority_and_release() {
    let first = Compilation { source: "first", id: 1 };
    let second = Compilation { source: "second", id: 2 };
    let mut session = session();
    let consent = ConsentState::Blocked { title: "Title".into(), detail: "Detail".into() };
    assert_eq!(
        session.evaluate(first.clone(), false, None, &consent),
        SessionTransition::Blocked { title: "Title".into(), detail: "Detail".into() }
    );
    assert!(session.compilation().is_none());
    assert_eq!(session.blocked().map(|b| b.0), Some("Title"));
    assert_eq!(session.pending_recheck().map(|c| c.id), Some(1));
    assert_eq!(session.source("fallback"), "first");
    assert_eq!(session.review_consent(second.clone()), SessionTransition::Recompile);
    assert_eq!(session.pending_recheck().map(|c| c.id), Some(1));
    session.fail(&Failure { message: "newer error", line: 0, column: 0 });
    assert_eq!(session.blocked_compilation().map(|c| c.id), Some(1));
    assert_eq!(session.error(), Some("newer error"));
    show(session.review_consent(first));
    assert_eq!(session.compilation().map(|c| c.id), Some(1));
    assert!(session.blocked().is_none());
    assert!(session.blocked_compilation().is_none());
    assert_eq!(session.error(), Some("newer error"));
    session.stop_preview();
    assert_eq!(session.source("fallback"), "fallback");
    show(session.evaluate(second.clone(), false, None, &ConsentState::Allowed));
    session.activate(second);
    assert_eq!(session.source("fallback"), "second");
    session.release();
    assert!(session.compilation().is_none());
    assert!(session.blocked_compilation().is_none());
    assert!(session.blocked().is_none());
    assert!(session.error().is_none());
    assert_eq!(session.source("fallback"), "fallback");
}

#[test]
fn symbol_parsing_prefix_length_parts_bounds_and_gray_color() {
    assert_eq!(PreviewSymbol::parse("symbol:star:24:gray").unwrap().color, "secondary");
    assert_eq!(PreviewSymbol::parse("symbol:star:1:white").unwrap().size, 1.);
    assert_eq!(PreviewSymbol::parse("symbol:star:128:white").unwrap().size, 128.);
    for key in ["icons:star:24:gray", "symbol:star:0:gray", "symbol:star:129:gray", "symbol:star:24", "symbol:star:24:gray:extra"] {
        assert!(PreviewSymbol::parse(key).is_none(), "{key}");
    }
    assert!(PreviewSymbol::parse(&format!("symbol:{}:1:red", "x".repeat(115))).is_some());
    assert!(PreviewSymbol::parse(&format!("symbol:{}:1:red", "x".repeat(116))).is_none());
}

#[test]
fn preview_symbol_accepts_both_hex_prefixes_and_checks_the_resulting_size() {
    for (input, size) in [
        ("0X8.8", 8.5),
        ("0x8.8", 8.5),
        ("+0X1P7", 128.0),
        ("0X2p-1", 1.0),
    ] {
        let key = format!("symbol:star:{input}:gray");
        assert_eq!(
            PreviewSymbol::parse(&key).map(|s| s.size),
            Some(size),
            "{key}"
        );
    }
    for input in ["0X", "0X.", "0X1p", "0X1p-1", "0X81", "-0X8.8", "0X8Z"] {
        let key = format!("symbol:star:{input}:gray");
        assert!(PreviewSymbol::parse(&key).is_none(), "{key}");
    }
}
