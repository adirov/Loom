#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    docs::quote,
    json,
    lsp::{navigation, server::Server},
    protocol::Fields,
};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

fn value(s: &str) -> Value {
    json::read(s.as_bytes(), 200000, 48, false).unwrap()
}
struct Client(Server);
impl Client {
    fn new() -> Self {
        let mut c = Self(Server::default());
        c.ask("initialize", "{}");
        c
    }
    fn ask(&mut self, m: &str, p: &str) -> Value {
        self.0
            .handle(
                Ok(value(&format!(
                    r#"{{"id":1,"method":{},"params":{p}}}"#,
                    quote(m)
                ))),
                false,
            )
            .unwrap()
    }
    fn tell(&mut self, m: &str, p: &str) {
        assert!(
            self.0
                .handle(
                    Ok(value(&format!(r#"{{"method":{},"params":{p}}}"#, quote(m)))),
                    false
                )
                .is_none()
        )
    }
    fn open(&mut self, u: &str, s: &str) {
        self.tell(
            "textDocument/didOpen",
            &format!(
                r#"{{"textDocument":{{"uri":{},"text":{},"version":1}}}}"#,
                quote(u),
                quote(s)
            ),
        )
    }
    fn change(&mut self, u: &str, edit: &str) {
        self.tell(
            "textDocument/didChange",
            &format!(
                r#"{{"textDocument":{{"uri":{},"version":2}},"contentChanges":[{edit}]}}"#,
                quote(u)
            ),
        )
    }
    fn issues(&mut self) -> BTreeMap<String, Vec<Value>> {
        let mut out = BTreeMap::new();
        while self.0.has_work() {
            if let Some(v) = self.0.work() {
                let p = v.field("params");
                out.insert(
                    p.string("uri").unwrap().into(),
                    p.field("diagnostics").as_list().unwrap().to_vec(),
                );
            }
        }
        out
    }
}
struct Folder(PathBuf);
impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir()
            .join(format!(
                "loom-tools-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
            .join("Loom");
        fs::create_dir_all(&dir).unwrap();
        for &(name, source) in files {
            fs::write(dir.join(name), source).unwrap()
        }
        Self(dir.canonicalize().unwrap())
    }
    fn uri(&self, name: &str) -> String {
        navigation::uri(&self.0.join(name))
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}
fn span(v: &Value) -> [i64; 4] {
    let a = v.field("start");
    let b = v.field("end");
    [
        a.integer("line").unwrap(),
        a.integer("character").unwrap(),
        b.integer("line").unwrap(),
        b.integer("character").unwrap(),
    ]
}
fn at(u: &str, row: i64, col: i64) -> String {
    position(u, row, col, true)
}
fn position(u: &str, row: i64, col: i64, include: bool) -> String {
    format!(
        r#"{{"textDocument":{{"uri":{}}},"position":{{"line":{row},"character":{col}}},"context":{{"includeDeclaration":{include}}}}}"#,
        quote(u)
    )
}

#[test]
fn mistakes_are_reported_while_typing_and_go_away() {
    let mut c = Client::new();
    let u = "untitled:a";
    c.open(u, "Text(\"🙂\"); Txt(\"a\")");
    let first = &c.issues()[u][0];
    assert_eq!(span(first.field("range")), [0, 12, 0, 15]);
    assert_eq!(first.integer("severity"), Some(1));
    c.change(u,r#"{"range":{"start":{"line":0,"character":12},"end":{"line":0,"character":15}},"text":"Text"}"#);
    assert!(c.issues()[u].is_empty());
    c.change(u, r#"{"text":"Text("}"#);
    assert_eq!(c.issues()[u].len(), 1);
    c.tell(
        "textDocument/didClose",
        r#"{"textDocument":{"uri":"untitled:a"}}"#,
    );
    assert!(c.issues()[u].is_empty());
}
fn hover_signature(reply: &Value) -> &str {
    reply
        .field("result")
        .field("contents")
        .string("value")
        .unwrap()
        .lines()
        .nth(1)
        .unwrap()
}

#[test]
fn hover_matches_equivalent_document_names_at_the_original_range() {
    for (name, usage, end) in [
        ("café", "cafe\u{301}", 19),
        ("cafe\u{301}", "café", 18),
        ("Чай", "Чаи\u{306}", 18),
        ("모자", "모자", 18),
    ] {
        let mut c = Client::new();
        let u = "untitled:tooltip";
        c.open(
            u,
            &format!("state {name} = 1\nstate cafe = 2\n/* 🙂 */ Text({usage} + cafe)"),
        );
        let hover = c.ask("textDocument/hover", &at(u, 2, 15));
        assert_eq!(hover_signature(&hover), format!("state {name}"));
        assert_eq!(span(hover.field("result").field("range")), [2, 14, 2, end]);
        let plain = c.ask("textDocument/hover", &at(u, 2, end + 4));
        assert_eq!(hover_signature(&plain), "state cafe");
    }
}

#[test]
fn hover_keeps_supplementary_letters_in_names_but_stops_at_emoji() {
    let u = "untitled:supplementary";
    for name in ["𠮷title", "ti𠮷tle", "title𠮷", "𠮷"] {
        let mut c = Client::new();
        c.open(
            u,
            &format!("state {name} = 1\r\nstate title = 2\r\nText({name})"),
        );
        assert!(c.issues()[u].is_empty());
        let width = name.encode_utf16().count() as i64;
        for col in 5..5 + width {
            let request = at(u, 2, col);
            let definition = c.ask("textDocument/definition", &request);
            assert_eq!(
                span(definition.field("result").field("range")),
                [0, 6, 0, 6 + width]
            );
            let hover = c.ask("textDocument/hover", &request);
            assert_eq!(hover_signature(&hover), format!("state {name}"));
            assert_eq!(
                span(hover.field("result").field("range")),
                [2, 5, 2, 5 + width]
            );
        }
    }
    let mut c = Client::new();
    c.open(u, "state title = 1\r\nText(🙂title🙂)");
    let hover = c.ask("textDocument/hover", &at(u, 1, 8));
    assert_eq!(hover_signature(&hover), "state title");
    assert_eq!(span(hover.field("result").field("range")), [1, 7, 1, 12]);
}

#[test]
fn hover_resolves_document_declarations_and_shadowing() {
    for (source, expected) in [
        (
            "component Café() { Text(\"Hi\") }\n|Cafe\u{301}|()",
            "Café()",
        ),
        (
            "func café(n) = n * 2\nText(str(|cafe\u{301}|(1)))",
            "func café(n)",
        ),
        (
            "state n = 0\non café { n = 1 }\nText(\"Hi\").onTap { |cafe\u{301}|() }",
            "on café()",
        ),
        (
            "state cafe\u{301} = 1\ncomponent Row(café) {\nText(|cafe\u{301}|)\n}\nRow(café: \"Hi\")",
            "let café",
        ),
        (
            "component Row(café) { Text(café) }\nRow(|cafe\u{301}|: \"Hi\")",
            "café",
        ),
        (
            "type Café { food: String }\nstate x: |Cafe\u{301}| = { food: \"Hi\" }\nText(x.food)",
            "type Cafe\u{301} { food: String }",
        ),
        (
            "enum Café { small, large }\nstate x: |Cafe\u{301}| = .small\nText(\"Hi\")",
            "enum Cafe\u{301} { small, large }",
        ),
    ] {
        let mut c = Client::new();
        let u = "untitled:tooltip";
        let (before, rest) = source.split_once('|').unwrap();
        let (usage, after) = rest.split_once('|').unwrap();
        c.open(u, &format!("{before}{usage}{after}"));
        let row = before.matches('\n').count() as i64;
        let col = before.rsplit('\n').next().unwrap().encode_utf16().count() as i64;
        let end = col + usage.encode_utf16().count() as i64;
        let hover = c.ask("textDocument/hover", &at(u, row, col + 1));
        assert_eq!(
            span(hover.field("result").field("range")),
            [row, col, row, end]
        );
        assert_eq!(hover_signature(&hover), expected, "{source}");
    }
}

#[test]
fn canonical_names_keep_their_original_utf16_ranges() {
    for (name, usage, end, last) in [
        ("café", "cafe\u{301}", 10, 19),
        ("cafe\u{301}", "café", 11, 18),
    ] {
        let mut c = Client::new();
        let u = "untitled:accent";
        c.open(
            u,
            &format!("state {name} = 1\nstate cafe = 2\n/* 🙂 */ Text({usage} + cafe)"),
        );
        let definition = c.ask("textDocument/definition", &at(u, 2, 16));
        assert_eq!(
            span(definition.field("result").field("range")),
            [0, 6, 0, end]
        );
        let found = c.ask("textDocument/references", &at(u, 0, 7));
        let ranges: Vec<_> = found
            .field("result")
            .as_list()
            .unwrap()
            .iter()
            .map(|v| span(v.field("range")))
            .collect();
        assert_eq!(ranges, [[0, 6, 0, end], [2, 14, 2, last]]);
        let other = c.ask("textDocument/definition", &at(u, 2, last + 4));
        assert_eq!(span(other.field("result").field("range")), [1, 6, 1, 10]);
        let outline = c.ask("textDocument/documentSymbol", &at(u, 0, 0));
        assert_eq!(
            outline.field("result").as_list().unwrap()[0].string("name"),
            Some(name)
        );
    }
}

#[test]
fn canonical_names_cross_open_and_unopened_imports() {
    for (name, usage, end, len) in [
        ("Café", "Cafe\u{301}", 14, 5),
        ("Cafe\u{301}", "Café", 15, 4),
        ("Kite", "Kite", 14, 4),
        ("Kite", "Kite", 14, 4),
        ("Чай", "Чаи\u{306}", 13, 4),
        ("모자", "모자", 12, 4),
    ] {
        let parts = format!("component {name}() {{ Text(\"Hi\") }}");
        let source = format!("import \"./parts.loom\"\n{usage}()");
        let root = Folder::new(&[
            ("parts.loom", &parts),
            ("use.loom", &source),
            ("other.loom", &format!("{parts}\n{name}()")),
        ]);
        let mut c = Client::new();
        let module = root.uri("parts.loom");
        let open = root.uri("open.loom");
        let direct = root.uri("use.loom");
        c.open(&module, &parts);
        c.open(
            &open,
            &format!("import thé from \"./parts.loom\"\nthe\u{301}.{usage}()"),
        );
        let definition = c.ask("textDocument/definition", &at(&open, 1, 6));
        assert_eq!(
            definition.field("result").string("uri"),
            Some(module.as_str())
        );
        let found = c.ask("textDocument/references", &at(&module, 0, 11));
        let uses: Vec<_> = found
            .field("result")
            .as_list()
            .unwrap()
            .iter()
            .map(|v| (v.string("uri").unwrap(), span(v.field("range"))))
            .collect();
        assert_eq!(
            uses,
            [
                (module.as_str(), [0, 10, 0, end]),
                (open.as_str(), [1, 5, 1, 5 + len]),
                (direct.as_str(), [1, 0, 1, len]),
            ]
        );
        c.open(&direct, &source);
        for (uri, prefix, start) in [(&direct, "", 0), (&open, "the\u{301}.", 5)] {
            let signature = format!("{prefix}{name}()");
            let hover = c.ask("textDocument/hover", &at(uri, 1, start + 1));
            assert_eq!(hover_signature(&hover), signature);
            assert_eq!(
                span(hover.field("result").field("range")),
                [1, start, 1, start + len]
            );
            let help = c.ask("textDocument/signatureHelp", &at(uri, 1, start + len + 1));
            let signatures = help.field("result").field("signatures").as_list().unwrap();
            assert_eq!(signatures[0].string("label"), Some(signature.as_str()));
        }
    }
}

#[test]
fn diagnostics_use_the_same_text_as_the_imported_module() {
    for prefix in ["", "\u{feff}"] {
        let source = format!("{prefix}component Tile() {{ Text(missing) }}");
        let root = Folder::new(&[("parts.loom", &source)]);
        let parts = root.uri("parts.loom");
        let mut c = Client::new();
        c.open(&root.uri("main.loom"), "import \"./parts.loom\"\nTile()");
        let issues = c.issues();
        assert_eq!(
            issues[&parts][0].string("message"),
            Some("unknown name missing")
        );
        assert_eq!(span(issues[&parts][0].field("range")), [0, 24, 0, 31]);
        c.open(&parts, "component Tile() {\n    Text(unsaved)\n}");
        assert_eq!(span(c.issues()[&parts][0].field("range")), [1, 9, 1, 16]);
    }
}

#[test]
fn saving_an_incomplete_page_keeps_only_current_module_errors() {
    let bad = "component Tile() { Text(missing) }";
    let root = Folder::new(&[("parts.loom", bad)]);
    let parts = root.uri("parts.loom");
    let page = root.uri("page.loom");
    let mut c = Client::new();
    c.open(&page, "import \"./parts.loom\"\nTile()");
    let issue = &c.issues()[&parts][0];
    assert_eq!(issue.string("message"), Some("unknown name missing"));
    c.change(&page, r#"{"text":"import \"./parts.loom\"\nTile("}"#);
    c.tell("textDocument/didSave", &at(&page, 0, 0));
    assert_eq!(&c.issues()[&parts][0], issue);

    fs::write(
        root.0.join("parts.loom"),
        "component Tile() { Text(\"fixed\") }",
    )
    .unwrap();
    c.tell("textDocument/didSave", &at(&page, 0, 0));
    let issues = c.issues();
    assert!(!issues[&page].is_empty());
    assert!(issues[&parts].is_empty());
}

#[test]
fn editing_a_module_excludes_stale_diagnostics_from_its_importers() {
    let bad = "component Tile() { Text(missing) }";
    let root = Folder::new(&[("parts.loom", bad)]);
    let parts = root.uri("parts.loom");
    let mut c = Client::new();
    c.open(&parts, bad);
    for name in ["one.loom", "two.loom"] {
        c.open(&root.uri(name), "import \"./parts.loom\"\nTile()");
    }
    assert_eq!(
        c.issues()[&parts][0].string("message"),
        Some("unknown name missing")
    );

    c.change(&parts, r#"{"text":"component Tile() { Text(\"ok\") }"}"#);
    let mut published = false;
    while c.0.has_work() {
        if let Some(message) = c.0.work() {
            let params = message.field("params");
            if params.string("uri") == Some(parts.as_str()) {
                assert_eq!(params.integer("version"), Some(2));
                assert!(params.field("diagnostics").as_list().unwrap().is_empty());
                published = true;
            }
        }
    }
    assert!(published);
}

fn local_references(c: &mut Client, uri: &str, row: i64, col: i64, include: bool) -> Vec<[i64; 4]> {
    let request = position(uri, row, col, include);
    let response = c.ask("textDocument/references", &request);
    response
        .field("result")
        .as_list()
        .unwrap()
        .iter()
        .map(|r| {
            assert_eq!(r.string("uri"), Some(uri));
            span(r.field("range"))
        })
        .collect()
}

#[test]
fn event_literals_lead_to_the_local_handler_and_back() {
    let mut c = Client::new();
    let page = "untitled:events";
    c.open(
        page,
        r#"state café = "idle"
on café(café) { emit("done", café) }
on load { let café = "🙂"; emit("café", café) }
Text(café).onTap { send /* note */ (
    "café", "ok") }
on reopen { send("""
café""", "ready") }"#,
    );
    assert!(c.issues()[page].is_empty());
    let all = [[1, 3, 1, 7], [2, 33, 2, 37], [4, 5, 4, 9], [6, 0, 6, 4]];
    for (row, col) in [(1, 4), (2, 34), (4, 6), (6, 2)] {
        let reply = c.ask("textDocument/definition", &at(page, row, col));
        assert_eq!(span(reply.field("result").field("range")), all[0]);
        assert_eq!(local_references(&mut c, page, row, col, true), all);
        assert_eq!(local_references(&mut c, page, row, col, false), all[1..]);
    }
    for (row, col, start) in [(1, 30, 8), (2, 41, 14), (3, 6, 6)] {
        let reply = c.ask("textDocument/definition", &at(page, row, col));
        assert_eq!(span(reply.field("result").field("range"))[1], start);
    }
}

#[test]
fn event_navigation_distinguishes_actions_from_labels_and_return_values() {
    let mut c = Client::new();
    let page = "untitled:actions";
    c.open(
        page,
        r#"on save {}
component emit(label) { Text(label) }
Button() { emit("save") }.onTap {}
Button("Save") { emit("save") }
func go() -> number { emit("save"); return 5 }
func send(v) = v
func label() { let a = 5; send("save") }
func title() { return
    send("save") }
Text(label())
Text(title())"#,
    );
    assert!(c.issues()[page].is_empty());
    assert_eq!(
        local_references(&mut c, page, 0, 4, false),
        [[3, 23, 3, 27], [4, 28, 4, 32]]
    );
    for (row, col, declaration) in [(2, 12, 1), (6, 27, 5), (8, 5, 5)] {
        let reply = c.ask("textDocument/definition", &at(page, row, col));
        assert_eq!(span(reply.field("result").field("range"))[0], declaration);
    }
}

#[test]
fn a_module_component_slot_is_not_an_action_block() {
    let root = Folder::new(&[("ui.loom", "component Panel() { slot body }")]);
    let page = root.uri("page.loom");
    let mut c = Client::new();
    c.open(
        &page,
        r#"import ui from "./ui.loom"
on save {}
component emit(label) { Text(label) }
ui.Panel { slot body { emit("save") } }"#,
    );
    assert!(c.issues()[&page].is_empty());
    assert!(local_references(&mut c, &page, 1, 4, false).is_empty());
}

#[test]
fn ordinary_strings_and_host_events_are_not_handler_references() {
    let root = Folder::new(&[("foo.loom", "func send(v) = v")]);
    let mut c = Client::new();
    let page = root.uri("page.loom");
    c.open(
        &page,
        r#"import foo from "./foo.loom"
state done = true
func send(v) = v
on save {}
Text("save")
Text(foo.send("save"))
Text(send("save"))
Text("x").onTap { emit("done", "save") }
component emit(label) { Text(label) }
VStack { emit("save") }"#,
    );
    assert!(c.issues()[&page].is_empty());
    for (row, col) in [(4, 7), (5, 16), (6, 12), (7, 25), (7, 33), (9, 16)] {
        let reply = c.ask("textDocument/definition", &at(&page, row, col));
        assert_eq!(reply.field("result"), &Value::Null);
    }
    assert!(local_references(&mut c, &page, 3, 4, false).is_empty());
}

#[test]
fn named_types_and_values_keep_separate_references() {
    let source = "type Item { count: int }\nfunc keep(Item: Item, other: [Item]) -> Item {\n    let x: Item = Item\n    return x\n}\nText(\"Hi\")";
    let mut c = Client::new();
    let uri = "untitled:named-type";
    c.open(uri, source);
    assert!(c.issues()[uri].is_empty());
    for (row, col) in [(1, 16), (1, 30), (1, 40), (2, 11)] {
        let reply = c.ask("textDocument/definition", &at(uri, row, col));
        assert_eq!(span(reply.field("result").field("range")), [0, 5, 0, 9]);
    }
    assert_eq!(
        local_references(&mut c, uri, 0, 5, false),
        [
            [1, 16, 1, 20],
            [1, 30, 1, 34],
            [1, 40, 1, 44],
            [2, 11, 2, 15]
        ]
    );
    assert_eq!(
        local_references(&mut c, uri, 2, 18, true),
        [[1, 10, 1, 14], [2, 18, 2, 22]]
    );
}

#[test]
fn named_types_can_come_from_an_import_despite_a_local_parameter() {
    let mode = "enum Mode { light, dark }";
    let function = "func Mode(x) = x";
    for (model, row) in [
        (format!("{mode}\n{function}"), 0),
        (format!("{function}\n{mode}"), 1),
    ] {
        let root = Folder::new(&[("model.loom", &model)]);
        let uri = root.uri("page.loom");
        let mut c = Client::new();
        c.open(
            &uri,
            "import \"./model.loom\"\nfunc keep(Mode: Mode) -> Mode = Mode\nText(Mode(\"Hi\"))",
        );
        assert!(c.issues()[&uri].is_empty());
        for (line, col, expected) in [(1, 25, row), (2, 6, 1 - row)] {
            let reply = c.ask("textDocument/definition", &at(&uri, line, col));
            let target = reply.field("result");
            assert_eq!(target.string("uri"), Some(root.uri("model.loom").as_str()));
            assert_eq!(span(target.field("range")), [expected, 5, expected, 9]);
        }
        assert_eq!(
            local_references(&mut c, &uri, 1, 10, false),
            [[1, 32, 1, 36]]
        );
    }
}

#[test]
fn a_state_and_a_field_type_can_share_a_name_in_either_order() {
    let item = "type Item { count: int }";
    let state = "state Item: Item = [count: 1]";
    for (first, second, row) in [(item, state, 0), (state, item, 1)] {
        let mut c = Client::new();
        let uri = "untitled:field";
        c.open(
            uri,
            &format!("{first}\n{second}\ntype Box {{ value: Item }}\nText(str(Item.count))"),
        );
        assert!(c.issues()[uri].is_empty());
        assert_eq!(
            local_references(&mut c, uri, row, 5, false),
            [[1 - row, 12, 1 - row, 16], [2, 18, 2, 22]]
        );
        assert_eq!(
            local_references(&mut c, uri, 1 - row, 6, false),
            [[3, 9, 3, 13]]
        );
    }
}

#[test]
fn an_imported_constant_is_not_its_type() {
    let root = Folder::new(&[(
        "model.loom",
        "type Item { count: int }\nlet Item: Item = [count: 1]",
    )]);
    let uri = root.uri("page.loom");
    let mut c = Client::new();
    c.open(&uri, "import \"./model.loom\"\nText(str(Item.count))");
    assert!(c.issues()[&uri].is_empty());
    let reply = c.ask("textDocument/definition", &at(&uri, 1, 10));
    assert_eq!(span(reply.field("result").field("range")), [1, 4, 1, 8]);
}

#[test]
fn an_unfinished_result_type_does_not_capture_the_next_call() {
    let mut c = Client::new();
    let uri = "untitled:incomplete";
    c.open(
        uri,
        "component Tile() { Text(\"Hi\") }\nfunc keep(x) ->\nTile()",
    );
    let reply = c.ask("textDocument/definition", &at(uri, 2, 1));
    assert_eq!(span(reply.field("result").field("range")), [0, 10, 0, 14]);
}

#[test]
fn a_wrapped_result_annotation_keeps_both_parameter_scopes() {
    let uri = "untitled:wrapped";
    let mut c = Client::new();
    c.open(
        uri,
        "type T { n: int }\nfunc keep<T>(T: T)\n    -> T = T\nText(str(keep(3)))",
    );
    assert!(c.issues()[uri].is_empty());
    assert_eq!(
        local_references(&mut c, uri, 1, 10, false),
        [[1, 16, 1, 17], [2, 7, 2, 8]]
    );
    assert_eq!(
        local_references(&mut c, uri, 1, 13, false),
        [[2, 11, 2, 12]]
    );
}

#[test]
fn generic_types_navigate_without_capturing_values_or_other_functions() {
    let source = "type T { count: int }\nfunc pick<T>(xs: [T]) -> T? {\n    let first: T? = xs.first()\n    return first\n}\nfunc other<T>(x: T) -> T = x\nfunc keep<T>(T: T) -> T = T\nstate outside: T = [count: 1]\nText(str(pick([1])))";
    let mut c = Client::new();
    let uri = "untitled:generic";
    c.open(uri, source);
    assert!(c.issues()[uri].is_empty());
    let definition = |c: &mut Client, row, col| {
        let reply = c.ask("textDocument/definition", &at(uri, row, col));
        assert_eq!(reply.field("result").string("uri"), Some(uri), "{row}:{col}: {reply:?}");
        span(reply.field("result").field("range"))
    };
    for (row, column) in [(1, 10), (1, 18), (1, 25), (2, 15)] {
        assert_eq!(definition(&mut c, row, column), [1, 10, 1, 11]);
    }
    assert_eq!(
        local_references(&mut c, uri, 1, 18, true),
        [[1, 10, 1, 11], [1, 18, 1, 19], [1, 25, 1, 26], [2, 15, 2, 16]]
    );
    assert_eq!(
        local_references(&mut c, uri, 1, 18, false),
        [[1, 18, 1, 19], [1, 25, 1, 26], [2, 15, 2, 16]]
    );
    assert_eq!(definition(&mut c, 5, 17), [5, 11, 5, 12]);
    assert_eq!(definition(&mut c, 6, 16), [6, 10, 6, 11]);
    assert_eq!(definition(&mut c, 6, 26), [6, 13, 6, 14]);
    assert_eq!(definition(&mut c, 7, 15), [0, 5, 0, 6]);
}

#[test]
fn multiple_generic_parameters_keep_nested_type_ranges_after_edits() {
    let source = "func group<A, B>(xs: [[A]], value: B) -> [[A]] = xs\nText(str(group([[1]], \"k\")))";
    let mut c = Client::new();
    let uri = "untitled:generic-pair";
    c.open(uri, source);
    assert!(c.issues()[uri].is_empty());
    assert_eq!(
        local_references(&mut c, uri, 0, 23, true),
        [[0, 11, 0, 12], [0, 23, 0, 24], [0, 43, 0, 44]]
    );
    assert_eq!(
        local_references(&mut c, uri, 0, 35, true),
        [[0, 14, 0, 15], [0, 35, 0, 36]]
    );
    c.change(uri, &format!(r#"{{"text":{}}}"#, quote(&format!("\n{source}"))));
    assert!(c.issues()[uri].is_empty());
    assert_eq!(
        local_references(&mut c, uri, 1, 23, false),
        [[1, 23, 1, 24], [1, 43, 1, 44]]
    );
}

#[test]
fn module_aliases_open_the_module_and_only_count_uses_in_the_importer() {
    let root = Folder::new(&[
        (
            "parts.loom",
            "component Tile() { Text(\"Tile\") }\nlet caption = \"Hello\"",
        ),
        ("other.loom", "let parts = \"Other\""),
        (
            "second.loom",
            "import parts from \"./parts.loom\"\nparts.Tile()",
        ),
    ]);
    let mut c = Client::new();
    let main = root.uri("one.loom");
    let parts = root.uri("parts.loom");
    c.open(&main, "import parts from \"./parts.loom\"\nimport \"./other.loom\"\nText(parts)\nparts.Tile()\nText(parts /* . */ .caption)");
    assert!(c.issues()[&main].is_empty());
    let uses = [[0, 7, 0, 12], [3, 0, 3, 5], [4, 5, 4, 10]];
    for (row, col) in [(0, 8), (3, 1), (4, 6)] {
        let reply = c.ask("textDocument/definition", &at(&main, row, col));
        assert_eq!(reply.field("result").string("uri"), Some(parts.as_str()));
        assert_eq!(span(reply.field("result").field("range")), [0; 4]);
        assert_eq!(local_references(&mut c, &main, row, col, true), uses);
        assert_eq!(local_references(&mut c, &main, row, col, false), uses[1..]);
    }
    let bare = c.ask("textDocument/definition", &at(&main, 2, 6));
    assert_eq!(
        bare.field("result").string("uri"),
        Some(root.uri("other.loom").as_str())
    );
    let tile = c.ask("textDocument/definition", &at(&main, 3, 7));
    assert_eq!(span(tile.field("result").field("range")), [0, 10, 0, 14]);
}

#[test]
fn a_value_shadows_the_module_for_fields_but_not_qualified_calls() {
    let root = Folder::new(&[(
        "parts.loom",
        "component Tile() { Text(\"Tile\") }\nlet caption = \"module\"\nfunc title() = \"title\"",
    )]);
    let mut c = Client::new();
    let main = root.uri("main.loom");
    c.open(&main, "import parts from \"./parts.loom\"\ncomponent Row(parts) {\nText(parts)\nText(parts.caption)\nparts.Tile()\nText(parts.title())\nparts.Tile\n}\nRow(parts: [\"caption\": \"local\"])\nText(parts.caption)");
    assert!(c.issues()[&main].is_empty());
    assert_eq!(
        local_references(&mut c, &main, 0, 8, false),
        [[4, 0, 4, 5], [5, 5, 5, 10], [6, 0, 6, 5], [9, 5, 9, 10]]
    );
    assert_eq!(
        local_references(&mut c, &main, 3, 6, true),
        [[1, 14, 1, 19], [2, 5, 2, 10], [3, 5, 3, 10]]
    );
    let import = r#"import parts from "./parts.loom""#;
    let function = r#"func parts() = "value""#;
    for (first, second) in [(import, function), (function, import)] {
        let source = format!("{first}\n{second}\nText(parts.caption)\nText(parts())");
        c.change(&main, &format!(r#"{{"text":{}}}"#, quote(&source)));
        assert!(c.issues()[&main].is_empty());
        assert_eq!(
            local_references(&mut c, &main, 2, 6, false),
            [[2, 5, 2, 10]]
        );
        assert_eq!(
            local_references(&mut c, &main, 3, 6, false),
            [[3, 5, 3, 10]]
        );
    }
}

#[test]
fn a_module_type_and_a_local_field_can_share_the_same_qualifier() {
    let root = Folder::new(&[(
        "parts.loom",
        "type Note { caption: string }\ncomponent Tile() { Text(\"tile\") }",
    )]);
    let mut c = Client::new();
    let main = root.uri("main.loom");
    c.open(
        &main,
        r#"import parts from "./parts.loom"
state parts = ["Tile": "local"]
let thing: parts.Note = ["caption": "hi"]
func title(parts) { return
parts.Tile }
Text(text: parts.Tile)
Text(title(parts))
parts.Tile parts.Tile
let things: [parts.Note] = [["caption": "item"]]"#,
    );
    assert!(c.issues()[&main].is_empty());
    assert_eq!(
        local_references(&mut c, &main, 0, 8, false),
        [[2, 11, 2, 16], [7, 0, 7, 5], [7, 11, 7, 16], [8, 13, 8, 18]]
    );
    assert_eq!(
        local_references(&mut c, &main, 3, 12, false),
        [[4, 0, 4, 5]]
    );
    assert_eq!(
        local_references(&mut c, &main, 1, 7, false),
        [[5, 11, 5, 16], [6, 11, 6, 16]]
    );
}

#[test]
fn alias_references_keep_each_spelling_and_utf16_range() {
    let root = Folder::new(&[("parts.loom", "component Tile() { Text(\"Tile\") }")]);
    let mut c = Client::new();
    let main = root.uri("main.loom");
    c.open(
        &main,
        "import thé from \"./parts.loom\"\r\n/* 🙂 */ the\u{301}.Tile()\nText(\"thé.Tile\")",
    );
    assert_eq!(
        local_references(&mut c, &main, 1, 10, true),
        [[0, 7, 0, 10], [1, 9, 1, 13]]
    );
}

#[test]
fn cross_file_definitions_references_and_open_module_changes() {
    let root = Folder::new(&[
        (
            "parts.loom",
            "component Tile(text) { Text(text) }\nlet caption = \"Inbox\"",
        ),
        (
            "one.loom",
            "import parts from \"./parts.loom\"\nparts.Tile(text: parts.caption)",
        ),
        ("two.loom", "import \"./parts.loom\"\nTile(text: \"b\")"),
        ("other.loom", "component Tile(a) { Text(a) }\nTile(a: 1)"),
    ]);
    let mut c = Client::new();
    let one = root.uri("one.loom");
    let parts = root.uri("parts.loom");
    c.0.environment.prelude =
        Some(loom_compiler::Prelude::parse("component Badge(text) { Text(text) }").unwrap());
    c.open(&one, &fs::read_to_string(root.0.join("one.loom")).unwrap());
    assert!(c.issues()[&one].is_empty());
    let req = at(&one, 1, 8);
    let result = c.ask("textDocument/definition", &req);
    assert_eq!(result.field("result").string("uri"), Some(parts.as_str()));
    assert_eq!(span(result.field("result").field("range")), [0, 10, 0, 14]);
    let result = c.ask("textDocument/references", &req);
    let refs = result.field("result").as_list().unwrap();
    assert_eq!(refs.len(), 3);
    let uris: std::collections::BTreeSet<_> = refs.iter().filter_map(|v| v.string("uri")).collect();
    assert_eq!(
        uris,
        [parts.as_str(), one.as_str(), root.uri("two.loom").as_str()]
            .into_iter()
            .collect()
    );
    c.open(
        &parts,
        "component Tile(text, more) { Text(text + more) }\nlet caption = \"Inbox\"",
    );
    assert!(c.issues()[&one][0].string("message").is_some());
    c.tell(
        "textDocument/didClose",
        &format!(r#"{{"textDocument":{{"uri":{}}}}}"#, quote(&parts)),
    );
    assert!(c.issues()[&one].is_empty());
    c.open("untitled:c", "Badge(text: \"a\")");
    assert_eq!(
        c.ask("textDocument/definition", &at("untitled:c", 0, 2))
            .field("result"),
        &Value::Null
    );
}

const HOST_VIEWS: &str = "component GlassTile(text) { Text(text) }";

fn with_prelude(source: &str) -> (Folder, Client) {
    let dir = Folder::new(&[("host views.loom", source)]);
    let host = loom_tools::lsp::server::Host {
        prelude: Some(source.into()),
        prelude_path: Some(dir.0.join("host views.loom")),
        ..Default::default()
    };
    let mut c = Client(Server::new(Default::default(), host));
    c.ask("initialize", "{}");
    (dir, c)
}

#[test]
fn navigation_and_editor_help_follow_the_open_prelude() {
    let (dir, mut c) = with_prelude(HOST_VIEWS);
    let prelude = dir.uri("host views.loom");
    let page = "untitled:page";
    c.open(page, "GlassTile(\"Tea\")");
    let position = at(page, 0, 5);
    let check = |c: &mut Client, line, signature: &str| {
        let reply = c.ask("textDocument/definition", &position);
        assert_eq!(reply.field("result").string("uri"), Some(prelude.as_str()));
        assert_eq!(
            span(reply.field("result").field("range")),
            [line, 10, line, 19]
        );
        let refs = c.ask("textDocument/references", &position);
        let locations = refs.field("result").as_list().unwrap();
        assert!(locations.contains(reply.field("result")));
        assert!(locations.iter().any(|r| r.string("uri") == Some(page)));
        assert_eq!(
            hover_signature(&c.ask("textDocument/hover", &position)),
            signature
        );
        let reply = c.ask("textDocument/completion", &position);
        let items = reply.field("result").field("items").as_list().unwrap();
        let item = items
            .iter()
            .find(|i| i.string("label") == Some("GlassTile"))
            .unwrap();
        let item = loom_tools::protocol::encode(item);
        let docs = c.ask("completionItem/resolve", &item);
        assert!(
            docs.field("result")
                .field("documentation")
                .string("value")
                .unwrap()
                .contains(signature)
        );
        item
    };
    let original = check(&mut c, 0, "GlassTile(text)");
    c.open(
        &prelude,
        "// 🙂\r\ncomponent GlassTile(title) { Text(title) }",
    );
    let delayed = c.ask("completionItem/resolve", &original);
    assert_eq!(delayed.field("result"), &value(&original));
    check(&mut c, 1, "GlassTile(title)");
    let delayed = c.ask("completionItem/resolve", &original);
    assert_eq!(delayed.field("result"), &value(&original));
    c.change(&prelude, r#"{"range":{"start":{"line":0,"character":5},"end":{"line":0,"character":5}},"text":"\n"}"#);
    check(&mut c, 2, "GlassTile(title)");
    c.tell("textDocument/didClose", &at(&prelude, 0, 0));
    check(&mut c, 0, "GlassTile(text)");
}

#[test]
fn a_prelude_edit_rechecks_pages_without_an_import() {
    let (dir, mut c) = with_prelude(HOST_VIEWS);
    let prelude = dir.uri("host views.loom");
    let page = dir.uri("page.loom");
    let other = "untitled:other";
    c.open(&page, "GlassChip(\"Tea\")");
    c.open(other, "Text(\"Coffee\")");
    c.open("untitled:broken", "Text( }");
    assert_eq!(
        c.issues()[&page][0].string("message"),
        Some("unknown view GlassChip")
    );
    let source = "func badge() = 1\ncomponent GlassChip(text) { Text(text) }";
    c.open(&prelude, source);
    let issues = c.issues();
    assert!(issues[&page].is_empty());
    assert!(issues[&prelude].is_empty());
    c.change(
        &prelude,
        r#"{"text":"component GlassChip(text) { Text( }"}"#,
    );
    let issues = c.issues();
    assert_eq!(
        issues[&prelude][0].string("message"),
        Some("expected an expression")
    );
    assert!(issues[&page].is_empty());
    assert!(issues[other].is_empty());
    assert_eq!(
        issues["untitled:broken"][0].string("message"),
        Some("expected an expression")
    );
    assert_eq!(
        c.ask("textDocument/definition", &at(&page, 0, 3))
            .field("result"),
        &Value::Null
    );
    c.change(&prelude, &format!(r#"{{"text":{}}}"#, quote(source)));
    let issues = c.issues();
    assert!(issues[&prelude].is_empty());
    assert!(issues[&page].is_empty());
    c.tell("textDocument/didClose", &at(&prelude, 0, 0));
    assert_eq!(
        c.issues()[&page][0].string("message"),
        Some("unknown view GlassChip")
    );
}

#[test]
fn a_broken_prelude_on_disk_reports_its_own_location() {
    let broken = "\ncomponent GlassTile(text) { Text( }";
    let (dir, mut c) = with_prelude(broken);
    let prelude = dir.uri("host views.loom");
    let file = dir.0.join("host views.loom");
    let page = "untitled:page";
    let watch = format!(r#"{{"changes":[{{"uri":{},"type":2}}]}}"#, quote(&prelude));
    let check = |c: &mut Client| {
        let issues = c.issues();
        assert!(issues[page].is_empty());
        let error = &issues[&prelude][0];
        assert_eq!(error.string("message"), Some("expected an expression"));
        assert_eq!(span(error.field("range"))[0], 1);
    };
    c.open(page, "GlassTile(\"Tea\")");
    check(&mut c);
    fs::write(&file, HOST_VIEWS).unwrap();
    c.tell("workspace/didChangeWatchedFiles", &watch);
    let issues = c.issues();
    assert!(issues[&prelude].is_empty());
    assert!(issues[page].is_empty());
    fs::write(&file, broken).unwrap();
    c.tell("workspace/didChangeWatchedFiles", &watch);
    check(&mut c);
    c.open(&prelude, HOST_VIEWS);
    assert!(c.issues()[&prelude].is_empty());
    c.tell("textDocument/didClose", &at(&prelude, 0, 0));
    check(&mut c);
}

#[test]
fn closing_a_saved_prelude_keeps_the_file_and_watches_it_until_reopened() {
    let (dir, mut c) = with_prelude(HOST_VIEWS);
    let prelude = dir.uri("host views.loom");
    let file = dir.0.join("host views.loom");
    let page = "untitled:page";
    let pos = at(page, 0, 3);
    let signature = |c: &mut Client| hover_signature(&c.ask("textDocument/hover", &pos)).to_owned();
    let current = "component GlassTile(title) { Text(title) }";
    let next = "component GlassTile(label) { Text(label) }";
    let watch = format!(r#"{{"changes":[{{"uri":{},"type":2}}]}}"#, quote(&prelude));
    c.open(page, "GlassTile(\"Tea\")");
    c.open(&prelude, current);
    fs::write(&file, current).unwrap();
    c.tell("textDocument/didSave", &at(&prelude, 0, 0));
    c.tell("textDocument/didClose", &at(&prelude, 0, 0));
    assert_eq!(signature(&mut c), "GlassTile(title)");
    fs::write(&file, next).unwrap();
    c.tell(
        "workspace/didChangeWatchedFiles",
        r#"{"changes":[{"uri":"file:///unrelated.loom","type":2}]}"#,
    );
    assert_eq!(signature(&mut c), "GlassTile(title)");
    c.tell("workspace/didChangeWatchedFiles", &watch);
    assert_eq!(signature(&mut c), "GlassTile(label)");
    c.open(&prelude, current);
    c.tell("workspace/didChangeWatchedFiles", &watch);
    assert_eq!(signature(&mut c), "GlassTile(title)");
    c.tell("textDocument/didClose", &at(&prelude, 0, 0));
    assert_eq!(signature(&mut c), "GlassTile(label)");
    fs::remove_file(&file).unwrap();
    c.tell("workspace/didChangeWatchedFiles", &watch);
    assert_eq!(
        c.ask("textDocument/hover", &pos).field("result"),
        &Value::Null
    );
    fs::write(&file, current).unwrap();
    c.tell("workspace/didChangeWatchedFiles", &watch);
    assert_eq!(signature(&mut c), "GlassTile(title)");
}

fn profile_module() -> (Folder, Client) {
    let profile = Folder::new(&[
        (
            "profile.json",
            r#"{"name":"Notes","libraries":[],"modules":{"notes:parts":"shared tile.loom"}}"#,
        ),
        ("shared tile.loom", "component Tile() { Text(\"ok\") }"),
    ]);
    let mut loaded = loom_tools::profile::Profile::load(&profile.0).unwrap();
    let host = loom_tools::lsp::server::Host {
        module_paths: std::mem::take(&mut loaded.module_paths),
        ..Default::default()
    };
    let mut env = Default::default();
    loaded.configure(&mut env).unwrap();
    let mut c = Client(Server::new(env, host));
    c.ask("initialize", "{}");
    (profile, c)
}

#[test]
fn diagnostics_follow_unsaved_profile_modules_until_close() {
    fn message(issues: &[Value]) -> Option<&str> {
        issues.first()?.string("message")
    }

    let (profile, mut c) = profile_module();
    let parts = profile.uri("shared tile.loom");
    let root = Folder::new(&[]);
    let one = root.uri("one.loom");
    let two = root.uri("two.loom");
    c.open(&parts, "component Tile() { Text(\"ok\") }");
    c.open(&one, "import \"notes:parts\"\nTile()");
    c.open(&two, "import parts from \"notes:parts\"\nparts.Card()");
    let issues = c.issues();
    assert!(issues[&one].is_empty());
    assert_eq!(message(&issues[&two]), Some("unknown view parts.Card"));

    c.change(
        &parts,
        r#"{"text":"component Card() {\n    Text(missing)\n}"}"#,
    );
    let issues = c.issues();
    assert_eq!(message(&issues[&one]), Some("unknown view Tile"));
    assert!(issues[&two].is_empty());
    assert_eq!(message(&issues[&parts]), Some("unknown name missing"));
    assert_eq!(span(issues[&parts][0].field("range")), [1, 9, 1, 16]);
    assert_eq!(issues.len(), 3);

    c.change(&parts, r#"{"text":"component Card() { Text(\"ok\") }"}"#);
    c.change(&one, r#"{"text":"import \"notes:parts\"\nCard()"}"#);
    let issues = c.issues();
    assert_eq!(issues.len(), 3);
    assert!(issues.values().all(Vec::is_empty));
    c.tell(
        "textDocument/didClose",
        &format!(r#"{{"textDocument":{{"uri":{}}}}}"#, quote(&parts)),
    );
    let issues = c.issues();
    assert_eq!(message(&issues[&one]), Some("unknown view Card"));
    assert_eq!(message(&issues[&two]), Some("unknown view parts.Card"));
}

#[test]
fn editor_help_follows_unsaved_profile_modules_until_close() {
    let (profile, mut c) = profile_module();
    let parts = profile.uri("shared tile.loom");
    let root = Folder::new(&[]);
    let one = root.uri("one.loom");
    let two = "untitled:two";
    c.open(&parts, "component Tile() { Text(\"ok\") }");
    c.open(&one, "import \"notes:parts\"\nCard(text: \"ok\")");
    c.open(two, "import parts from \"notes:parts\"\nparts.");
    c.change(&parts, r#"{"text":"component Card(text) { Text(text) }"}"#);
    let labels = |c: &mut Client| {
        let reply = c.ask("textDocument/completion", &at(two, 1, 6));
        let items = reply.field("result").field("items").as_list().unwrap();
        items
            .iter()
            .map(|i| i.string("label").unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(&mut c), ["Card"]);
    let hover = c.ask("textDocument/hover", &at(&one, 1, 1));
    assert_eq!(hover_signature(&hover), "Card(text)");
    let help = c.ask("textDocument/signatureHelp", &at(&one, 1, 5));
    let signatures = help.field("result").field("signatures").as_list().unwrap();
    assert_eq!(signatures[0].string("label"), Some("Card(text)"));
    c.tell(
        "textDocument/didClose",
        &format!(r#"{{"textDocument":{{"uri":{}}}}}"#, quote(&parts)),
    );
    assert_eq!(labels(&mut c), ["Tile"]);
    assert_eq!(
        c.ask("textDocument/hover", &at(&one, 1, 1)).field("result"),
        &Value::Null
    );
}

#[test]
fn navigation_uses_the_profile_module_and_its_open_edits() {
    let (profile, mut c) = profile_module();
    let root = Folder::new(&[("two.loom", "import \"notes:parts\"\nTile()")]);
    let one = root.uri("one.loom");
    let parts = profile.uri("shared tile.loom");
    c.open(&one, "import parts from \"notes:parts\"\nparts.Tile()");
    for (row, col) in [(0, 21), (1, 2), (1, 8)] {
        let result = c.ask("textDocument/definition", &at(&one, row, col));
        assert_eq!(result.field("result").string("uri"), Some(parts.as_str()));
    }
    let req = at(&one, 1, 8);
    let result = c.ask("textDocument/references", &req);
    let refs = result.field("result").as_list().unwrap();
    assert_eq!(refs.len(), 3);
    assert!(
        refs.iter()
            .any(|r| r.string("uri") == Some(&root.uri("two.loom")))
    );
    c.open(&parts, "\ncomponent Tile() { Text(\"new\") }");
    let result = c.ask("textDocument/definition", &req);
    assert_eq!(span(result.field("result").field("range")), [1, 10, 1, 14]);
}

#[test]
fn closing_a_saved_profile_module_uses_the_file_on_disk() {
    let (profile, mut c) = profile_module();
    let module = profile.uri("shared tile.loom");
    let file = profile.0.join("shared tile.loom");
    let page = "untitled:page";
    let view = "import p from \"notes:parts\"\np.Card()";
    let pos = at(page, 1, 3);
    let watch = format!(r#"{{"changes":[{{"uri":{},"type":2}}]}}"#, quote(&module));
    let check = |c: &mut Client, line| {
        assert!(c.issues()[page].is_empty());
        let reply = c.ask("textDocument/definition", &pos);
        assert_eq!(reply.field("result").string("uri"), Some(module.as_str()));
        assert_eq!(
            span(reply.field("result").field("range")),
            [line, 10, line, 14]
        );
        assert_eq!(
            hover_signature(&c.ask("textDocument/hover", &pos)),
            "p.Card()"
        );
    };
    let saved = "component Card() { Text(\"ok\") }";
    c.open(page, view);
    c.open(&module, saved);
    fs::write(&file, saved).unwrap();
    c.tell("textDocument/didSave", &at(&module, 0, 0));
    c.tell("textDocument/didClose", &at(&module, 0, 0));
    check(&mut c, 0);
    fs::write(&file, format!("// 🙂\r\n{saved}")).unwrap();
    c.tell("workspace/didChangeWatchedFiles", &watch);
    check(&mut c, 1);
    fs::remove_file(&file).unwrap();
    c.tell("workspace/didChangeWatchedFiles", &watch);
    assert!(!c.issues()[page].is_empty());
    assert_eq!(
        c.ask("textDocument/definition", &pos).field("result"),
        &Value::Null
    );
    c.open(&module, saved);
    check(&mut c, 0);
    c.tell("textDocument/didClose", &at(&module, 0, 0));
    fs::write(&file, saved).unwrap();
    c.tell("textDocument/didSave", &at(page, 0, 0));
    check(&mut c, 0);
}

#[test]
fn a_watched_profile_module_drops_old_errors_when_its_callers_need_an_argument() {
    let (profile, mut c) = profile_module();
    let module = profile.uri("shared tile.loom");
    let file = profile.0.join("shared tile.loom");
    fs::write(&file, "component Tile() { Text(missing) }").unwrap();
    let pages = ["untitled:one", "untitled:two"];
    for page in pages {
        c.open(page, "import p from \"notes:parts\"\np.Tile()");
    }
    let issue = &c.issues()[&module][0];
    assert_eq!(issue.string("message"), Some("unknown name missing"));
    assert_eq!(span(issue.field("range")), [0, 24, 0, 31]);

    fs::write(&file, "// 🙂\r\ncomponent Tile(title) { Text(title) }").unwrap();
    let watch = format!(r#"{{"changes":[{{"uri":{},"type":2}}]}}"#, quote(&module));
    c.tell("workspace/didChangeWatchedFiles", &watch);
    let issues = c.issues();
    for page in pages {
        assert_eq!(
            issues[page][0].string("message"),
            Some("missing argument title for Tile")
        );
    }
    assert!(issues[&module].is_empty());
}

#[test]
fn a_profile_path_alone_does_not_register_a_module() {
    let source = "component Tile() { Text(\"ok\") }";
    let dir = Folder::new(&[("disk.loom", source)]);
    let mut host = loom_tools::lsp::server::Host::default();
    host.module_paths
        .insert("notes:disk".into(), dir.0.join("disk.loom"));
    let mut env = loom_tools::check::Environment::default();
    env.modules.insert("notes:inline".into(), source.into());
    let mut c = Client(Server::new(env, host));
    c.ask("initialize", "{}");
    let page = dir.uri("page.loom");
    let pos = at(&page, 1, 3);
    c.open(&page, "import p from \"notes:disk\"\np.Tile()");
    assert!(!c.issues()[&page].is_empty());
    assert_eq!(
        c.ask("textDocument/definition", &pos).field("result"),
        &Value::Null
    );
    c.open(&page, "import p from \"notes:inline\"\np.Tile()");
    assert!(c.issues()[&page].is_empty());
    assert_eq!(
        hover_signature(&c.ask("textDocument/hover", &pos)),
        "p.Tile()"
    );
}

#[cfg(unix)]
#[test]
fn a_profile_module_replaced_by_a_link_cannot_read_outside_the_profile() {
    let (profile, mut c) = profile_module();
    let outside = Folder::new(&[("target.loom", "component Tile() { Text(\"outside\") }")]);
    let file = profile.0.join("shared tile.loom");
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(outside.0.join("target.loom"), &file).unwrap();
    let page = "untitled:page";
    c.open(page, "import \"notes:parts\"\nTile()");
    assert!(!c.issues()[page].is_empty());
    let reply = c.ask("textDocument/definition", &at(page, 1, 2));
    assert_eq!(reply.field("result"), &Value::Null);
}

#[test]
fn outlines_and_formatting() {
    let mut c = Client::new();
    let u = "untitled:a";
    c.open(
        u,
        "state a = 1\ncomponent Row(x) {\nlet y = x\nText(y)\n}\non open { a = 2 }\nRow(x: a)",
    );
    let reply = c.ask("textDocument/documentSymbol", &at(u, 0, 0));
    let symbols = reply.field("result").as_list().unwrap();
    assert_eq!(
        symbols
            .iter()
            .filter_map(|i| i.string("name"))
            .collect::<Vec<_>>(),
        ["a", "Row", "on open"]
    );
    assert_eq!(span(symbols[1].field("range")), [1, 0, 4, 1]);
    assert_eq!(span(symbols[1].field("selectionRange")), [1, 10, 1, 13]);
    let reply = c.ask(
        "textDocument/formatting",
        r#"{"textDocument":{"uri":"untitled:a"},"options":{"tabSize":2,"insertSpaces":true}}"#,
    );
    assert!(
        reply.field("result").as_list().unwrap()[0]
            .string("newText")
            .unwrap()
            .contains("\n  let y = x\n  Text(y)\n}")
    );
}
#[test]
fn a_module_changed_on_disk_is_read_when_a_document_is_saved() {
    let root = Folder::new(&[("parts.loom", "component Tile(a) { Text(a) }")]);
    let main = root.uri("main.loom");
    let mut c = Client::new();
    c.open(&main, "import \"./parts.loom\"\nTile(a: 1)");
    assert!(c.issues()[&main].is_empty());
    fs::write(root.0.join("parts.loom"), "component Row(a) { Text(a) }").unwrap();
    c.tell("textDocument/didSave", &at(&main, 0, 0));
    assert_eq!(c.issues()[&main].len(), 1);
}

#[test]
fn a_local_library_changed_by_a_watcher_refreshes_language_features() {
    let price = r#"{"name":"shop","summary":"Test shop","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"public","summary":"Price"}]}"#;
    let amount = r#"{"name":"shop","summary":"Test shop","functions":[{"name":"shop.amount","parameters":["item"],"optional":0,"kind":"pure","access":"public","summary":"Amount"}]}"#;
    let root = Folder::new(&[("main.libraries.json", price)]);
    let main = root.uri("main.loom");
    let mut c = Client::new();
    c.open(&main, "import shop\nText(shop.price(1))");
    assert!(c.issues()[&main].is_empty());
    let completion = c.ask("textDocument/completion", &at(&main, 1, 10));
    assert!(
        completion
            .field("result")
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .any(|item| item.string("label") == Some("price")),
        "{completion:?}"
    );
    let hover = c.ask("textDocument/hover", &at(&main, 1, 12));
    assert!(
        hover
            .field("result")
            .field("contents")
            .string("value")
            .unwrap()
            .contains("shop.price")
    );
    let help = c.ask("textDocument/signatureHelp", &at(&main, 1, 17));
    assert!(
        help.field("result").field("signatures").as_list().unwrap()[0]
            .string("label")
            .unwrap()
            .contains("shop.price")
    );

    fs::write(root.0.join("main.libraries.json"), amount).unwrap();
    c.tell(
        "workspace/didChangeWatchedFiles",
        &format!(
            r#"{{"changes":[{{"uri":{},"type":2}}]}}"#,
            quote(&root.uri("main.libraries.json"))
        ),
    );
    assert_eq!(c.issues()[&main].len(), 1);
    let completion = c.ask("textDocument/completion", &at(&main, 1, 10));
    let items = completion.field("result").field("items").as_list().unwrap();
    assert!(
        items
            .iter()
            .any(|item| item.string("label") == Some("amount"))
    );
    assert!(
        !items
            .iter()
            .any(|item| item.string("label") == Some("price"))
    );
    c.change(&main, r#"{"text":"import shop\nText(shop.amount(1))"}"#);
    assert!(c.issues()[&main].is_empty());
    let hover = c.ask("textDocument/hover", &at(&main, 1, 12));
    assert!(
        hover
            .field("result")
            .field("contents")
            .string("value")
            .unwrap()
            .contains("shop.amount")
    );
    let help = c.ask("textDocument/signatureHelp", &at(&main, 1, 18));
    assert!(
        help.field("result").field("signatures").as_list().unwrap()[0]
            .string("label")
            .unwrap()
            .contains("shop.amount")
    );

    fs::remove_file(root.0.join("main.libraries.json")).unwrap();
    c.tell(
        "workspace/didChangeWatchedFiles",
        &format!(
            r#"{{"changes":[{{"uri":{},"type":3}}]}}"#,
            quote(&root.uri("main.libraries.json"))
        ),
    );
    assert_eq!(c.issues()[&main].len(), 1);
    let completion = c.ask("textDocument/completion", &at(&main, 1, 10));
    assert!(
        !completion
            .field("result")
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .any(|item| item.string("label") == Some("amount"))
    );
}

#[test]
fn lost_edits_suspend_a_document_until_full_text_arrives() {
    let mut c = Client::new();
    let u = "untitled:a";
    for invalid in [
        r#"{"range":{"start":{"line":0,"character":5},"end":{"line":0,"character":0}},"text":""}"#,
        r#"{"text":false}"#,
    ] {
        c.open(u, "Text(\"a\")");
        assert!(c.issues()[u].is_empty());
        c.change(u, invalid);
        assert!(
            c.issues()[u][0]
                .string("message")
                .unwrap()
                .contains("lost an edit")
        );
        assert!(
            c.ask("textDocument/documentSymbol", &at(u, 0, 0))
                .contains("error")
        );
        c.change(u,r#"{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},"text":" "}"#);
        assert!(
            c.ask("textDocument/documentSymbol", &at(u, 0, 0))
                .contains("error")
        );
        c.change(u, r#"{"text":"Text(\"b\")"}"#);
        assert!(
            !c.ask("textDocument/documentSymbol", &at(u, 0, 0))
                .contains("error")
        );
        assert!(c.issues()[u].is_empty());
    }
}

#[test]
fn completion_argument_help_and_hover() {
    let mut c = Client::new();
    let root = Folder::new(&[]);
    c.0.bind_prelude(
        "component PanelRow(title, value = \"\") { Text(title) }".into(),
        &root.0.join("prelude.loom"),
    );
    c.open(
        "untitled:a",
        "state count = 1\n/* 🙂 */ PanelR\nText(\"a\")",
    );
    let answer = c.ask("textDocument/completion", &at("untitled:a", 1, 15));
    let item = &answer.field("result").field("items").as_list().unwrap()[0];
    assert_eq!(item.string("label"), Some("PanelRow"));
    assert_eq!(span(item.field("textEdit").field("range")), [1, 9, 1, 15]);
    let resolved = c.ask(
        "completionItem/resolve",
        &loom_tools::protocol::encode(item),
    );
    assert!(
        resolved
            .field("result")
            .field("documentation")
            .string("value")
            .unwrap()
            .contains("PanelRow")
    );
    c.open(
        "untitled:b",
        "Text(\"a\").padding(8)\nPanelRow(title: \"a\", )",
    );
    let help = c.ask("textDocument/signatureHelp", &at("untitled:b", 1, 21));
    assert_eq!(help.field("result").integer("activeParameter"), Some(1));
    assert_eq!(
        help.field("result").field("signatures").as_list().unwrap()[0]
            .field("parameters")
            .as_list()
            .unwrap()
            .len(),
        2
    );
    let hover = c.ask("textDocument/hover", &at("untitled:b", 0, 12));
    assert_eq!(span(hover.field("result").field("range")), [0, 10, 0, 17]);
    assert!(
        hover
            .field("result")
            .field("contents")
            .string("value")
            .unwrap()
            .starts_with("```loom")
    );
}

#[test]
fn a_delayed_resolve_never_uses_documentation_from_another_page() {
    let price = r#"{"name":"shop","summary":"Shop.","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"app","summary":"Price."}]}"#;
    let page = "import shop\nText(shop.price(1))";
    let root = Folder::new(&[
        ("a.loom", page),
        ("b.loom", page),
        ("a.libraries.json", price),
        ("b.libraries.json", &price.replace("item", "sku")),
    ]);
    let mut c = Client::new();
    let mut complete = |name| {
        let uri = root.uri(name);
        c.open(&uri, page);
        let reply = c.ask("textDocument/completion", &at(&uri, 1, 10));
        let item = &reply.field("result").field("items").as_list().unwrap()[0];
        assert_eq!(item.string("label"), Some("price"));
        loom_tools::protocol::encode(item)
    };
    let first = complete("a.loom");
    let second = complete("b.loom");
    let delayed = c.ask("completionItem/resolve", &first);
    assert_eq!(delayed.field("result"), &value(&first));
    let current = c.ask("completionItem/resolve", &second);
    assert!(
        current
            .field("result")
            .field("documentation")
            .string("value")
            .unwrap()
            .contains("shop.price(sku)")
    );
}

#[test]
fn local_library_help_follows_watched_files_and_saves_without_reopening_the_page() {
    let price = r#"{"name":"shop","summary":"Shop.","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"app","summary":"Price."}]}"#;
    let page = "import shop\nText(shop.price(1))";
    let root = Folder::new(&[("main.loom", page), ("main.libraries.json", price)]);
    let manifest = root.0.join("main.libraries.json");
    let uri = root.uri("main.loom");
    let mut c = Client::new();
    c.open(&uri, page);
    let hover = at(&uri, 1, 12);
    let items = at(&uri, 1, 10);
    let help = at(&uri, 1, 16);
    assert_eq!(
        hover_signature(&c.ask("textDocument/hover", &hover)),
        "shop.price(item)"
    );
    assert!(c.issues()[&uri].is_empty());

    fs::write(&manifest, price.replace("price", "amount")).unwrap();
    c.tell(
        "workspace/didChangeWatchedFiles",
        &format!(
            r#"{{"changes":[{{"uri":{},"type":2}}]}}"#,
            quote(&root.uri("main.libraries.json"))
        ),
    );
    let reply = c.ask("textDocument/completion", &items);
    let names = reply.field("result").field("items").as_list().unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].string("label"), Some("amount"));
    assert_eq!(
        c.ask("textDocument/hover", &hover).field("result"),
        &Value::Null
    );
    assert_eq!(
        c.ask("textDocument/signatureHelp", &help).field("result"),
        &Value::Null
    );
    assert!(!c.issues()[&uri].is_empty());

    fs::write(&manifest, price).unwrap();
    c.tell(
        "textDocument/didSave",
        &format!(r#"{{"textDocument":{{"uri":{}}}}}"#, quote(&uri)),
    );
    assert!(c.issues()[&uri].is_empty());
    assert_eq!(
        hover_signature(&c.ask("textDocument/hover", &hover)),
        "shop.price(item)"
    );
    assert!(
        c.ask("textDocument/signatureHelp", &help)
            .field("result")
            .as_record()
            .is_some()
    );
}

#[test]
fn broken_libraries_and_too_many_documents_are_reported() {
    let root = Folder::new(&[("main.loom", "Text(\"a\")"), ("main.libraries.json", "{")]);
    let u = root.uri("main.loom");
    let mut c = Client::new();
    c.open(&u, "Text(\"a\")");
    assert!(
        c.issues()[&u][0]
            .string("message")
            .unwrap()
            .starts_with("main.libraries.json: ")
    );
    for i in 0..256 {
        c.open(&format!("untitled:{i}"), "Text(\"a\")")
    }
    assert!(
        c.issues()["untitled:255"][0]
            .string("message")
            .unwrap()
            .contains("Too many documents")
    );
}
#[test]
fn references_stay_in_the_folder_of_the_document() {
    let root = Folder::new(&[
        ("a.loom", "component Tile(a) { Text(a) }\nTile(a: 1)"),
        ("b.loom", "import \"./a.loom\"\nTile(a: 2)"),
    ]);
    let outside = root.0.parent().unwrap().join("outside.loom");
    fs::write(&outside, "import \"./a.loom\"\nTile(a: 3)").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.0.join("link.loom")).unwrap();
    let paths = navigation::paths(&root.0);
    assert_eq!(
        paths.iter().filter(|p| !p.ends_with("link.loom")).count(),
        2
    );
    let u = root.uri("a.loom");
    let mut c = Client::new();
    c.open(&u, &fs::read_to_string(root.0.join("a.loom")).unwrap());
    let result = c.ask("textDocument/references", &at(&u, 1, 1));
    let urls: Vec<_> = result
        .field("result")
        .as_list()
        .unwrap()
        .iter()
        .map(|v| v.string("uri").unwrap())
        .collect();
    assert_eq!(urls, [u.as_str(), u.as_str(), root.uri("b.loom").as_str()]);
}
#[cfg(unix)]
#[test]
fn a_backslash_in_a_folder_name_stays_in_the_module_uri() {
    let root = Folder::new(&[]);
    let folder = root.0.join(r"A\B");
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("parts.loom"),
        r#"component Tile() { Text("ok") }"#,
    )
    .unwrap();
    let base = format!("{}/A%5CB", navigation::uri(&root.0));
    let one = format!("{base}/one.loom");
    let parts = format!("{base}/parts.loom");
    let mut c = Client::new();
    c.open(&one, "import \"./parts.loom\"\nTile()");
    let req = at(&one, 1, 1);
    let definition = c.ask("textDocument/definition", &req);
    assert_eq!(
        definition.field("result").string("uri"),
        Some(parts.as_str())
    );
    let references = c.ask("textDocument/references", &req);
    let uris: Vec<_> = references
        .field("result")
        .as_list()
        .unwrap()
        .iter()
        .map(|r| r.string("uri").unwrap())
        .collect();
    assert_eq!(uris, [parts.as_str(), one.as_str()]);
}
#[cfg(unix)]
#[test]
fn a_new_file_in_a_linked_folder_finds_its_modules() {
    let root = Folder::new(&[("parts.loom", "component Tile(a) { Text(a) }")]);
    let linked = root.0.parent().unwrap().join("linked");
    std::os::unix::fs::symlink(&root.0, &linked).unwrap();
    let u = navigation::uri(&linked.join("new.loom"));
    let mut c = Client::new();
    c.open(&u, "import parts from \"./parts.loom\"\nparts.Tile(a: 1)");
    assert!(c.issues()[&u].is_empty());
    let found = c.ask("textDocument/definition", &at(&u, 1, 7));
    let place = found.field("result");
    assert_eq!(place.string("uri"), Some(root.uri("parts.loom").as_str()));
    assert_eq!(span(place.field("range")), [0, 10, 0, 14]);
}
fn answers_about_row(c: &mut Client, page: &str) -> (bool, Option<String>, usize, bool) {
    let list = c.ask("textDocument/completion", &at(page, 1, 1));
    let items = list.field("result").field("items").as_list().unwrap();
    let is_offered = items.iter().any(|item| item.string("label") == Some("Row"));
    let place = c.ask("textDocument/definition", &at(page, 1, 1));
    let uri = place.field("result").string("uri").map(str::to_owned);
    let uses = c.ask("textDocument/references", &at(page, 1, 1));
    let count = uses.field("result").as_list().map_or(0, <[_]>::len);
    let end = r#"{"line":2,"character":0}"#;
    c.change(
        page,
        &format!(r#"{{"range":{{"start":{end},"end":{end}}},"text":" "}}"#),
    );
    (is_offered, uri, count, c.issues()[page].is_empty())
}
#[cfg(unix)]
#[test]
fn open_modules_follow_links_that_turn_without_a_message() {
    let root = Folder::new(&[]);
    for name in ["one", "two"] {
        fs::create_dir(root.0.join(name)).unwrap();
        fs::write(root.0.join(name).join("parts.loom"), "component Tile() {}").unwrap()
    }
    let turn = |target| {
        let link = root.0.join("now");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(root.0.join(target), link).unwrap()
    };
    let outside = root.uri("outside.loom");
    let inside = root.uri("now/inside.loom");
    let direct = root.uri("direct.loom");
    let parts = root.uri("now/parts.loom");
    let mut c = Client::new();
    c.open(&parts, "component Row() {}");
    c.open(&outside, "import \"./now/parts.loom\"\nRow()\n");
    c.open(&inside, "import \"./parts.loom\"\nRow()\n");
    c.open(&direct, "import \"./one/parts.loom\"\nRow()\n");
    c.ask("textDocument/references", &at(&parts, 0, 10));
    let found = (true, Some(parts), 4, true);
    turn("one");
    for page in [&outside, &inside, &direct] {
        assert_eq!(answers_about_row(&mut c, page), found, "one, {page}")
    }
    turn("two");
    let found = (true, found.1, 3, true);
    for page in [&outside, &inside] {
        assert_eq!(answers_about_row(&mut c, page), found, "two, {page}")
    }
    let missing = (false, None, 0, false);
    assert_eq!(answers_about_row(&mut c, &direct), missing);
}
#[test]
fn an_open_module_is_found_when_its_file_appears_in_another_case() {
    let root = Folder::new(&[]);
    let main = root.uri("main.loom");
    let parts = root.uri("Parts.loom");
    let mut c = Client::new();
    c.open(&parts, "component Row() {}");
    c.open(&main, "import \"./parts.loom\"\nRow()\n");
    c.ask("textDocument/references", &at(&parts, 0, 10));
    fs::write(root.0.join("parts.loom"), "component Tile() {}").unwrap();
    if root.0.join("Parts.loom").exists() {
        let found = (true, Some(parts), 2, true);
        assert_eq!(answers_about_row(&mut c, &main), found)
    }
}
#[test]
fn two_spellings_of_an_open_file_answer_in_their_order() {
    let root = Folder::new(&[("parts.loom", "component Tile() {}")]);
    let main = root.uri("main.loom");
    let plain = root.uri("parts.loom");
    let escaped = plain.replace("parts.loom", "p%61rts.loom");
    let mut c = Client::new();
    c.open(&main, "import \"./parts.loom\"\nRow()");
    c.open(&plain, "\ncomponent Row() {}");
    c.open(&escaped, "component Row() {}");
    let place = |c: &mut Client| {
        let found = c.ask("textDocument/definition", &at(&main, 1, 1));
        let place = found.field("result");
        (
            place.string("uri").unwrap().to_owned(),
            span(place.field("range"))[0],
        )
    };
    assert_eq!(place(&mut c), (escaped.clone(), 0));
    assert!(c.issues()[&main].is_empty());
    c.tell("textDocument/didClose", &at(&escaped, 0, 0));
    assert_eq!(place(&mut c), (plain, 1));
    assert!(c.issues()[&main].is_empty());
}
#[test]
fn oversized_documents_are_refused_until_reopened() {
    let mut c = Client::new();
    let u = "untitled:a";
    let half = "a".repeat((2 << 20) + 1);
    c.open(u, &half);
    c.change(u,&format!(r#"{{"range":{{"start":{{"line":0,"character":0}},"end":{{"line":0,"character":0}}}},"text":{}}}"#,quote(&half)));
    assert!(
        c.issues()[u][0]
            .string("message")
            .unwrap()
            .contains("too large")
    );
    c.open(u, "Text(\"a\")");
    assert!(c.issues()[u].is_empty());
}

#[test]
fn screen_diagnostics_resolve_relative_svg_and_sprite_files() {
    let folder = Folder::new(&[
        (
            "badge.svg",
            "<svg viewBox='0 0 4 4'><path d='M0 0L4 4' stroke='currentColor'/></svg>",
        ),
        ("main.loom", ""),
    ]);
    fs::write(
        folder.0.join("hero.aseprite"),
        include_bytes!("../../../Tests/Fixtures/aseprite/tags3.aseprite"),
    )
    .unwrap();
    let mut client = Client::new();
    let uri = folder.uri("main.loom");
    let source = "spritesheet hero(aseprite: \"hero.aseprite\")\nVStack { Sprite(\"hero\"); Svg(\"badge.svg\") }";
    client.open(&uri, source);
    assert!(client.issues()[&uri].is_empty());
    fs::write(folder.0.join("main.loom"), source).unwrap();
    let checked = loom_tools::check::Environment::default()
        .check(&folder.0.join("main.loom"))
        .unwrap();
    assert!(checked.ok(), "{}", checked.text(false, false));
    client.change(&uri, r#"{"text":"Svg(\"missing.svg\")"}"#);
    assert_eq!(
        client.issues()[&uri][0].string("message"),
        Some("Svg file missing.svg not found")
    );
}
