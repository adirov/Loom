#![forbid(unsafe_code)]
use loom_runtime::{
    host::{
        DrawsSymbol, TextCluster, TextFacts, TextFont, TextFrame, TextQueries, TextQuery, TextRow,
        TextStyles,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::Value,
    session::Session,
};
use loom_tools::{
    driver::run_with_captures,
    json,
    protocol::Fields,
    runner::{
        Fonts, budget,
        drive::{query, tree, validate},
        profile, run,
    },
};
use std::{cell::Cell, fs, path::PathBuf, process::ExitCode};

const PAGE: &str = r#"
VStack(align: .leading) {
    Text("Hello").id("short")
    Text("Hello there").lineLimit(1).frame(width: 90).id("long")
}
"#;

thread_local! {
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

struct Wide;

impl TextHost for Wide {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        ASKED.set(ASKED.get() + 1);
        TextAnswer {
            size: Size {
                width: item.text.len() as f64 * 10.,
                height: 20.,
            },
            reusable: true,
        }
    }
    fn text_lines(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        _: &Session<'_>,
    ) -> Option<(f64, usize)> {
        let full = item.text.len() as f64 * 10.;
        Some((full, (full / width).ceil() as usize))
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const WIDE: Fonts = Fonts::Host(|_| Box::new(Wide));

struct Measuring;

impl TextHost for Measuring {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        Wide.text(item, width)
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn text_queries(&self) -> Option<TextQueries> {
        Some(facts)
    }
    fn symbols(&self) -> Option<DrawsSymbol> {
        Some(|name, is_dark| name == if is_dark { "moon" } else { "star" })
    }
}

fn facts(query: &TextQuery<'_>) -> Option<TextFacts> {
    if query.name == "text.font" {
        let size = query.values.double(query.font).unwrap_or(13.);
        return Some(TextFacts::Font(TextFont {
            ascent: size,
            descent: 2.,
            cap_height: 9.,
            x_height: 6.,
        }));
    }
    let text = query.values.text(query.text).ok()?;
    let size = match query.font {
        Value::Record(id) => {
            let fields = query.values.record(id).ok()?.1;
            fields
                .iter()
                .filter_map(|&value| query.values.double(value))
                .sum()
        }
        font => query.values.double(font)?,
    };
    let width = text.len() as f64 * size + 0.5;
    Some(match query.name {
        "text.lines" => TextFacts::Rows(vec![TextRow {
            text,
            width,
            baseline: size,
            ink: Some([1., -size, width, size]),
        }]),
        "text.clusters" => TextFacts::Clusters(vec![TextCluster {
            text,
            index: Some(0),
            line: 0,
            edges: [2., width],
            is_backwards: true,
            top: 0.,
            baseline: size,
            ascent: size,
            descent: 1.,
            font: "Wide".into(),
            size,
            glyphs: 3,
            glyph_index: 0,
        }]),
        "text.frames" => TextFacts::Frames(vec![TextFrame {
            y: size,
            width,
            height: 14.,
            is_right_to_left: query.line_limit == 1,
        }]),
        _ => TextFacts::Size([width.min(query.max_width), size], query.line_limit),
    })
}

struct Page(PathBuf);

impl Page {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("loom-fonts-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("page.loom"), PAGE).unwrap();
        Self(root)
    }
    fn words(&self, more: &[&str]) -> Vec<String> {
        let page = self.0.join("page.loom").to_str().unwrap().to_owned();
        let more = more.iter().map(|word| word.to_string());
        [page].into_iter().chain(more).collect()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn frames_and_truncation_follow_the_fonts_of_the_host() {
    let page = Page::new("frames");
    let measured = |fonts: Fonts| {
        let words = page.words(&["width>=0"]);
        let found = json::parse(&query(&words, fonts).unwrap()).unwrap();
        let rows = found.field("matches").as_list().unwrap();
        let sizes = rows[1..].iter().map(|row| {
            let frame = row.field("frame").as_list().unwrap();
            let measurement = row.field("measurement");
            (
                [2, 3].map(|side| frame[side].as_double().unwrap()),
                measurement.field("fullWidth").as_double().unwrap(),
                measurement.field("truncated").is_truthy(),
            )
        });
        sizes.collect::<Vec<_>>()
    };
    assert_eq!(
        measured(Fonts::Fixed),
        [([35., 16.], 35., false), ([90., 16.], 77., false)]
    );
    assert_eq!(
        measured(WIDE),
        [([50., 20.], 50., false), ([90., 20.], 110., true)]
    );
    let outline = tree(&page.words(&[]), WIDE).unwrap();
    assert!(outline.contains("50×20) \"Hello\""), "{outline}");
    let words = page.words(&[]);
    assert!(
        !validate(&words, Fonts::Fixed)
            .unwrap()
            .contains("truncation")
    );
    let findings = validate(&words, WIDE).unwrap();
    assert!(findings.contains("110.0 pt in 90.0 pt"), "{findings}");
}

#[test]
fn every_command_asks_the_host_it_is_given() {
    let page = Page::new("asked");
    let budget_file = page.0.join("page.budget.json");
    fs::write(budget_file, r#"{"frameMs":1000000000}"#).unwrap();
    let journal = page.0.join("journal.json");
    let journal = ["--journal", journal.to_str().unwrap()];
    let commands: [(&str, &dyn Fn(Fonts)); 6] = [
        ("tree", &|fonts| {
            drop(tree(&page.words(&[]), fonts).unwrap())
        }),
        ("validate", &|fonts| {
            drop(validate(&page.words(&[]), fonts).unwrap())
        }),
        ("query", &|fonts| {
            drop(query(&page.words(&["kind=text"]), fonts).unwrap())
        }),
        ("run", &|fonts| {
            drop(run::command(&page.words(&journal), fonts).unwrap())
        }),
        ("profile", &|fonts| {
            let words = [vec!["profile".to_owned()], page.words(&[])].concat();
            let none = |_: &[String]| Err(String::new());
            let status = run_with_captures(&words, |run| run(fonts), none, none);
            assert_eq!(status, ExitCode::SUCCESS);
        }),
        ("budget", &|fonts| {
            drop(budget::command(&page.words(&[]), fonts).unwrap())
        }),
    ];
    for (name, command) in commands {
        ASKED.set(0);
        command(Fonts::Fixed);
        assert_eq!(ASKED.get(), 0, "{name}");
        command(WIDE);
        assert!(ASKED.get() > 0, "{name}");
    }
}

#[test]
fn a_page_that_measures_text_itself_keeps_the_fixed_letters() {
    let page = Page::new("own");
    for (call, answer) in [
        ("measure(\"Hello\")[0]", "35"),
        ("size(\"Hello\")[0]", "35"),
        ("drawingSize(\"Hello\")[0]", "35"),
        ("lines(\"Hello\")[0].width", "35"),
        ("clusters(\"Hello\")[4].x", "28"),
        ("font(20) == nil", "true"),
        ("containerSize(\"Hello\") == nil", "true"),
        ("frames(\"Hello\") == nil", "true"),
        ("ink(\"Hello\") == nil", "true"),
    ] {
        let source = format!("import text\nVStack {{ Text(str(text.{call})) }}");
        fs::write(page.0.join("page.loom"), source).unwrap();
        let outline = tree(&page.words(&[]), WIDE).unwrap();
        let shown = format!("{}×16) \"{answer}\"", answer.len() * 7);
        assert!(outline.contains(&shown), "{call}: {outline}");
    }
}

#[test]
fn a_page_measures_text_itself_with_the_fonts_of_the_host() {
    let page = Page::new("facts");
    for (call, answer) in [
        ("measure(\"Hello\", 20)", "[101, 20, 0]"),
        ("size(\"Hello\", 20, 90, 2)", "[90, 20, 2]"),
        ("drawingSize(\"Hello\", 20)", "[100.5, 20]"),
        ("lines(\"Hello\", 20)[0].ink", "[1, -20, 100.5, 20]"),
        ("clusters(\"Hello\", 20)[0].caret", "100.5"),
        ("clusters(\"Hello\", 20)[0].width", "98.5"),
        ("clusters(\"Hello\", 20)[0].length", "5"),
        ("size(\"\", 20)", "[0, 0, 0]"),
        ("lines(\"\", 20)", "[]"),
        ("font(20).ascender", "20"),
        ("font(20).descender", "-2"),
        ("font().ascender", "13"),
        ("font(20).capHeight", "9"),
        ("font(20).xHeight", "6"),
        ("containerSize(\"Hello\", 20)", "[110.5, 20]"),
        ("containerSize(\"Hello\", 20, 90)", "[90, 20]"),
        ("containerSize(\"Hello\", 20, 4)", "[4, 20]"),
        ("containerSize(\"\\nHello\", 20, 4)", "[10, 20]"),
        ("containerSize(\"Hello\\n\", 20, 4)", "[10, 20]"),
        ("containerSize(\"He\\nllo\", 20, 4)", "[4, 20]"),
        ("frames(\"Hello\", 20)[0].width", "101"),
        ("frames(\"Hello\", 20)[0].y", "20"),
        ("frames(\"Hello\", 20)[0].height", "14"),
        ("frames(\"Hello\", 20)[0].rtl", "false"),
        ("frames(\"Hello\", 20, 90, 1)[0].rtl", "true"),
        ("frames(\"\", 20)", "[]"),
        ("ink(\"Hello\", 20)", "[1, -20, 100.5, 20]"),
        ("ink(\"Hello\", 20, 2)", "[-50.5, -21, 103, 22.5]"),
        (
            "ink(\"Hello\", [\"size\": 20, \"kern\": 1])",
            "[1, -21, 105.5, 21]",
        ),
        (
            "ink(\"Hello\", [\"size\": 20, \"kern\": 1], 2)",
            "[-50.5, -21, 103, 22.5]",
        ),
        ("ink(\"\", 20) == nil", "true"),
        ("ink(5, 20) == nil", "true"),
        ("ink(\"Hello\", 20, 0) == nil", "true"),
        ("ink(\"Hello\", 20, 17) == nil", "true"),
        ("ink(\"Hello\", 20, 1 / pow(10, 308)) == nil", "true"),
        (
            "ink(join(map(range(0, 1025), i => \"a\"), \"\"), 20) == nil",
            "true",
        ),
        (
            "frames(join(map(range(0, 16385), i => \"a\"), \"\"), 20) == nil",
            "true",
        ),
    ] {
        let source = format!("import text\nVStack {{ Text(str(text.{call})) }}");
        fs::write(page.0.join("page.loom"), source).unwrap();
        let fonts = Fonts::Host(|_| Box::new(Measuring));
        let outline = tree(&page.words(&[]), fonts).unwrap();
        assert!(outline.contains(&format!("\"{answer}\"")), "{call}: {outline}");
    }
}

#[test]
fn a_page_asks_the_host_which_symbols_it_draws() {
    let page = Page::new("symbols");
    let source =
        r#"Text(join(map(["star", "moon", "", nil], name => str(symbolAvailable(name))), " "))"#;
    fs::write(page.0.join("page.loom"), source).unwrap();
    let scenarios = r#"scenario "night" { theme("dark") }"#;
    fs::write(page.0.join("page.mock.loom"), scenarios).unwrap();
    let night = ["--scenario", "night"];
    let measuring = Fonts::Host(|_| Box::new(Measuring));
    for (fonts, flags, answer) in [
        (measuring, &[][..], "true false false false"),
        (measuring, &night, "false true false false"),
        (WIDE, &[], "false false false false"),
        (Fonts::Fixed, &[], "false false false false"),
    ] {
        let outline = tree(&page.words(flags), fonts).unwrap();
        assert!(outline.contains(&format!("\"{answer}\"")), "{outline}");
    }
}

struct Styled(f64);

impl TextHost for Styled {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        let (width, height) = (self.0, 20.);
        TextAnswer {
            size: Size { width, height },
            reusable: true,
        }
    }
    fn text_lines(&mut self, _: TextItem<'_>, _: f64, _: &Session<'_>) -> Option<(f64, usize)> {
        Some((self.0, 1))
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn set_text_styles(&mut self, styles: Option<&TextStyles>) {
        self.0 = styles.map_or(1., |styles| styles["title"].0);
    }
}

#[test]
fn a_page_takes_the_theme_of_its_project() {
    let page = Page::new("project");
    let source = r#"VStack { Text("Hello").font(.title).foreground(.accent) }"#;
    fs::write(page.0.join("page.loom"), source).unwrap();
    let scenarios = r#"scenario "night" { theme("dark") }"#;
    fs::write(page.0.join("page.mock.loom"), scenarios).unwrap();
    fs::write(
        page.0.join("profile.json"),
        r#"{"name":"Shop","libraries":[],"tooling":{"themeDirectory":"look"}}"#,
    )
    .unwrap();
    fs::create_dir_all(page.0.join("look")).unwrap();
    let themes = r##"{"order":["Other","Day","Night"],
        "Other":{"colors":{"accent":"#030303"},"fonts":{"title":[30,"bold"]},"isDark":false},
        "Day":{"colors":{"":"#040404","accent":"#010101"},"fonts":{"title":[15,"medium"]},"isDark":false},
        "Night":{"colors":{"accent":"#020202"},"fonts":{"title":[16,"medium"]},"isDark":true}}"##;
    let folder = page.0.to_str().unwrap();
    let project = ["--profile", folder, "--repo", folder];
    let night = [&project[..], &["--scenario", "night"]].concat();
    let shown = |flags: &[&str]| {
        let words = page.words(&[flags, &["--json"]].concat());
        let reply = tree(&words, Fonts::Host(|_| Box::new(Styled(0.)))).unwrap();
        let report = json::parse(&reply).unwrap();
        let text = &report.field("elements").as_list().unwrap()[1];
        let width = text.field("frame").as_list().unwrap()[2].as_double();
        let style = text.field("style");
        let [font, color] = ["font", "foreground"].map(|key| style.string(key).unwrap().to_owned());
        (width.unwrap(), font, color)
    };
    let standard = shown(&project[..2]);
    assert_eq!(standard.0, 1.);
    assert_eq!(shown(&project), standard);
    fs::write(page.0.join("look/themes.json"), "{").unwrap();
    assert_eq!(shown(&project), standard);
    fs::write(page.0.join("look/themes.json"), themes).unwrap();
    assert_eq!(shown(&project[..2]), standard);
    let expected = [
        (15., ".AppleSystemUIFontMedium 15.0", "#010101FF"),
        (16., ".AppleSystemUIFontMedium 16.0", "#020202FF"),
    ];
    let expected = expected.map(|(width, font, color)| (width, font.into(), color.into()));
    assert_eq!([shown(&project), shown(&night)], expected);
    let telegram = r#"{"name":"Telegram","libraries":[]}"#;
    fs::write(page.0.join("profile.json"), telegram).unwrap();
    assert_eq!(shown(&project), standard);
    fs::create_dir_all(page.0.join("tools/loom")).unwrap();
    fs::rename(page.0.join("look"), page.0.join("tools/loom/theme")).unwrap();
    assert_eq!([shown(&project), shown(&night)], expected);
    let extremes = themes.replace("[15,", "[0.5,").replace("[16,", "[900,");
    fs::write(page.0.join("tools/loom/theme/themes.json"), extremes).unwrap();
    assert_eq!([shown(&project).0, shown(&night).0], [1., 200.]);
}

#[test]
fn the_tests_of_a_page_measure_with_the_fonts_of_the_host() {
    let page = Page::new("tests");
    let test = r#"test "letters" { expect(element("short").frame.width == 50) }"#;
    fs::write(page.0.join("page.test.loom"), test).unwrap();
    let words = [vec!["test".to_owned()], page.words(&[])].concat();
    let passes = |fonts: Fonts| {
        let measured = |run: &dyn Fn(Fonts) -> ExitCode| run(fonts);
        let none = |_: &[String]| Err(String::new());
        run_with_captures(&words, measured, none, none) == ExitCode::SUCCESS
    };
    assert!(!passes(Fonts::Fixed));
    assert!(passes(WIDE));
}

#[test]
fn profile_scroll_distance_follows_the_host_text_height() {
    let page = Page::new("profile");
    let source = r#"ScrollView {
    VStack(spacing: 0) {
        Text("One")
        Text("Two")
        Text("Three")
        Text("Four")
    }
}"#;
    fs::write(page.0.join("page.loom"), source).unwrap();
    fs::write(
        page.0.join("page.mock.json"),
        r#"{"width":200,"height":72}"#,
    )
    .unwrap();
    let words = page.words(&["--json"]);
    let distance = |fonts| {
        let reply = profile::command_with_fonts(&words, fonts).unwrap();
        let report = json::parse(&reply).unwrap();
        let phases = report.field("phases").as_list().unwrap();
        phases[2].field("scrollDistance").as_double().unwrap()
    };
    assert_eq!(distance(Fonts::Fixed), 0.);
    assert_eq!(distance(WIDE), 8.);
}

#[test]
fn bench_times_scroll_when_the_hosts_rows_overflow() {
    let page = Page::new("bench");
    let rows = "Text(\"Row\")\n".repeat(40);
    let source = format!("ScrollView {{ VStack(spacing: 0) {{\n{rows}}} }}.grow()");
    fs::write(page.0.join("page.loom"), source).unwrap();
    let output = page.0.join("report.json");
    let words = [
        vec!["bench".to_owned()],
        page.words(&["--runs", "2", "--output", output.to_str().unwrap()]),
    ]
    .concat();
    let scrolls = |height, fonts| {
        let mock = format!(r#"{{"width":400,"height":{height}}}"#);
        fs::write(page.0.join("page.mock.json"), mock).unwrap();
        let none = |_: &[String]| Err(String::new());
        let code = run_with_captures(&words, |run| run(fonts), none, none);
        assert_eq!(code, ExitCode::SUCCESS);
        let report = json::parse(&fs::read_to_string(&output).unwrap()).unwrap();
        let runs = report.field("screens").field("page").as_list().unwrap();
        runs.iter()
            .map(|run| run.field("scrollMs").as_double().unwrap() > 0.)
            .collect::<Vec<_>>()
    };
    assert_eq!(scrolls(700, Fonts::Fixed), [false; 2]);
    assert_eq!(scrolls(700, WIDE), [true; 2]);
    assert_eq!(scrolls(900, WIDE), [false; 2]);
    assert_eq!(scrolls(600, Fonts::Fixed), [true; 2]);
}

#[test]
fn drive_uses_host_text_and_symbols_to_choose_the_button() {
    let page = Page::new("drive");
    let source = r#"import text
VStack {
    if text.measure("WWWWWW", ["size": 28])[0] > 80 && symbolAvailable("star") {
        Button("Large") { emit("large") }.id("wide")
    } else {
        Button("Small") { emit("small") }.id("narrow")
    }
}"#;
    fs::write(page.0.join("page.loom"), source).unwrap();
    let press = |fonts, id| {
        let steps = format!(r#"[{{"press":"{id}"}}]"#);
        let args = [vec!["drive".to_owned()], page.words(&["--steps", &steps])].concat();
        let none = |_: &[String]| Err(String::new());
        run_with_captures(&args, |run| run(fonts), none, none)
    };
    assert_eq!(press(Fonts::Fixed, "narrow"), ExitCode::SUCCESS);
    assert_eq!(press(Fonts::Fixed, "wide"), ExitCode::from(2));
    assert_eq!(
        press(Fonts::Host(|_| Box::new(Measuring)), "wide"),
        ExitCode::SUCCESS
    );
}

#[test]
fn streaming_drive_enters_the_font_host_but_surveys_and_mcp_do_not() {
    let from_host = ExitCode::from(47);
    let dispatch = |command: &str, flag: &str| {
        let args = [command, flag, "--unknown"].map(str::to_owned);
        let none = |_: &[String]| Err(String::new());
        run_with_captures(&args, |_| from_host, none, none)
    };
    assert_eq!(dispatch("page.loom", "--drive"), from_host);
    for flag in ["--list", "--all", "--changed", "--mcp"] {
        assert_eq!(dispatch("drive", flag), ExitCode::from(2));
    }
    assert_eq!(dispatch("survey", "--list"), ExitCode::from(2));
}
