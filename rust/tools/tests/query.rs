#![forbid(unsafe_code)]
use loom_tools::{
    Value,
    elements::query::find,
    json,
    protocol::Fields,
    runner::{Fonts, drive::query},
};
use std::{fs, process::Command};

const ROWS: &str = r##"[
{"kind":"vstack","id":"page","depth":0,"frame":[0,0,200,100],"visible":true},
{"kind":"text","id":"title","depth":1,"frame":[10,10,80,20],"text":"Clip me","visible":true,
 "style":{"foreground":"#2481CC","opacity":0.5},"measurement":{"truncated":true},"components":["Header@12"]},
{"kind":"button","path":"0.1","depth":1,"frame":[70,20,60,24],"text":"Send","visible":true,"disabled":true,"clippedBy":["mask"]},
{"kind":"text","id":"label","depth":2,"frame":[75,24,40,16],"text":"Send","visible":true},
{"kind":"text","id":"terms","depth":0,"text":"Terms and Conditions"},
{"kind":"text","id":"sum","depth":0,"text":"a=b, 5 > 3"},
{"kind":"text","id":"street","depth":0,"text":"Stra\u00dfe caf\u00e9"}
]"##;

fn rows() -> Vec<Value> {
    json::parse(ROWS).unwrap().as_list().unwrap().to_vec()
}

#[test]
fn selectors_read_geometry_ancestry_style_and_state() {
    let rows = rows();
    for (selector, expected) in [
        ("kind=text and width>0", &["title", "label"][..]),
        ("kind=text and truncated", &["title"]),
        ("ancestor=page and width<=60", &["0.1", "label"]),
        ("x=0x0p1024 and width>0x1.4p6", &["page"]),
        ("parent=button", &["label"]),
        ("component=Header", &["title"]),
        ("overlaps=title", &["0.1"]),
        ("color=#2481ccff", &["title"]),
        ("style.opacity=0.5", &["title"]),
        ("text~SEND", &["0.1", "label"]),
        ("state.disabled", &["0.1"]),
        ("clipped and kind!=text", &["0.1"]),
        ("y >= 20 and x < 75", &["0.1"]),
        ("role=heading", &[]),
        ("text=\"Terms and Conditions\"", &["terms"]),
        (
            "kind=text and text~\"terms and cond\" and id=terms",
            &["terms"],
        ),
        ("text~\"a=b\"", &["sum"]),
        ("text~\"5 > 3\" and kind=text", &["sum"]),
        ("text~STRASSE", &["street"]),
        ("text~\"CAFE\u{301}\"", &["street"]),
        ("text~cafe", &[]),
        ("text~\"\"", &[]),
    ] {
        let answer = Value::Record(find(&rows, selector, 2000).unwrap());
        let matches = answer.field("matches").as_list().unwrap();
        let name = |row: &Value| row.string("id").or(row.string("path")).unwrap().to_owned();
        let names = matches.iter().map(name).collect::<Vec<_>>();
        assert_eq!(names, expected, "{selector}");
        assert_eq!(answer.integer("count"), Some(expected.len() as i64));
        assert_eq!(answer.field("more"), &Value::Bool(false));
    }
}

#[test]
fn component_selectors_match_equivalent_names_at_call_sites() {
    let rows = json::parse(
        r#"[{"depth":0,"id":"first","components":["Café@page.loom:2:10"]},
            {"depth":1,"id":"caption"},
            {"depth":0,"id":"second","components":["Cafe\u0301@page.loom:3:10"]},
            {"depth":0,"id":"other","components":["Caféteria@page.loom:4:10"]}]"#,
    )
    .unwrap();
    let rows = rows.as_list().unwrap();
    for (selector, expected) in [
        ("component=Cafe\u{301}", &["first", "second"][..]),
        ("component=Café", &["first", "second"]),
        ("component!=Cafe\u{301}", &["caption", "other"]),
        ("component=Cafe\u{301}@page.loom:2:10", &["first"]),
        ("component=Cafe", &[]),
        ("parent=Cafe\u{301}", &["caption"]),
        ("ancestor=Cafe\u{301}", &["caption"]),
    ] {
        let result = Value::Record(find(rows, selector, 2000).unwrap());
        let matches = result.field("matches").as_list().unwrap();
        let ids = matches
            .iter()
            .map(|row| row.string("id").unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, expected, "{selector}");
        assert_eq!(result.integer("count"), Some(expected.len() as i64));
    }
}

#[test]
fn wrong_selectors_are_named() {
    let rows = rows();
    let many = ["visible"; 17].join(" and ");
    for (selector, expected) in [
        ("unknown", "Unknown selector unknown"),
        ("kind=text and unknown", "Unknown selector unknown"),
        ("width=wide", "Expected a number after width"),
        ("width~10", "Expected a number after width"),
        ("kind<text", "Unsupported comparison kind<text"),
        ("id=a=b", "Invalid comparison id=a=b"),
        (&many, "Selector too long"),
    ] {
        assert_eq!(find(&rows, selector, 2000).unwrap_err(), expected);
    }
}

#[test]
fn matches_over_the_token_limit_are_only_counted() {
    let row = |y: i64| format!(r#"{{"kind":"text","frame":[0,{y},10,10],"text":"Row {y}"}}"#);
    let rows = (0..400).map(row).collect::<Vec<_>>().join(",");
    let rows = json::parse(&format!("[{rows}]")).unwrap();
    let answer = Value::Record(find(rows.as_list().unwrap(), "kind=text", 256).unwrap());
    let shown = answer.field("matches").as_list().unwrap().len();
    assert_eq!(answer.integer("count"), Some(400));
    assert_eq!(answer.field("more"), &Value::Bool(true));
    assert_eq!(shown, 13);
}

#[test]
fn query_finds_the_elements_of_a_played_page() {
    let root = std::env::temp_dir().join(format!("loom-query-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let page = root.join("page.loom");
    let source = r#"state open = false
component Badge(title) { Text(title).lineLimit(1).frame(width: 40) }
VStack(spacing: 4) {
    Badge(title: "One and two")
    Button("Go") { open = true }.id("go")
    if open { Rect().width(30).height(20).opacity(0.5).id("box") }
}
"#;
    fs::write(&page, source).unwrap();
    let mock = r#"{"scenarios":{"open":{"actions":[{"tap":"go"}]}}}"#;
    fs::write(page.with_extension("mock.json"), mock).unwrap();
    let ask = |words: &[&str]| {
        let page = page.to_str().unwrap();
        let words = [page].into_iter().chain(words.iter().copied());
        let words = words.map(str::to_owned);
        query(&words.collect::<Vec<_>>(), Fonts::Fixed)
    };
    assert_eq!(
        ask(&["component=Badge and truncated"]).unwrap(),
        r#"{"count":1,"matches":[{"components":["Badge@page.loom:4:5"],"frame":[180,326,40,16],"kind":"text","measurement":{"availableWidth":40,"fullWidth":77,"lines":1,"truncated":true},"path":"@0.0","source":"page.loom:2:26","text":"One and two"}],"more":false}"#
    );
    assert_eq!(
        ask(&["style.opacity=0.5"]).unwrap(),
        r#"{"count":0,"matches":[],"more":false}"#
    );
    assert_eq!(
        ask(&[
            "style.opacity=0.5",
            "--scenario",
            "open",
            "--width",
            "200",
            "--json"
        ])
        .unwrap(),
        r#"{"count":1,"matches":[{"frame":[85,366,30,20],"id":"box","kind":"rect","path":"@0.2.0","source":"page.loom:6:15"}],"more":false,"ok":true}"#
    );
    for (words, expected) in [
        (&["none", "--tokens", "x"][..], "--tokens takes an integer"),
        (&["none", "--width", "0"], "width must be 1...4096"),
        (&["none"], "Unknown selector none"),
        (
            &[],
            "wrong number of arguments for loomc query. Run loomc help.",
        ),
    ] {
        assert_eq!(ask(words).unwrap_err(), expected);
    }
    for (selector, expected) in [
        ("none", "Unknown selector none\n"),
        ("none\n", "Unknown selector none\n"),
        ("none\r\n", "Unknown selector none\r\n\n"),
    ] {
        let mut tools = Command::new(env!("CARGO_BIN_EXE_loom-tools"));
        let done = tools.arg("query").arg(&page).arg(selector).output();
        assert_eq!(String::from_utf8_lossy(&done.unwrap().stderr), expected);
    }
    fs::remove_dir_all(root).unwrap();
}
