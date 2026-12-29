#![forbid(unsafe_code)]
use loom_tools::{
    json,
    protocol::Fields,
    runner::{
        Fonts,
        drive::{tree, validate},
    },
};
use std::{fs, path::PathBuf};

const PLACES: &str = r#"import "./parts.loom"
state tapped = false
VStack(align: .leading, spacing: 12) {
    Rect().width(80).height(50).id("one")
    Rect().width(80).height(50).offset(x: 5, y: -30).id("two")
    Rect().width(80).height(50).scale(1.5).id("grown")
    HStack(spacing: 7) {
        Rect().width(23).height(60).onTap { tapped = true }.id("tap")
        Rect().width(18).height(18).onTap { tapped = true }.disabled(true)
    }
    ZStack { Rect().width(300).height(90).id("inner") }.frame(width: 120, height: 40).clip(true).id("outer")
    Rect().width(900).height(4).opacity(0)
    if tapped { Rect().width(700).height(20).id("bar") }
    Badge(online: false)
}.width(390).height(640)
"#;
const PARTS: &str = r#"component Badge(online) {
    ZStack {
        Rect().width(30).height(30).offset(x: -40).id("badge")
        if online { Rect().width(9).height(9) }
    }
}
"#;
const COLORS: &str = r##"VStack {
    Text("a").color("#777")
    Text("b").color("#ffffff80").background(.accent)
    Text("c").color("#888").fontSize(19).fontWeight("semibold")
    Text("d").color("#888").fontSize(19).fontWeight("bold")
    Text("e").color("#888").fontSize(19).fontWeight("semibold").monospaced("digits")
    Text("f").color("#888").fontSize(24)
    Text("g").color("#999").font(.title)
}.background("#fff").width(300).height(600)
"##;
const FIELD: &str = r#"state name = ""
VStack { TextField("Name", text: $name).fillWidth().height(30).offset(x: 10).id("name") }.fillWidth().height(80)
"#;
const ROWS: &str = r#"state open = false
VStack(spacing: 0) {
    Rect().height(open ? 200 : 40).fillWidth().onTap { open = true }.id("bar")
    ScrollView {
        List(spacing: 0) {
            for i in range(0, 200) key i { Rect().width(50).height(40).id("row-\(i)") }
        }
    }.id("page").grow()
}
"#;

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("loom-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            fs::write(root.join(name), text).unwrap()
        }
        Self(root)
    }
    fn run(&self, words: &str) -> Result<String, String> {
        let mut words = words.split(' ').map(str::to_owned).collect::<Vec<_>>();
        words[0] = self.0.join(&words[0]).to_str().unwrap().to_owned();
        validate(&words, Fonts::Fixed)
    }
    fn findings(&self, words: &str) -> Vec<String> {
        let found = json::parse(&self.run(words).unwrap()).unwrap();
        let line = |finding: &loom_tools::Value| {
            ["theme", "rule", "element", "source", "detail"]
                .map(|key| finding.string(key).unwrap().to_owned())
                .join(" | ")
        };
        found.as_list().unwrap().iter().map(line).collect()
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn both(lines: &[&str]) -> Vec<String> {
    ["light", "dark"]
        .iter()
        .flat_map(|theme| lines.iter().map(move |line| format!("{theme} | {line}")))
        .collect()
}

#[test]
fn places_are_judged_after_the_actions_of_the_scenario() {
    let mock = r#"{"scenarios":{"tapped":{"actions":[{"tap":"tap"}],"theme":"dark"}}}"#;
    let folder = Folder::new(
        "validate-places",
        &[
            ("places.loom", PLACES),
            ("parts.loom", PARTS),
            ("places.mock.json", mock),
        ],
    );
    let mut expected = vec![
        "overlap | two | places.loom:5:5 | Intersects one",
        "alignment | two | places.loom:5:5 | Left edge 5.0 vs 0.0 of one",
        "alignment | grown | places.loom:6:5 | Left edge -20.0 vs 5.0 of two",
        "alignment | @0.3 | places.loom:7:5 | Left edge 0.0 vs -20.0 of grown",
        "overflow | grown | places.loom:6:5 | Outside safe area (0.0, 0.0, 400.0, 700.0)",
        "spacing | @0.3 | places.loom:7:5 | 7.0 pt",
        "target | tap | places.loom:8:9 | 23.0 × 60.0 pt",
        "clipping | inner | places.loom:11:14 | outer",
        "overflow | badge | parts.loom:3:9 | Outside safe area (0.0, 0.0, 400.0, 700.0)",
    ];
    assert_eq!(folder.findings("places.loom"), both(&expected));
    let bar = "overflow | bar | places.loom:13:17 | Outside safe area (0.0, 0.0, 400.0, 700.0)";
    expected.insert(8, bar);
    let expected = expected
        .iter()
        .map(|line| line.replace("400.0", "420.0"))
        .collect::<Vec<_>>();
    let expected = both(&expected.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(
        folder.findings("places.loom --scenario tapped --width 420"),
        expected
    );
}

#[test]
fn contrast_follows_the_font_and_the_theme() {
    let folder = Folder::new("validate-colors", &[("colors.loom", COLORS)]);
    let expected = |badge| {
        [
            "contrast | @0.0 | colors.loom:2:5 | 4.48 below 4.5".to_owned(),
            format!("contrast | @0.1 | colors.loom:3:5 | {badge} below 4.5"),
            "contrast | @0.2 | colors.loom:4:5 | 3.54 below 4.5".to_owned(),
            "contrast | @0.6 | colors.loom:8:5 | 2.85 below 4.5".to_owned(),
        ]
    };
    let light = expected("2.14").map(|line| format!("light | {line}"));
    let dark = expected("1.94").map(|line| format!("dark | {line}"));
    assert_eq!(
        folder.findings("colors.loom"),
        [&light[..], &dark[..]].concat()
    );
}

#[test]
fn contrast_uses_the_nearest_foreground_including_the_text_itself() {
    let page = r##"VStack {
    HStack { Text("Hidden").id("hidden") }
    VStack {
        Text("Readable").id("readable")
        Text("White").color("#fff").id("white")
    }.color("#000")
}.color("#fff").background("#fff")"##;
    let folder = Folder::new("validate-inherited-color", &[("row.loom", page)]);
    assert_eq!(
        folder.findings("row.loom"),
        both(&[
            "contrast | hidden | row.loom:2:14 | 1.00 below 4.5",
            "contrast | white | row.loom:5:9 | 1.00 below 4.5",
        ])
    );
}

#[test]
fn an_inset_moves_the_safe_area() {
    let folder = Folder::new("validate-field", &[("field.loom", FIELD)]);
    let at = "| field.loom:2:10 |";
    let expected = [
        format!("fieldInsets | name {at} Single field has 10.0 pt left and -10.0 pt right"),
        format!("overflow | name {at} Outside safe area (0.0, 0.0, 400.0, 700.0)"),
    ];
    assert_eq!(
        folder.findings("field.loom"),
        both(&expected.each_ref().map(String::as_str))
    );
    let expected = [
        format!("fieldInsets | name {at} Single field has 0.0 pt left and -20.0 pt right"),
        "overflow | @0 | field.loom:2:1 | Outside safe area (10.0, 10.0, 380.0, 680.0)".to_owned(),
        format!("overflow | name {at} Outside safe area (10.0, 10.0, 380.0, 680.0)"),
    ];
    assert_eq!(
        folder.findings("field.loom --inset 10"),
        both(&expected.each_ref().map(String::as_str))
    );
    assert_eq!(
        folder.findings("field.loom --width 0x190 --inset +0x1.4p3"),
        both(&expected.each_ref().map(String::as_str))
    );
}

#[test]
fn contrast_follows_inherited_fonts_and_local_overrides() {
    let page = r##"VStack {
    Text("large").color("#888").id("large")
    HStack {
        Text("inherited").color("#888").id("inherited")
        Text("small").color("#888").font(.caption).id("small")
        Text("local").color("#888").fontWeight("regular").id("local")
        Text("plain").color("#888").monospaced(false).id("plain")
    }.fontSize(19).monospaced("digits")
    HStack {
        Text("semi").color("#888").id("semi")
        Text("tnum").color("#888").fontFeatures(["tnum"]).id("tnum")
    }.font(.title)
}.fontSize(24).fontWeight("bold").background("#fff")"##;
    let folder = Folder::new("validate-fonts", &[("row.loom", page)]);
    assert_eq!(
        folder.findings("row.loom"),
        both(&[
            "contrast | small | row.loom:5:9 | 3.54 below 4.5",
            "contrast | local | row.loom:6:9 | 3.54 below 4.5",
            "contrast | semi | row.loom:10:9 | 3.54 below 4.5",
        ])
    );
    let args = [folder.0.join("row.loom").to_str().unwrap(), "--json"].map(str::to_owned);
    let result = json::parse(&tree(&args, Fonts::Fixed).unwrap()).unwrap();
    let labels: Vec<_> = result
        .field("elements")
        .as_list()
        .unwrap()
        .iter()
        .filter_map(|row| {
            let style = row.field("style");
            Some((
                row.string("id")?,
                style.string("font")?,
                style.string("fontFrom")?,
            ))
        })
        .collect();
    assert_eq!(
        labels,
        [
            ("large", ".AppleSystemUIFontBold 24.0", "default"),
            ("inherited", ".SFNS-Bold 19.0", "default"),
            ("small", ".SFNS-Regular 11.0", "caption"),
            ("local", ".SFNS-Regular 19.0", ".font"),
            ("plain", ".AppleSystemUIFontBold 19.0", ".font"),
            ("semi", ".AppleSystemUIFontDemi 20.0", "title"),
            ("tnum", ".SFNS-Semibold 20.0", "title"),
        ]
    );
}

#[test]
fn a_list_is_judged_with_the_rows_ready_on_the_first_frame() {
    let list = r##"ScrollView { List(spacing: 0) { for i in range(0, 100) key i { Rect().fill("#123456").frame(width: 50, height: 40).id("row-\(i)") } } }.id("page")"##;
    let folder = Folder::new("validate-list", &[("list.loom", list)]);
    let mut expected = vec!["clipping | @0.0 | list.loom:1:14 | page".to_owned()];
    expected.extend((17..20).map(|i| format!("clipping | row-{i} | list.loom:1:64 | page")));
    let expected = expected.iter().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(folder.findings("list.loom"), both(&expected));
}

#[test]
fn a_long_page_ends_with_a_note_and_a_line_limit_with_its_widths() {
    let rows =
        "VStack(spacing: 0) { for i in range(0, 5200) key i { Rect().width(2).height(0.1) } }";
    let text = r#"VStack { Text("Twelve signs").lineLimit(1).frame(width: 30, height: 20) }"#;
    let folder = Folder::new("validate-long", &[("rows.loom", rows), ("text.loom", text)]);
    let last = |theme| {
        format!("{theme} | incomplete | @0.0.4998.0 | rows.loom:1:54 | Inspection limit reached")
    };
    assert_eq!(folder.findings("rows.loom"), [last("light"), last("dark")]);
    assert_eq!(
        folder.findings("text.loom"),
        both(&["truncation | @0.0 | text.loom:1:10 | 84.0 pt in 30.0 pt"])
    );
}

#[test]
fn wrong_arguments_keep_the_words_and_the_order_of_the_checks() {
    let folder = Folder::new(
        "validate-arguments",
        &[("page.loom", "Spacer()"), ("broken.loom", "Text(")],
    );
    for (words, error) in [
        ("page.loom --width wide", "--width takes a number"),
        (
            "page.loom --width 0x1p --inset -1",
            "--width takes a number",
        ),
        ("page.loom --inset 0x401", "Invalid width or inset"),
        ("page.loom --width 0", "Invalid width or inset"),
        ("page.loom --width 4097", "Invalid width or inset"),
        ("page.loom --inset -1", "Invalid width or inset"),
        ("page.loom --inset nan", "Invalid width or inset"),
        ("broken.loom --inset wide", "--inset takes a number"),
        (
            "page.loom more",
            "wrong number of arguments for loomc validate. Run loomc help.",
        ),
        (
            "page.loom --trust app",
            "unknown option --trust for loomc validate",
        ),
    ] {
        assert_eq!(folder.run(words).unwrap_err(), error, "{words}");
    }
    let broken = folder.run("broken.loom --width 0").unwrap_err();
    assert!(broken.starts_with("1:6: "), "{broken}");
    let absent = folder.run("page.loom --scenario absent --width 0");
    assert!(absent.unwrap_err().contains("absent"));
    assert_eq!(
        folder.run("page.loom --json").unwrap(),
        r#"{"findings":[],"ok":true}"#
    );
}

#[test]
fn a_resize_and_scroll_each_update_the_rows_judged_for_clipping() {
    let mock = r#"{"scenarios":{
        "open":{"actions":[{"tap":"bar"}]},
        "top":{"actions":[{"scroll":0}]},
        "middle":{"actions":[{"scroll":3000}]},
        "up":{"actions":[{"scroll":9000},{"scroll":-4300}]}
    }}"#;
    let files = [("rows.loom", ROWS), ("rows.mock.json", mock)];
    let folder = Folder::new("validate-rows", &files);
    for (words, rows) in [
        ("rows.loom", (16..=18).collect::<Vec<_>>()),
        ("rows.loom --scenario open", (12..=24).collect()),
        ("rows.loom --scenario top", (16..=24).collect()),
        (
            "rows.loom --scenario middle",
            (58..=73).chain(91..=99).collect(),
        ),
        (
            "rows.loom --scenario up",
            (67..=74).chain(92..=108).collect(),
        ),
    ] {
        let line = |row| format!("clipping | row-{row} | rows.loom:6:44 | page");
        let list = "clipping | @0.1.0 | rows.loom:5:9 | page".to_owned();
        let expected = std::iter::once(list)
            .chain(rows.into_iter().map(line))
            .collect::<Vec<_>>();
        let expected = expected.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(folder.findings(words), both(&expected), "{words}");
    }
}

#[test]
fn libraries_beside_the_page_are_not_read() {
    let library = r#"{"name":"shop","functions":[{"name":"shop.price","parameters":["item"],"kind":"pure","access":"app"}]}"#;
    let page = "import shop\nVStack { Text(shop.price(1)) }\n";
    let files = [("side.loom", page), ("side.libraries.json", library)];
    let folder = Folder::new("validate-side", &files);
    assert_eq!(
        folder.run("side.loom"),
        Err("2:15: unknown library shop".into())
    );
}
