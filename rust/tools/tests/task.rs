#![forbid(unsafe_code)]
use loom_tools::{Value, agent::task::command, json, protocol::Fields};
use std::{fs, path::PathBuf};

const ROWS: &str = "VStack(spacing: 7) {\n    Rect().width(40).height(20).id(\"a\")\n    Rect().width(40).height(20)\n}\n";
const LIMITS: &str = r#"{"cpuMs":1e9,"firstFrameMs":1e9,"frameMs":1e9,"hitches":1000,"memoryMB":1e9,"prepareMs":1e9}"#;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("loom-task-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, text: &str) -> &Self {
        fs::write(self.0.join(name), text).unwrap();
        self
    }
    fn page(&self, name: &str, text: &str) -> &Self {
        self.write(&format!("{name}.loom"), text)
            .write(&format!("{name}.budget.json"), LIMITS)
    }
    fn run(&self, name: &str, args: &[&str]) -> Result<(String, bool), String> {
        let path = self.0.join(name).to_string_lossy().into_owned();
        let rest = args.iter().map(|s| s.to_string());
        command(&std::iter::once(path).chain(rest).collect::<Vec<_>>())
    }
    fn report(&self, name: &str, args: &[&str]) -> (Value, bool) {
        let (text, ok) = self.run(name, args).unwrap();
        (json::parse(&text).unwrap(), ok)
    }
    fn error(&self, name: &str, args: &[&str]) -> String {
        let (report, ok) = self.report(name, args);
        assert!(!ok);
        report.string("error").unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn step(report: &Value, index: usize) -> &Value {
    &report.field("transcript").as_list().unwrap()[index]
}

#[test]
fn takes_the_nearest_gap_and_shows_the_change() {
    let folder = Folder::new("accept");
    folder.page("rows", ROWS);
    let (text, ok) = folder.run("rows.loom", &["fix spacing", "3"]).unwrap();
    assert!(ok);
    assert_eq!(
        text,
        concat!(
            r#"{"before":2,"diff":"--- a\/rows.loom\n+++ b\/rows.loom\n@@ -1,4 +1,4 @@\n-VStack(spacing: 7) {\n+VStack(spacing: 6) {\n"#,
            r#"     Rect().width(40).height(20).id(\"a\")\n     Rect().width(40).height(20)\n }\n","installed":false,"ok":true,"remaining":0,"#,
            r#""rule":"spacing","stop":"success","tokens":191,"transcript":[{"before":2,"decision":"accept","edits":[{"element":"@1:1","op":"set","#,
            r#""parameter":"spacing","value":"6"}],"passed":true,"remaining":0,"step":1,"tests":0}]}"#
        )
    );
    assert_eq!(
        fs::read_to_string(folder.0.join("rows.loom")).unwrap(),
        ROWS
    );
    let (report, ok) = folder.report("rows.loom", &["spacing", "3", "--element", "a"]);
    assert!(ok);
    assert_eq!(report.string("stop"), Some("satisfied"));
}

#[test]
fn stages_one_gap_after_the_other_until_the_attempts_are_used() {
    let folder = Folder::new("stage");
    folder.page(
        "two",
        &format!("HStack(spacing: 13) {{\n{ROWS}    Rect().width(9).height(9)\n}}\n"),
    );
    let (report, ok) = folder.report("two.loom", &["spacing", "1"]);
    assert!(!ok);
    assert_eq!(report.string("stop"), Some("budget"));
    assert_eq!(report.integer("before"), Some(4));
    assert_eq!(report.integer("remaining"), Some(2));
    assert_eq!(step(&report, 0).string("decision"), Some("stage"));
    let (report, ok) = folder.report("two.loom", &["spacing", "2"]);
    assert!(ok);
    assert_eq!(step(&report, 1).string("decision"), Some("accept"));
}

#[test]
fn own_variants_come_first_and_every_failure_is_named() {
    let folder = Folder::new("variants");
    folder.page("rows", ROWS);
    let edit = |element: &str, value: &str| {
        format!(
            r#"{{"edits":[{{"op":"set","element":"{element}","parameter":"spacing","value":"{value}"}}]}}"#
        )
    };
    let group = format!(
        "[{},{},{}]",
        edit("none", "8"),
        edit("@1:1", "gap"),
        edit("@1:1", "9")
    );
    let (report, ok) = folder.report("rows.loom", &["spacing", "4", "--variants", &group]);
    assert!(ok);
    let failure = |i: usize| step(&report, i).string("failure").unwrap();
    assert!(failure(0).starts_with("1:1: "), "{}", failure(0));
    assert_eq!(
        failure(1),
        r#"[["column": 17, "line": 1, "message": "unknown name gap", "text": "VStack(spacing: gap) {"]]"#
    );
    assert_eq!(failure(2), "No improvement");
    assert_eq!(step(&report, 3).string("decision"), Some("accept"));
}

#[test]
fn a_failing_test_of_the_page_stops_an_edit() {
    let folder = Folder::new("tests");
    folder.page("rows", ROWS).write(
        "rows.test.loom",
        "test \"gap\" { expect(element(\"a\").frame.y == 1) }\ntest \"shown\" { expect(element(\"a\").visible) }\n",
    );
    let (report, ok) = folder.report("rows.loom", &["spacing", "3"]);
    assert!(!ok);
    assert_eq!(report.string("stop"), Some("noProgress"));
    let first = step(&report, 0);
    assert_eq!(first.integer("tests"), Some(2));
    assert_eq!(first.field("passed"), &Value::Bool(false));
    let failures = first.field("failures").as_list().unwrap();
    assert_eq!(failures.len(), 1);
    assert!(
        failures[0]
            .as_str()
            .unwrap()
            .starts_with("gap: expectation failed: ")
    );
}

#[test]
fn refuses_wrong_requests() {
    let folder = Folder::new("refused");
    folder
        .page("rows", ROWS)
        .page("broken", "VStack(spacing: gap) {}\n")
        .page("secret", &format!("meta sensitive = true\n{ROWS}"))
        .page("a b", ROWS);
    let limits = "Use 1–12 attempts and 256–64000 tokens";
    for (name, args, message) in [
        ("rows.loom", &["spacing", "0"][..], limits),
        ("rows.loom", &["spacing", "2", "--tokens", "255"], limits),
        (
            "rows.loom",
            &["spacing", "1000001"],
            "budget must be a whole number",
        ),
        ("rows.loom", &["", "2"], "missing goal"),
        (
            "a b.loom",
            &["spacing", "2"],
            "unknown screen a b; see loom_list_screens",
        ),
        (
            "rows.budget.json",
            &["spacing", "2"],
            "Save any draft first and select a screen with source",
        ),
        (
            "secret.loom",
            &["spacing", "2"],
            "secret is a sensitive screen and can't be changed",
        ),
        ("broken.loom", &["spacing", "2"], "1:17: unknown name gap"),
        (
            "rows.loom",
            &["spacing", "2", "--variants", "[{}]"],
            "Each variant needs structural edits",
        ),
    ] {
        assert_eq!(folder.error(name, args), message);
    }
    assert!(
        folder
            .error("rows.loom", &["spacing and overlap", "2"])
            .starts_with("Choose one measurable goal: alignment, clipping, ")
    );
    let failed = |args: &[&str]| folder.run("rows.loom", args).unwrap_err();
    assert_eq!(failed(&["spacing", "x"]), "Expected numeric budgets");
    assert_eq!(
        failed(&["spacing"]),
        "wrong number of arguments for loomc task. Run loomc help."
    );
    assert_eq!(
        failed(&["spacing", "2", "--variants", r#"[{"edits":[{"op":1}]}]"#]),
        "DecodingError.typeMismatch: Expected value of type String. Path: [0].edits[0].op. Debug description: Expected to decode String but found number instead."
    );
    let broken = failed(&["spacing", "2", "--variants", "[\n 1 2]"]);
    assert!(
        broken.contains("Unexpected character '2' in array around line 2, column 4."),
        "{broken}"
    );
}

#[test]
fn stops_when_the_tokens_are_used() {
    let folder = Folder::new("tokens");
    folder.page("rows", ROWS);
    let long = "spacing ".repeat(100);
    let (report, ok) = folder.report("rows.loom", &[&long, "2", "--tokens", "256"]);
    assert!(!ok);
    assert_eq!(report.string("stop"), Some("tokens"));
    assert_eq!(report.integer("tokens"), Some(256));
    assert_eq!(report.integer("before"), Some(0));
}

#[test]
fn the_other_rules_find_what_they_measure() {
    let folder = Folder::new("rules");
    folder.page(
        "page",
        concat!(
            "VStack(spacing: 0, alignment: .leading) {\n",
            "    Text(\"Pale\").foreground(\"#EEEEEE\").id(\"pale\")\n",
            "    Button(\"x\") { emit(\"x\") }.width(10).height(10).id(\"x\")\n",
            "    Rect().width(900).height(20).id(\"wide\")\n",
            "    Rect().width(30).height(30).scale(20).id(\"large\")\n",
            "    Rect().width(30).height(30).offset(x: 390).id(\"moved\")\n",
            "    Text(\"A line that is cut\").lineLimit(1).width(40).id(\"cut\")\n",
            "}\n"
        ),
    );
    for (goal, element) in [
        ("contrast", "pale"),
        ("target size", "x"),
        ("overflow", "wide"),
        ("overflow", "large"),
        ("overflow", "moved"),
        ("truncation", "cut"),
    ] {
        let (report, _) = folder.report("page.loom", &[goal, "1", "--element", element]);
        assert!(report.integer("before") >= Some(1), "{goal}: {report:?}");
    }
}

#[test]
fn a_long_list_shows_only_its_nearest_rows() {
    let folder = Folder::new("lazy");
    folder.page(
        "lazy",
        concat!(
            "ScrollView {\n    List(spacing: 3) {\n",
            "        for i in range(200) key i { HStack(spacing: 6) { Rect().width(9).height(39) }.frame(height: 39).id(\"row-\\(i)\") }\n",
            "    }\n}.fillWidth().fillHeight().id(\"scroll\")\n"
        ),
    );
    let (report, _) = folder.report("lazy.loom", &["clip", "4"]);
    assert_eq!(report.integer("before"), Some(22));
}
