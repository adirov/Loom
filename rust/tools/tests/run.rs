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
"buy-checked":{"actions":[{"expectCall":"shop.price"},{"expectCall":"shop.stock"},{"tap":"buy"},
{"advance":10},{"expectCall":"shop.buy"},{"expectEvent":"outer"},{"expectCall":"shop.buy"}]},
"load-checked":{"actions":[{"type":["field","hidden"]},{"tap":"load"},{"advance":20},{"expectCall":"shop.load"}]},
"absent":{"actions":[{"expectCall":"shop.buy"}]},
"twice":{"actions":[{"tap":"buy"},{"expectCall":"shop.stock"}]},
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
        let reported = journal_path_before_write(&output);
        let text = run(scenario).unwrap();
        let expected = [&OPENING[..], &expected[..]].concat();
        let count = expected.len();
        assert_eq!(lines(&output), expected, "{scenario}");
        assert_eq!(
            text,
            format!("Recorded {count} entries in {}", reported.display())
        );
        if matches!(scenario, "buy" | "load") {
            run(&format!("{scenario}-checked")).unwrap();
            assert_eq!(lines(&output), expected, "{scenario}-checked");
        }
    }
    for (scenario, message) in [
        ("absent", "expectCall shop.buy: expected 1, got 0"),
        ("twice", "expectCall shop.stock: expected 1, got 2"),
    ] {
        assert_eq!(run(scenario).unwrap_err(), message);
        assert_eq!(lines(&output).last().unwrap(), &format!("error {message}"));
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

fn journal_path_before_write(path: &Path) -> std::path::PathBuf {
    if cfg!(target_os = "macos")
        && let Ok(tail) = path.strip_prefix("/private")
        && let Ok(destination) = path.canonicalize()
    {
        let alias = Path::new("/").join(tail);
        if alias.canonicalize().is_ok_and(|p| p == destination) {
            return alias;
        }
    }
    path.to_owned()
}

#[cfg(unix)]
#[test]
fn run_reports_the_journal_path_before_each_write() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("loom-run-path-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("actual")).unwrap();
    std::os::unix::fs::symlink("actual", root.join("linked dir")).unwrap();
    let page = root.join("page.loom");
    fs::write(&page, "Spacer()").unwrap();
    for (requested, output, json_output) in [
        ("actual/../actual/plain.json", "actual/plain.json", false),
        ("linked dir/out.json", "linked dir/out.json", true),
    ] {
        let mut args = vec![
            page.to_str().unwrap().to_owned(),
            "--journal".into(),
            root.join(requested).to_str().unwrap().to_owned(),
        ];
        if json_output {
            args.push("--json".into());
        }
        let output = root.join(output);
        for written in [false, true] {
            assert_eq!(output.exists(), written);
            let expected = journal_path_before_write(&output);
            let text = command(&args, Fonts::Fixed).unwrap();
            if json_output {
                let result = json::parse(&text).unwrap();
                assert_eq!(result.string("journal"), expected.to_str());
                assert_eq!(result.integer("entries"), Some(0));
            } else {
                assert_eq!(
                    text,
                    format!("Recorded 0 entries in {}", expected.display())
                );
            }
            assert!(lines(&output).is_empty());
        }
    }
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

#[test]
fn run_keeps_direct_and_transitive_modules_when_writing_a_journal() {
    let root = std::env::temp_dir().join(format!("loom-run-modules-{}", std::process::id()));
    fs::create_dir_all(root.join("parts")).unwrap();
    let page = root.join("page.loom");
    let direct = root.join("parts/caption.loom");
    let nested = root.join("parts/common.loom");
    let page_text = "import caption from \"./parts/caption.loom\"\nText(caption.message())\n";
    let direct_text = "import common from \"./common.loom\"\nfunc message() = common.suffix()\n";
    let nested_text = "func suffix() = \"Hello\"\n";
    fs::write(&page, page_text).unwrap();
    fs::write(&direct, direct_text).unwrap();
    fs::write(&nested, nested_text).unwrap();
    let run = |journal: &Path, scenario: Option<&str>| {
        let mut args = vec![
            page.to_str().unwrap().to_owned(),
            "--journal".into(),
            journal.to_str().unwrap().to_owned(),
        ];
        if let Some(name) = scenario {
            args.extend(["--scenario".into(), name.into()]);
        }
        command(&args, Fonts::Fixed)
    };
    let refused = |file: &Path, scenario| {
        assert_eq!(
            run(file, scenario).unwrap_err(),
            "the journal path would overwrite an input file"
        );
    };
    let journal = root.join("journal.json");
    run(&journal, None).unwrap();
    assert!(json::parse(&fs::read_to_string(&journal).unwrap()).is_some());

    // Unrelated existing output in the source directory remains writable.
    let other = root.join("other.loom");
    fs::write(&other, "Text(\"unrelated\")\n").unwrap();
    run(&other, None).unwrap();
    assert!(json::parse(&fs::read_to_string(&other).unwrap()).is_some());

    for module in [&direct, &nested, &root.join("parts/../parts/common.loom")] {
        refused(module, None);
        refused(module, Some("missing"));
        assert_eq!(fs::read_to_string(&direct).unwrap(), direct_text);
        assert_eq!(fs::read_to_string(&nested).unwrap(), nested_text);
    }

    // Even when decoding or compiling the imported module fails, it was
    // resolved by the compiler and is not a journal destination.
    for contents in [b"func suffix(\n".as_slice(), b"\xff"] {
        fs::write(&nested, contents).unwrap();
        refused(&nested, None);
        assert_eq!(fs::read(&nested).unwrap(), contents);
        assert!(run(&journal, None).is_err());
        assert!(
            json::parse(&fs::read_to_string(&journal).unwrap())
                .unwrap()
                .field("entries")
                .as_list()
                .unwrap()
                .iter()
                .any(|entry| entry.string("kind") == Some("error"))
        );
    }
    fs::write(&nested, nested_text).unwrap();
    assert!(run(&journal, Some("missing")).is_err());
    assert_eq!(fs::read_to_string(&nested).unwrap(), nested_text);

    // Replacing a different hard link with an atomically renamed journal
    // leaves the directory entry of the actual imported module untouched.
    let hard = root.join("hard.json");
    if fs::hard_link(&nested, &hard).is_ok() {
        run(&hard, None).unwrap();
        assert_eq!(fs::read_to_string(&nested).unwrap(), nested_text);
        assert!(json::parse(&fs::read_to_string(&hard).unwrap()).is_some());
    }

    #[cfg(unix)]
    {
        let alias = root.join("alias.json");
        std::os::unix::fs::symlink(&nested, &alias).unwrap();
        refused(&alias, None);
        assert!(alias.is_symlink());
        assert_eq!(fs::read_to_string(&nested).unwrap(), nested_text);
    }
    assert_eq!(fs::read_to_string(&page).unwrap(), page_text);
    assert_eq!(fs::read_to_string(&direct).unwrap(), direct_text);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn run_loads_sidecar_libraries_json() {
    let root =
        std::env::temp_dir().join(format!("loom-run-sidecar-libraries-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = |name: &str| root.join(name).to_str().unwrap().to_owned();
    for (name, text) in [
        ("page.loom", PAGE),
        ("page.libraries.json", LIBRARY),
        ("page.mock.json", MOCK),
    ] {
        fs::write(file(name), text).unwrap();
    }
    let output = root.join("journal.json");
    let args = [
        file("page.loom"),
        "--scenario".into(),
        "buy".into(),
        "--journal".into(),
        file("journal.json"),
    ];
    let text = command(&args, Fonts::Fixed).unwrap();
    let expected = [
        &OPENING[..],
        &[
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
    ]
    .concat();
    assert_eq!(lines(&output), expected);
    assert_eq!(
        text,
        format!("Recorded {} entries in {}", expected.len(), output.display())
    );

    let refused = command(
        &[
            file("page.loom"),
            "--journal".into(),
            file("page.libraries.json"),
        ],
        Fonts::Fixed,
    )
    .unwrap_err();
    assert_eq!(refused, "the journal path would overwrite an input file");
    assert_eq!(
        fs::read_to_string(file("page.libraries.json")).unwrap(),
        LIBRARY
    );
    fs::remove_dir_all(root).unwrap();
}
