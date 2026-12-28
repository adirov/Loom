#![forbid(unsafe_code)]
use loom_runtime::{
    host::{TextCluster, TextFacts, TextQueries, TextQuery, TextRow},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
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
}

fn facts(query: &TextQuery<'_>) -> Option<TextFacts> {
    let text = query.values.text(query.text).ok()?;
    let size = query.values.double(query.font)?;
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
    ] {
        let source = format!("import text\nVStack {{ Text(str(text.{call})) }}");
        fs::write(page.0.join("page.loom"), source).unwrap();
        let outline = tree(&page.words(&[]), WIDE).unwrap();
        let shown = format!("14×16) \"{answer}\"");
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
    ] {
        let source = format!("import text\nVStack {{ Text(str(text.{call})) }}");
        fs::write(page.0.join("page.loom"), source).unwrap();
        let fonts = Fonts::Host(|_| Box::new(Measuring));
        let outline = tree(&page.words(&[]), fonts).unwrap();
        assert!(outline.contains(&format!("\"{answer}\"")), "{call}: {outline}");
    }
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
