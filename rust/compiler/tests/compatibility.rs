#![forbid(unsafe_code)]

use loom_compiler::{Document, ModuleSource, NodeKind, Options, PropKey, Trust, compile, libraries::Libraries};

fn compile_page(source: &str) -> Result<Document, String> {
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile(source, &options).map(|c| c.document).map_err(|e| e.to_string())
}

#[test]
fn recursive_components_finish_reading_the_visible_branch_before_checking_it() {
    for body in [
        r#"if n > 0 { Text("\(n)") Steps(n - 1) }"#,
        r#"if n == 0 { Text("0") } else { Text("\(n)") Steps(n - 1) }"#,
    ] {
        compile_page(&format!("component Steps(n) {{ {body} }}\nVStack {{ Steps(3) }}")).unwrap();
    }
}

#[test]
fn mutable_local_shadows_state_for_indexed_writes() {
    for before in ["", "await time.sleep(1)\n"] {
        let page = format!("import time\nstate items = [1]\nButton(\"Go\") {{ var items = [0]\n{before}items[0] = 2 }}");
        assert!(compile_page(&page).unwrap_err().ends_with("items is a local var here; assign it a new value with ="));
    }
}

#[test]
fn local_references_use_canonically_equivalent_names() {
    for (name, use_name) in [("café", "cafe\u{301}"), ("cafe\u{301}", "café"), ("K", "K"), ("K", "K")] {
        let source = format!(
            "func next({name}) {{ let twice = {use_name} * 2\nreturn twice + {name} }}\ncomponent Shown({name}) {{ let last = {use_name}\nText(str(next(last))) }}\nShown({name}: 5)"
        );
        compile_page(&source).unwrap();
    }
}

#[test]
fn member_completion_reports_declared_fields_and_cases() {
    assert_eq!(
        compile_page("type Item { title: string }\nstate item: Item = [\"title\": \"Hi\"]\nText(item.@loomCompleteMember)").unwrap_err(),
        r#"TypeCompletion(fields: [("title", "string")], isEnum: false)"#
    );
    assert_eq!(
        compile_page("enum Tab { all, unread }\nstate tab: Tab = .@loomCompleteMember\nText(tab)").unwrap_err(),
        r#"TypeCompletion(fields: [("all", "Tab"), ("unread", "Tab")], isEnum: true)"#
    );
}

#[test]
fn field_events_and_id_follow_the_one_input_across_component_copies() {
    let page = compile_page(r#"
        state name = ""
        state count = 0
        component Named(title) { VStack { Text(title) Text("label") TextField(text: $name) } }
        VStack { Named("a").id("input").onChange { count += 1 } Named("a") Named("a").onFocus { count = 0 } }
    "#).unwrap();
    let inputs: Vec<_> = page.nodes.iter().filter(|n| n.kind == NodeKind::TextField).collect();
    assert_eq!(inputs.len(), 3);
    let has = |index: usize, key| inputs[index].props.iter().any(|p| p.key == key);
    assert!(has(0, PropKey::Id));
    assert!(has(0, PropKey::OnChange));
    assert!(!has(1, PropKey::OnChange));
    assert!(!has(1, PropKey::OnFocus));
    assert!(has(2, PropKey::OnFocus));
}

#[test]
fn typed_action_arguments_are_checked_at_the_call() {
    let source = r#"type Item { title: string }
state title = ""
func open(item: Item) { title = item.title }
async func load(item: Item) { title = item.title }
on go() { open(["title": "One"]); await load(2) }
Text(title)"#;
    assert_eq!(compile_page(source).unwrap_err(), "5:35: expected Item, got int");
}

#[test]
fn dictionary_member_type_follows_the_value_and_optional_container() {
    for member in ["first", "last", "count", "isEmpty"] {
        let source = format!("state data: [string: string]? = nil\nfunc read(d: [string: string]?) -> string = d.{member}\nText(read(data))");
        assert_eq!(compile_page(&source).unwrap_err(), "2:6: expected string, got string?");
    }
}

#[test]
fn module_duplicates_point_to_the_declaration_and_entry_names_use_their_own_namespaces() {
    let imported = |source: &str, module: &str| {
        let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource { id: path.to_string(), text: module.to_string() });
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: Some(&resolver),
            source_id: None,
            lints: false,
            pixels: false,
        };
        compile(&format!("import \"./shared.loom\"\n{source}"), &options).map(|_| ())
    };
    let label = r#"component Label(text) { Text(text) }"#;
    let error = imported("state query = 0\nstate query = 1\nText(query)", label).unwrap_err();
    assert_eq!(error.to_string(), "3:7: duplicate state query");
    imported("state total = 2\nfunc total(items) = count(items)\nText(str(total) + str(total([1])))", label).unwrap();
    let error = imported("Label(1)", &format!("{label}\nlet inset = 4\nlet inset = 8")).unwrap_err();
    assert_eq!(error.to_string(), "3:5: duplicate declaration inset");
    assert_eq!(error.file.as_deref(), Some("./shared.loom"));
}

#[test]
fn asynchronous_writes_use_the_same_type_checks_as_inline_actions() {
    let conditional = r#"import api
state n: int = 0
Button("Go") {
    n = n == 0 ? await api.fetch(1) : "bad"
}"#;
    assert_eq!(compile_page(conditional).unwrap_err(), "4:5: expected int, got string");
    for statement in [r#"values.append("no")"#, r#"values[0] = "no""#, r#"n += "no""#] {
        let source = format!("state values: [int] = [0]\nstate n: int = 0\nasync func wait() {{ n = 0 }}\non go() {{ await wait(); {statement} }}\nText(n)");
        assert!(compile_page(&source).unwrap_err().ends_with("expected int, got string"));
    }
}

#[test]
fn nested_module_types_and_function_bodies_use_their_defining_module() {
    let resolver = |path: &str, _: Option<&str>| Ok(ModuleSource {
        id: path.to_owned(),
        text: match path {
            "./wrong.loom" => "type Item { n: int }\nlet bad: Item = [\"title\": 42]",
            "./status.loom" => "export enum Status { idle, done(string) }",
            "./base.loom" => "func shout(value) { upper(value) }",
            _ => "import \"./base.loom\"\nfunc heading(value) { shout(value) }",
        }.to_string(),
    });
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: Some(&resolver),
        source_id: None,
        lints: false,
        pixels: false,
    };
    let e = compile("import \"./wrong.loom\"\nText(str(bad))", &options).err().unwrap();
    assert_eq!(e.file.as_deref(), Some("./wrong.loom"));
    assert_eq!(e.message, "unknown field title on Item");
    let source = r#"import ui from "./status.loom"
import "./heading.loom"
state status: ui.Status = ui.Status.done("ok")
Text(match(status, ui.Status.done, value => heading(value), "fallback")).frame(width: 50).padding(2)"#;
    assert!(compile(source, &options).unwrap().warnings.is_empty());
}

#[test]
fn modifier_warnings_keep_their_prelude_section_and_location() {
    let prelude = loom_compiler::Prelude::parse(r#"component Badge(on) { if on { Rect() } else { Circle() } }
component Tile(on) {
    ZStack { Badge(on: on).margin(4) }
}
//@family chat
component Dot(on) {
    ZStack { Badge(on: on).id("dot"); Rect().frame(width: 6, height: 6).padding(3) }
}"#).unwrap();
    let options = Options {
        trust: Trust::App,
        prelude: Some(&prelude),
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    let source = "state on = true\nVStack { Tile(on: on); Tile(on: on); Dot(on: on); Dot(on: !on) }";
    let result = compile(source, &options).unwrap();
    let sites: Vec<_> = result.warnings.iter().map(|w| (w.file.as_deref(), w.line, w.column)).collect();
    assert_eq!(sites, [(Some("prelude"), 3, 14), (Some("prelude/chat"), 2, 14), (Some("prelude/chat"), 2, 73)]);
}
