#![forbid(unsafe_code)]
use loom_tools::{
    Value, json,
    protocol::{Fields, encode},
    runner::{Fonts, run::command},
};
use std::{fs, path::Path};

const PAGE: &str = r#"
import shop
state item = "tea"
state left = 0 from shop.stock(item)
state secret = ""
state done = ""
state count = 0
VStack {
    Text(shop.price(item))
    Text(done)
    TextField("Password", text: $secret).secure().id("field")
    Button("Buy") { shop.buy(item, 2); item = "milk"; emit("bought", item) }.id("buy")
    Button("Load") { done = await shop.load(secret); emit("loaded", done) }.id("load")
    Button("Wait") { every(0.01) { count += 1 } }.id("wait")
}
on bought(name) { emit("outer", name, [1, 0.5]) }
on reply(first) { count = first }
"#;

const LIBRARY: &str = r#"{"name":"shop","summary":"Shop.","functions":[
{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"app","summary":"Price."},
{"name":"shop.buy","parameters":["item","count"],"optional":1,"kind":"action","access":"app","summary":"Buy."},
{"name":"shop.stock","parameters":["item"],"optional":0,"kind":"source","access":"app","summary":"Stock."},
{"name":"shop.load","parameters":["item"],"optional":0,"kind":"async","access":"app","summary":"Load."}]}"#;

const MOCK: &str = r#"{"libraries":{
"shop.price":{"byArgument":{"tea":"1","milk":"2"}},
"shop.stock":{"byArgument":{"tea":{"value":5,"publish":[{"value":7,"delayMs":500}]},"milk":3}},
"shop.buy":{"reply":{"handler":"reply","args":[4,5],"delayMs":10}},
"shop.load":{"sequence":[{"value":"a hidden b","delayMs":20}]}},
"scenarios":{
"buy":{"actions":[{"tap":"buy"},{"advance":10}]},
"load":{"actions":[{"type":["field","hidden"]},{"tap":"load"},{"advance":20}]},
"wait":{"actions":[{"tap":"wait"},{"advance":60}]},
"later":{"actions":[{"advance":1000}]},
"wrong":{"actions":[{"tap":"load"},{"tap":"load"},{"advance":100}]}}}"#;

const OPENING: [&str; 4] = [
    r#"call shop.price ["tea"] "1""#,
    r#"source shop.stock ["tea"]"#,
    "result shop.stock 5",
    "state left 5 0",
];

fn lines(file: &Path) -> Vec<String> {
    let journal = json::parse(&fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(journal.integer("version"), Some(1));
    assert_eq!(journal.integer("discarded"), Some(0));
    let entries = journal.field("entries").as_list().unwrap().iter();
    entries
        .enumerate()
        .map(|(index, entry)| {
            assert_eq!(entry.integer("sequence"), Some(index as i64));
            let timed = ["call", "result", "reply"].contains(&entry.string("kind").unwrap());
            assert_eq!(entry.field("durationMs") != &Value::Null, timed);
            let mut line = ["kind", "name"]
                .map(|key| entry.string(key).unwrap())
                .join(" ");
            for key in ["arguments", "value", "previous"] {
                if entry.contains(key) {
                    line += " ";
                    line += &encode(entry.field(key));
                }
            }
            line
        })
        .collect()
}

#[test]
fn run_records_what_a_scenario_does() {
    let root = std::env::temp_dir().join(format!("loom-run-journal-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = |name: &str| root.join(name).to_str().unwrap().to_owned();
    for (name, text) in [
        ("page.loom", PAGE),
        ("shop.json", LIBRARY),
        ("page.mock.json", MOCK),
    ] {
        fs::write(file(name), text).unwrap();
    }
    let output = root.join("journal.json");
    let run = |scenario: &str| {
        let args = [
            file("page.loom"),
            "--library".into(),
            file("shop.json"),
            "--scenario".into(),
            scenario.into(),
            "--journal".into(),
            file("journal.json"),
        ];
        command(&args, Fonts::Fixed)
    };
    let ticks = (0..6)
        .map(|n| format!("state count {} {n}", n + 1))
        .collect::<Vec<_>>();
    let cases: [(&str, Vec<&str>); 5] = [
        ("default", vec![]),
        (
            "buy",
            vec![
                r#"call shop.buy ["tea",2]"#,
                r#"state item "milk" "tea""#,
                r#"handled bought ["milk"]"#,
                r#"event outer ["milk",[1,0.5]]"#,
                r#"source shop.stock ["milk"]"#,
                "result shop.stock 3",
                "state left 3 5",
                r#"call shop.price ["milk"] "2""#,
                r#"reply shop.buy [4,5] "reply""#,
                "handled reply [4,5]",
                "state count 4 0",
            ],
        ),
        (
            "load",
            vec![
                r#"state secret "<redacted>" """#,
                r#"state done "<redacted>" """#,
                r#"event loaded ["<redacted>"]"#,
            ],
        ),
        ("wait", ticks.iter().map(String::as_str).collect()),
        ("later", vec!["result shop.stock 7", "state left 7 5"]),
    ];
    for (scenario, expected) in cases {
        let text = run(scenario).unwrap();
        let expected = [&OPENING[..], &expected[..]].concat();
        let count = expected.len();
        assert_eq!(lines(&output), expected, "{scenario}");
        assert_eq!(
            text,
            format!("Recorded {count} entries in {}", output.display())
        );
    }
    let message = "shop.load: mock responses exhausted at call 2";
    assert_eq!(run("wrong").unwrap_err(), message);
    assert_eq!(lines(&output).last().unwrap(), &format!("error {message}"));
    assert_eq!(
        command(&[file("page.loom")], Fonts::Fixed).unwrap_err(),
        "loomc run requires --journal <out.json>"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn run_keeps_the_input_when_the_journal_path_names_it() {
    let root = std::env::temp_dir().join(format!("loom-run-source-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let page = root.join("page.loom");
    let alias = root.join(".").join("page.loom");
    let args = [
        page.to_str().unwrap().to_owned(),
        "--journal".into(),
        alias.to_str().unwrap().to_owned(),
    ];
    for source in ["Spacer()\n", "Spacer(\n"] {
        fs::write(&page, source).unwrap();
        assert_eq!(
            command(&args, Fonts::Fixed).unwrap_err(),
            "the journal path would overwrite the input source"
        );
        assert_eq!(fs::read_to_string(&page).unwrap(), source);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn run_keeps_both_scenario_file_formats_when_journal_path_names_them() {
    let root = std::env::temp_dir().join(format!("loom-run-scenario-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let page = root.join("page.loom");
    fs::write(&page, "Text(\"hello\")").unwrap();

    for (extension, fixture) in [
        ("mock.json", r#"{"width":80,"height":40}"#),
        ("mock.loom", r#"scenario "default" { theme("light") }"#),
    ] {
        let scenario = page.with_extension(extension);
        fs::write(&scenario, fixture).unwrap();
        let args = |journal: &Path| {
            [
                page.to_str().unwrap().to_owned(),
                "--journal".into(),
                journal.to_str().unwrap().to_owned(),
            ]
        };

        let ordinary = root.join(format!("{extension}.journal.json"));
        command(&args(&ordinary), Fonts::Fixed).unwrap();
        assert!(ordinary.is_file());

        assert_eq!(
            command(&args(&scenario), Fonts::Fixed).unwrap_err(),
            "the journal path would overwrite an input file"
        );
        assert_eq!(fs::read_to_string(&scenario).unwrap(), fixture);
        fs::remove_file(scenario).unwrap();
    }
    fs::remove_dir_all(root).unwrap();
}
