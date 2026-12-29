#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    check::Environment,
    docs::quote,
    json,
    lsp::{
        launch::Launch,
        server::{Hints, Host, Server},
    },
    protocol::{Fields, encode},
};

fn value(text: &str) -> Value {
    json::read(text.as_bytes(), 200_000, 48, false).unwrap()
}

struct Client(Server);

impl Client {
    fn new(host: Host) -> Self {
        let mut client = Self(Server::new(Environment::default(), host));
        client.ask("initialize", "{}");
        client
    }

    fn message(&mut self, id: &str, method: &str, params: &str) -> Option<Value> {
        let message = format!(r#"{{{id}"method":{},"params":{params}}}"#, quote(method));
        self.0.handle(Ok(value(&message)), false)
    }

    fn ask(&mut self, method: &str, params: &str) -> Value {
        let answer = self.message(r#""id":1,"#, method, params).unwrap();
        answer.field("result").clone()
    }

    fn at_mark(&mut self, method: &str, source: &str) -> Value {
        let (before, after) = source.split_once('‸').unwrap();
        let line = before.rsplit('\n').next().unwrap();
        let text = quote(&format!("{before}{after}"));
        let document = format!(r#"{{"textDocument":{{"uri":"untitled:a","text":{text}}}}}"#);
        self.message("", "textDocument/didOpen", &document);
        let (row, column) = (before.matches('\n').count(), line.encode_utf16().count());
        let place = format!(r#"{{"line":{row},"character":{column}}}"#);
        let params = format!(r#"{{"textDocument":{{"uri":"untitled:a"}},"position":{place}}}"#);
        self.ask(&format!("textDocument/{method}"), &params)
    }

    fn inserted(&mut self, source: &str) -> String {
        let answer = self.at_mark("completion", source);
        let items = answer.field("items").as_list().unwrap().iter().take(5);
        let texts = items.map(|i| i.field("textEdit").string("newText").unwrap());
        texts.collect::<Vec<_>>().join(" ")
    }

    fn hover(&mut self, source: &str) -> String {
        let answer = self.at_mark("hover", source);
        let text = answer.field("contents").string("value").unwrap_or_default();
        let text = text.replace("```loom\n", "").replace("\n```\n\n", " ");
        text.lines().next().unwrap_or_default().to_owned()
    }

    fn help(&mut self, source: &str) -> String {
        let answer = self.at_mark("signatureHelp", source);
        let Some(signatures) = answer.field("signatures").as_list() else {
            return String::new();
        };
        let active = answer.integer("activeParameter").unwrap();
        format!("{} #{active}", signatures[0].string("label").unwrap())
    }

    fn issues(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while self.0.has_work() {
            if let Some(report) = self.0.work() {
                let report = report.field("params");
                assert_eq!(report.string("uri"), Some("untitled:a"));
                let issues = report.field("diagnostics").as_list().unwrap();
                out.extend(
                    issues
                        .iter()
                        .map(|i| i.string("message").unwrap().to_owned()),
                )
            }
        }
        out
    }
}

#[test]
fn completion_follows_the_place_in_the_document() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        ("import ti‸", "time motion haptic"),
        (
            "import time\nstate now = 0 from time.‸",
            "tick(intervalMs: ) now() frame()",
        ),
        (
            "import time\nText(\"a\").onTap { await time.‸ }",
            "sleep(ms: )",
        ),
        (
            "import text\nText(text.‸)",
            "trimCharacters(text: ) find(text: , target: ) replacing(text: , target: , replacement: ) double(text: ) digits(text: )",
        ),
        (
            "import text\nText(tex‸)",
            "text. textRuns() Text(\"\") TextField(\"\", text: $)",
        ),
        (
            "state count = 1\nText(\"a\").onTap { count.‸ }",
            "cancel() toggle() append() remove(at: ) count",
        ),
        ("state count = 1\nToggle(\"a\", $‸)", "count"),
        ("state name: ‸", "string int double number bool"),
        (
            "type Song { title: string, length: int }\nstate song: Song = [:]\nText(song.‸)",
            "title length",
        ),
        (
            "type Song { title: string }\nstate songs: [Song] = []\nfor item in songs key item.‸ { Text(\"a\") }",
            "title",
        ),
        (
            "enum Tab { all, unread }\nstate tab: Tab = .‸",
            "all unread",
        ),
        (
            "enum Tab { all, unread }\nstate tab: Tab = .all\nText(tab == .‸ ? \"a\" : \"b\")",
            "all unread",
        ),
        ("enum Tab { all, unread }\nText(Tab.‸)", "all unread"),
        (
            "component Row() { slot header { } }\nRow() { slot ‸ }",
            "content header",
        ),
        ("Text(Span(\"a\").bo‸)", "bold()"),
        (
            "Text(\"a\").textAlign(.‸)",
            "leading center trailing top bottom",
        ),
        ("Text(\"a\").color(.‸)", ""),
        ("Scene3D { Mesh(.‸) }", "box sphere plane cylinder"),
        (
            "Scene3D { Me‸ }",
            "Mesh() MetalView(\"\") Media(\"\") meta mergeRecord()",
        ),
        (
            "Physics { Rect().body(‸) }",
            "acceleration:  airControl:  airJumps:  angularDamping:  breakImpulse: ",
        ),
        (
            "Physics { Rect().body(.‸) }",
            "box breakable capsule chain circle",
        ),
        ("Image(\"a\").cursor(\"po‸\")", "pointingHand"),
        ("Text(\"a // b‸\")", ""),
        ("Text(\"a\") // Te‸", ""),
        (
            "Text(\"\\(formatD‸)\")",
            "formatDate() formatDatePattern() formatDuration()",
        ),
        (
            "func twice(n: int) -> int = n * 2\nText(str(twi‸(5)))",
            "twice",
        ),
        ("HSt‸ { Text(\"a\") }", "HStack"),
        (
            "for song in [1, 2] { Text(so‸) }",
            "song sort() sortBy() sorted() jsonDecode()",
        ),
        (
            "import vec from \"loom:vec3\"\nText(str(vec.do‸))",
            "dot(a: , b: ) qdot(a: , b: )",
        ),
        ("Text(\"a\").onTap { let total = 1\n tot‸ }", "total"),
        (
            "Text(\"🙂é\").pad‸(8)",
            "padding paddingBottom paddingH paddingLeading paddingTop",
        ),
    ] {
        assert_eq!(client.inserted(source), expected, "{source}")
    }
}

#[test]
fn hover_describes_the_name_under_the_pointer() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        (
            "import text\nText(str(text.measure‸(\"a\")))",
            "text.measure(text: any, font?: any, maxWidth?: number, lineLimit?: int) -> [number] *pure · public · text*",
        ),
        (
            "import te‸xt\nText(\"a\")",
            "import text *library · public · Libraries*",
        ),
        (
            "state count = 1\nText(str(cou‸nt))",
            "state count *state · This Document*",
        ),
        (
            "component Row(title: string, note = \"a\") { Text(title) }\nRow(tit‸le: \"a\")",
            "title: string *field · Row*",
        ),
        ("frame(wid‸th: 1)", "width?: number *field · .frame*"),
        (
            "enum Tab { all, unread }\nText(Tab.unr‸ead)",
            "Tab.unread *enum · Enum · Tab*",
        ),
        (
            "let handle = 1\nText(\"a\").onTap { let clock = after(1) { }\n clock.can‸cel() }",
            "handle.cancel() *action · public · Timers*",
        ),
        (
            "Text(l10n(\"Chat.Na‸me\"))",
            "l10n(\"Chat.Name\") -> string *string · Localization*",
        ),
        (
            "Text(\"a\").pad‸ding(8)",
            ".padding(all?: number, h?: number, v?: number, top?: number, bottom?: number, leading?: number, trailing?: number) *modifier · Modifiers · Layout*",
        ),
        (
            "Physics { Rect().body(.dyn‸amic) }",
            ".dynamic *enum · Physics*",
        ),
        (
            "on sa‸ve(a) { }\nText(\"a\")",
            "on save(a) *action · This Document*",
        ),
        ("Text(\"a\") // Te‸xt", ""),
    ] {
        assert_eq!(client.hover(source), expected, "{source}")
    }
}

#[test]
fn argument_help_keeps_the_spelling_of_equivalent_local_names() {
    let mut client = Client::new(Host::default());
    for (name, usage) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
        let function = format!("func {name}(n) = n * 2\nText(str({usage}(‸1)))");
        assert_eq!(client.help(&function), format!("func {name}(n) #0"));
        let component = format!("component T{name}(n) {{ Text(n) }}\nT{usage}(‸n: 1)");
        assert_eq!(client.help(&component), format!("T{name}(n) #0"));
    }
    assert_eq!(client.help("func café(n) = n * 2\nText(str(cafe(‸1)))"), "");
}

#[test]
fn argument_help_matches_equivalent_labels_out_of_order() {
    let mut client = Client::new(Host::default());
    for (name, usage) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
        let source = format!("component Tile(a, {name}) {{ Text(a) }}\nTile({usage}: ‸2, a: 1)");
        assert_eq!(client.help(&source), format!("Tile(a, {name}) #1"));
    }
}

#[test]
fn argument_help_ignores_comments_between_arguments_and_labels() {
    let mut client = Client::new(Host::default());
    let plain = client.help(r#"Text("x").frame(width: 100, height: ‸24)"#);
    assert!(plain.ends_with(" #1"));
    let edge = format!(
        r#"Text("x").frame /* ) */ {}(width: 100, /*{}*/ height: ‸24)"#,
        " ".repeat(16),
        "x".repeat(4070)
    );
    for source in [
        &edge[..],
        "Text(\"x\").frame(height // a, (\n\n: ‸24)",
        r#"Text("x").frame /* note, ( */ (width: 100, height: ‸24)"#,
        "Text(\"x\").frame // note, ( \r\n (width: 100, height: ‸24)",
        "Text(\"x\").frame /* ( */\n/* ) */(width: 100, height: ‸24)",
        r#"Text("x").frame(width: 100, /* before, a */ height: ‸24)"#,
        r#"Text("x").frame(width: 100, /* ( */ height: ‸24)"#,
        "Text(\"x\").frame(width: 100, // before, a\r\n height: ‸24)",
        r#"Text("x").frame(/* 🙂 */ height: ‸24, width: 100)"#,
        r#"Text("x").frame(/* ) */ height /* : */ : ‸"#,
        r#"Text("/* ) */").frame(width: 100, /* " */ height: ‸24)"#,
    ] {
        assert_eq!(client.help(source), plain, "{source}");
    }
}

#[test]
fn argument_help_keeps_quoted_comment_markers_and_stays_out_of_comments() {
    let mut client = Client::new(Host::default());
    let call = "func pair(a, b) = a + b\nText(pair(";
    for arg in [r#""a // b""#, r#""a /* (, */""#, r#""a \" // b""#] {
        let source = format!("{call}{arg}, ‸");
        assert_eq!(client.help(&source), "func pair(a, b) #1", "{source}");
    }
    assert_eq!(client.help("Text(\"x\").frame(/* height: ‸ */)"), "");
    assert_eq!(client.help("Text(\"x\").frame(// height: ‸"), "");
}

#[test]
fn argument_help_keeps_nested_literals_inside_their_string() {
    let mut client = Client::new(Host::default());
    let expected = client.help(r#"Text(replace("names", ‸"Ada", "B"))"#);
    assert!(expected.starts_with("replace(") && expected.ends_with(" #1"));
    for source in [
        r#"Text(replace("🏷 \(join(["Ada", "Lin"], ", "))", ‸"Ada", "B"))"#,
        r#"Text(replace("\(")")", ‸"Ada", "B"))"#,
        r#"Text(replace("\("(")", /* ) */ ‸"Ada", "B"))"#,
        r#"Text(replace("""a ")" b""", ‸"Ada", "B"))"#,
        r#"Text("\(replace("\(",")", ‸"b", "c"))")"#,
        r#"Text(replace("🏷 \(join(["Ada", "Lin"], // )
        ", "))", ‸"Ada", "B"))"#,
        r#"Text(replace("a", "prefix \(join(["x"], ",")) tail‸", "c"))"#,
    ] {
        assert_eq!(client.help(source), expected, "{source}");
    }
}

#[test]
fn argument_help_knows_libraries_modules_and_physics() {
    let mut client = Client::new(Host::default());
    for (source, expected) in [
        (
            "import text\nText(str(text.measure(\"a\", ‸)))",
            "text.measure(text: any, font?: any, maxWidth?: number, lineLimit?: int) -> [number] #1",
        ),
        (
            "import text\nText(str(text.measure(\"a\", lineLimit: ‸)))",
            "text.measure(text: any, font?: any, maxWidth?: number, lineLimit?: int) -> [number] #3",
        ),
        (
            "func twice(n: int) -> int = n * 2\nText(str(twice(‸)))",
            "func twice(n: int) -> int #0",
        ),
        (
            "Text(\"a\").frame(width: 1, ‸)",
            ".frame(width?: number, height?: number, minWidth?: number, maxWidth?: number, minHeight?: number, maxHeight?: number) #1",
        ),
        (
            "Physics { Rect().body(friction: ‸) }",
            ".body(type: BodyKind, shape?: Shape, restitution?: number, friction?: number, drag?: bool) #3",
        ),
        (
            "import vec from \"loom:vec3\"\nText(str(vec.dot([1], ‸)))",
            "vec.dot(a, b) #1",
        ),
        (
            "Text(\"a‸\")",
            "Text(text: string) | Text(spans: [record]) | Text { Span(...) } #0",
        ),
    ] {
        assert_eq!(client.help(source), expected, "{source}")
    }
}

#[test]
fn a_host_gives_its_prelude_libraries_strings_and_choices() {
    let mut hints = Hints::default();
    hints.libraries.insert(0, "notes".into());
    let choices = (
        vec!["draft".into(), "sent".into()],
        "state of a note".into(),
    );
    hints.choices.insert("noteIcon".into(), choices);
    let manifest = r#"{"name":"notes","summary":"Notes.","functions":[]}"#;
    let mut client = Client::new(Host {
        name: "Notebook".into(),
        prelude: Some("component Note(text, pinned = false) { Text(text) }".into()),
        prelude_docs: "| Name | Use |\n|---|---|\n| `Note` | Shows one note. |".into(),
        manifests: vec![value(manifest)],
        strings: [("Notes.Title".to_owned(), "Notes".to_owned())].into(),
        hints,
        ..Host::default()
    });
    assert_eq!(client.inserted("Not‸"), "Note(text: , pinned: )");
    assert_eq!(client.help("Note(‸)"), "Note(text, pinned = false) #0");
    assert_eq!(client.inserted("Text(l10n(\"Not‸\"))"), "Notes.Title");
    assert_eq!(client.inserted("Image(noteIcon(\"s‸\"))"), "sent");
    client.at_mark(
        "hover",
        "Text(l10n(\"Notes.Title\"))\nText(l10n(\"Notes.Text\"))‸",
    );
    assert_eq!(client.issues(), ["unknown localization key Notes.Text"]);
}

#[test]
fn a_mistake_in_the_prelude_is_shown_in_the_document() {
    for (prelude, mistake) in [
        ("component Note( {", "expected identifier"),
        (
            "component Note(open = { }) { Text(\"a\") }",
            "expected an expression",
        ),
    ] {
        let mut client = Client::new(Host {
            prelude: Some(prelude.into()),
            ..Host::default()
        });
        client.at_mark("hover", "Text(\"a\")‸");
        assert_eq!(client.issues(), [mistake]);
    }
}

#[test]
fn modules_of_the_host_are_known_in_a_document_without_a_file() {
    let module = "component Mention(name: string) { Text(name) }\nlet limit = 4";
    let environment = Environment {
        modules: [("app:people".to_owned(), module.to_owned())].into(),
        ..Environment::default()
    };
    let mut client = Client(Server::new(environment, Host::default()));
    client.ask("initialize", "{}");
    let import = "import people from \"app:people\"\n";
    let used = format!("{import}people.Men‸tion(name: \"a\")");
    assert_eq!(client.inserted(&used), "Mention");
    assert_eq!(client.issues(), [""; 0]);
    assert_eq!(
        client.hover(&used),
        "people.Mention(name: string) *component · Module · app:people*"
    );
    assert_eq!(
        client.inserted("import other from \"app:other\"\nother.li‸"),
        "slice() split()"
    );
}

#[test]
fn import_completion_limits_the_ranked_results_and_the_resolve_cache() {
    let mut env = Environment::default();
    let mut host = Host::default();
    for i in 0..=300 {
        let manifest =
            r#"{"name":"pack","functions":[{"name":"pack.read","kind":"pure","access":"public"}]}"#
                .replace("pack", &format!("pack{i:03}"));
        env.libraries
            .declare(loom_compiler::libraries::Library::from_json(&manifest).unwrap());
        host.manifests.push(value(&manifest));
    }
    let mut client = Client(Server::new(env, host));
    client.ask("initialize", "{}");
    let list = client.at_mark("completion", "import pack‸");
    let items = list.field("items").as_list().unwrap();
    assert_eq!(items.len(), 300);
    assert_eq!(items[299].string("label"), Some("pack299"));
    let last = client.ask("completionItem/resolve", &encode(&items[299]));
    assert!(last.contains("documentation"));
    let extra = client.ask(
        "completionItem/resolve",
        r#"{"label":"pack300","data":300}"#,
    );
    assert!(!extra.contains("documentation"));
    assert_eq!(client.inserted("import pack3‸"), "pack300");
}

#[test]
fn a_resolved_completion_has_its_documentation() {
    let mut client = Client::new(Host::default());
    let list = client.at_mark("completion", "import text\nText(text.measur‸)");
    let item = &list.field("items").as_list().unwrap()[0];
    let resolved = client.ask("completionItem/resolve", &encode(item));
    let text = resolved.field("documentation").string("value").unwrap();
    assert!(text.contains("- `font?: any`"), "{text}");
    assert!(text.contains("Returns `[number]`"), "{text}");
}

#[test]
fn wrong_arguments_end_the_server_with_code_2() {
    for arguments in [
        ["--unknown", "a"],
        ["--trust", "nobody"],
        ["--prelude", "/no/such.loom"],
    ] {
        assert_eq!(
            Launch::new(&arguments.map(String::from)).run(),
            2,
            "{arguments:?}"
        );
    }
    let launch = br#"{"arguments":["extra"],"command":"loomc","host":{"name":"Loom"}}"#;
    assert_eq!(Launch::read(launch).unwrap().run(), 2);
    assert!(Launch::read(b"{}").is_none());
}

#[test]
fn imported_members_follow_equivalent_alias_spellings() {
    let mut client = Client::new(Host::default());
    for (alias, usage) in [
        ("ve\u{212a}", "veK"),
        ("veK", "ve\u{212a}"),
        ("café", "cafe\u{301}"),
        ("cafe\u{301}", "café"),
    ] {
        let start = format!("import {alias} from \"loom:vec3\"\nText(str({usage}.");
        assert_eq!(
            client.inserted(&format!("{start}do‸))")),
            "dot(a: , b: ) qdot(a: , b: )"
        );
        assert_eq!(
            client.help(&format!("{start}dot([1], ‸)))")),
            format!("{usage}.dot(a, b) #1")
        );
        assert_eq!(
            client.hover(&format!("{start}do‸t([1], [2])))")),
            format!("{usage}.dot(a, b) *pure · Module · loom:vec3*")
        );
    }
    let other = "import veK from \"loom:vec3\"\nText(str(vek.";
    assert!(
        !client
            .inserted(&format!("{other}do‸))"))
            .contains("dot(a: ")
    );
    assert_eq!(client.help(&format!("{other}dot([1], ‸)))")), "");
    assert_eq!(client.hover(&format!("{other}do‸t([1], [2])))")), "");
}

#[test]
fn a_parameter_hides_equivalent_state_completions_only_in_its_scope() {
    let mut client = Client::new(Host::default());
    for (state, local) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café")] {
        let start = format!("state {state} = \"global\"\nfunc title({local}: string) = ");
        for (source, name, signature) in [
            (
                format!("{start}caf‸é\nText(title(\"local\"))"),
                local,
                format!("let {local}: string"),
            ),
            (
                format!("{start}{state}‸\nText(title(\"local\"))"),
                local,
                format!("let {local}: string"),
            ),
            (
                format!("{start}{local}\nText(caf‸é)"),
                state,
                format!("state {state}"),
            ),
        ] {
            let list = client.at_mark("completion", &source);
            let mut candidates = list
                .field("items")
                .as_list()
                .unwrap()
                .iter()
                .filter(|i| i.string("label").is_some_and(|s| s.starts_with("caf")));
            let item = candidates.next().unwrap();
            assert!(candidates.next().is_none());
            assert_eq!(item.string("label"), Some(name));
            assert_eq!(item.field("textEdit").string("newText"), Some(name));
            let resolved = client.ask("completionItem/resolve", &encode(item));
            let text = resolved.field("documentation").string("value").unwrap();
            assert!(text.contains(&signature), "{text}");
        }
    }
    let source = "state cafe = 1\nfunc title(cafE) = caf‸E";
    assert!(client.inserted(source).starts_with("cafE cafe"));
}

#[test]
fn a_local_does_not_hide_its_initializer() {
    let mut client = Client::new(Host::default());
    for body in [
        "VStack { let grid = gr‸; Text(str(grid)) }",
        "on load() { let grid = gr‸; emit(\"loaded\", grid) }",
    ] {
        let source = format!("func grid() = 42\n{body}");
        assert!(client.inserted(&source).starts_with("grid()"));
    }
}

#[test]
fn local_completion_and_hover_use_the_same_binding() {
    let mut client = Client::new(Host::default());
    for (source, signature) in [
        (
            "state grid = 1\non load() { var grid = gr‸id + 1 }",
            "state grid",
        ),
        (
            "component Card(grid: string) { VStack { let grid = 1; Text(gr‸id) } }",
            "let grid",
        ),
        (
            "func grid() = 1\nVStack { let grid = gr‸id(); Text(grid) }",
            "func grid()",
        ),
        (
            "func grid() = 1\nVStack { let grid = grid(); Text(gr‸id) }",
            "let grid",
        ),
        (
            "func grid() = 1\nVStack { let grid = grid(); Text(str(gr‸id())) }",
            "func grid()",
        ),
        (
            "func grid() = 1\nVStack { let grid = grid(); Text(\"\\(gr‸id())\") }",
            "func grid()",
        ),
        (
            "state grid = 1\non start() { let grid = after(grid) { gr‸id.cancel() } }",
            "let grid",
        ),
        (
            "func grid(n) = n\nVStack { let grid = n => n + 1; Text(gr‸id(1)) }",
            "let grid",
        ),
    ] {
        let list = client.at_mark("completion", source);
        let mut matches = list
            .field("items")
            .as_list()
            .unwrap()
            .iter()
            .filter(|item| item.string("label") == Some("grid"));
        let item = matches.next().unwrap();
        assert!(matches.next().is_none());
        let resolved = client.ask("completionItem/resolve", &encode(item));
        let text = resolved.field("documentation").string("value").unwrap();
        assert_eq!(text.lines().nth(1), Some(signature), "{source}");
        assert!(
            client.hover(source).starts_with(&format!("{signature} *")),
            "{source}"
        );
    }
}
