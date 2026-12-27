#![forbid(unsafe_code)]

use loom_compiler::{
    Options, Trust, compile,
    libraries::{Libraries, Library},
};

fn with_compiler_stack<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(scope, run).unwrap().join().unwrap()
    })
}

fn check(source: &str, trust: Trust) -> Result<(), String> {
    with_compiler_stack(|| {
        let mut libraries = Libraries::standard();
        libraries.declare(
            Library::from_json(
                r#"{"name":"custom","functions":[{"name":"open","access":"user"},{"name":"read","access":"app"}]}"#,
            )
            .unwrap(),
        );
        let options = Options {
            trust,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        compile(source, &options).map(|_| ()).map_err(|e| e.to_string())
    })
}

#[test]
fn source_bytes_are_checked_before_lexing() {
    for trust in [Trust::Untrusted, Trust::User] {
        let source = "😀".repeat((1 << 18) + 1);
        assert_eq!(check(&source, trust).unwrap_err(), "1:1: source is larger than 1 MiB");
    }
}

#[test]
fn access_follows_the_manifest() {
    let user = "import custom\nText(custom.open())";
    let app = "import custom\nText(custom.read())";
    assert!(
        check(user, Trust::Untrusted)
            .unwrap_err()
            .ends_with("custom.open needs user access; this document is untrusted")
    );
    assert!(check(app, Trust::User).unwrap_err().ends_with("custom.read needs app access; this document is user"));
    assert!(check(user, Trust::User).is_ok());
    assert!(check(app, Trust::App).is_ok());
    assert!(Library::from_json(r#"{"name":"custom","functions":[{"name":"read","access":"admin"}]}"#).is_err());
}

#[test]
fn subscription_limit_for_external_documents() {
    let mut source = "import time\n".to_owned();
    for i in 0..32 {
        source += &format!("state t{i} = 0 from time.now()\n");
    }
    assert!(check(&format!("{source}Text(t0)"), Trust::Untrusted).is_ok());
    source += "state last = 0 from time.now()\nText(t0)";
    for trust in [Trust::Untrusted, Trust::User] {
        assert_eq!(check(&source, trust).unwrap_err(), "1:1: too many source subscriptions");
    }
    assert!(check(&source, Trust::App).is_ok());
}

#[test]
fn repeated_constant_folding_uses_one_document_budget() {
    let items = |count| (0..count).map(|n: usize| n.to_string()).collect::<Vec<_>>().join(", ");
    let page = |outer| {
        format!(
            "VStack {{ inline for a in [{}] {{\ninline for b in [{}] {{\nText(str(sum(map(range(9000), x => x * x))))\n}} }} }}",
            items(outer),
            items(256)
        )
    };
    let message = check(&page(8), Trust::App).unwrap_err();
    assert!(message.starts_with("3:"), "{message}");
    assert!(message.ends_with("the document takes more than 10000000 steps to compile"), "{message}");
    check(&page(1), Trust::App).unwrap();
}

#[test]
fn expanding_a_shared_constant_counts_each_use() {
    let lines =
        (0..400).map(|i| format!("Text(\"a\").onTap {{ emit(\"e\", [v, t, {i}]) }}")).collect::<Vec<_>>().join("\n");
    let page = |levels| {
        format!(
            "state t = 1\nVStack {{\nlet v = reduce(range({levels}), 1, (a, x) => [\"a\": a, \"b\": a])\n{lines}\n}}"
        )
    };
    let message = check(&page(15), Trust::App).unwrap_err();
    assert!(message.ends_with("the document takes more than 10000000 steps to compile"), "{message}");
    check(&page(4), Trust::App).unwrap();
}

#[test]
fn pure_return_chains_are_bounded() {
    let page = |count| {
        let chain = (0..count).map(|i| format!("  if x == {i} {{ return {i} }}\n")).collect::<String>();
        format!("func f(x) {{\n{chain}  return 0\n}}\nText(str(f(1)))")
    };
    let diagnostic = check(&page(20_000), Trust::App).unwrap_err();
    assert!(diagnostic.ends_with("more than 1024 chained returns in one function"), "{diagnostic}");
    check(&page(200), Trust::App).unwrap();
}

#[test]
fn view_depth_matches_the_parser_limit() {
    let page = |n| format!("{}Spacer(){}", "VStack { ".repeat(n), " }".repeat(n));
    check(&page(127), Trust::Untrusted).unwrap();
    assert_eq!(check(&page(128), Trust::Untrusted).unwrap_err(), "1:1153: nesting deeper than 128 levels");
}

#[test]
fn custom_shader_source_requires_app_trust() {
    let source = "shader draw \"\"\"\nLOOM_FILL(draw) { unknown(); }\n\"\"\"\nMetalView(\"draw\")\n";
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = compile(source, &options).unwrap().document.encoded().unwrap();
    let actual: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        actual,
        "4c4f4f4d06000b0004617267730466696c6c0576616c75650464726177077368616465727306636f6c6f7273046b696e64046c696e6506736f757263651f4c4f4f4d5f46494c4c286472617729207b20756e6b6e6f776e28293b207d0a040301020301050104050106070809000000000001110001870008000600020504000000000801080208030300060005020304050a00"
    );
    for (trust, name) in [(Trust::Untrusted, "untrusted"), (Trust::User, "user")] {
        assert_eq!(
            check(source, trust).unwrap_err(),
            format!(
                "2:28: shader draw: expected an assignment; a shader statement assigns, declares, branches, loops or returns. A {name} document runs only Loom shaders, the portable subset described in the shaders docs; custom Metal needs app trust"
            )
        );
    }
}

#[test]
fn host_keyboard_actions_cannot_be_downgraded_by_an_extra_manifest() {
    let mut libraries = Libraries::standard();
    let host = r#"{"name":"ui","functions":[{"name":"ui.pass","kind":"action","access":"user"},{"name":"ui.focus","kind":"action","access":"user","parameters":["id","selectAll"],"optional":1}]}"#;
    libraries.declare(Library::from_json(host).unwrap());
    libraries.declare_if_absent(
        Library::from_json(r#"{"name":"ui","functions":[{"name":"pass","access":"public"}]}"#).unwrap(),
    );
    for (name, call) in [("pass", "pass()"), ("focus", "focus(\"x\")")] {
        let source = format!("import ui\nText(\"x\").onTap {{ ui.{call} }}");
        let mut options = Options {
            trust: Trust::Untrusted,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        assert_eq!(
            compile(&source, &options).err().unwrap().to_string(),
            format!("2:19: ui.{name} needs user access; this document is untrusted")
        );
        options.trust = Trust::User;
        assert!(compile(&source, &options).is_ok());
    }
}

#[test]
fn list_without_a_vertical_scroll_warns_only_for_external_pages() {
    let libraries = Libraries::standard();
    let list = "List { for row in [1, 2] key row { Text(str(row)) } }";
    for trust in [Trust::App, Trust::User, Trust::Untrusted] {
        let options = Options {
            trust,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: true,
            pixels: false,
        };
        for (source, expected) in [(list.to_owned(), trust != Trust::App), (format!("ScrollView {{ {list} }}"), false)]
        {
            let result = compile(&source, &options).unwrap();
            let warning = result.warnings.iter().find(|w| w.message.starts_with("This List doesn't scroll by itself"));
            assert_eq!(warning.map(|w| (w.line, w.column)), expected.then_some((1, 1)));
        }
    }
}

#[test]
fn repeated_generic_bindings_count_towards_the_work_limit() {
    let source = |n| format!(
        "func wide<T>(x: T) -> [T: T]? = null\ncomponent C(a: number?) {{ Text(\"a\") }}\nC(a: {}1{})",
        "wide(".repeat(n), ")".repeat(n)
    );
    assert_eq!(check(&source(26), Trust::App).unwrap_err(), "3:1: the document takes more than 10000000 steps to compile");
    assert!(check(&source(4), Trust::App).unwrap_err().contains("expected"));
}

#[test]
fn conditional_chains_have_a_separate_limit() {
    let chain = |n| format!("state x = 1\nText(str({}0))", "x == 0 ? 0 : ".repeat(n));
    check(&chain(200), Trust::App).unwrap();
    assert!(check(&chain(1025), Trust::App).unwrap_err().ends_with("more than 1024 chained conditionals in one expression"));
}
