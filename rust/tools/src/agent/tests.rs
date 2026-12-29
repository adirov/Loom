use super::*;
const HOME: &str = "import shop\nstate count = 1\nVStack {\n    PriceTag(label: \"Tea\")\n    Text(l10n(\"Cart.Title\")).id(\"title\").padding(8)\n    Button(\"Buy\") { shop.buy(\"tea\") }\n}\n";

struct Repo(PathBuf);

impl Repo {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("loom-agent-{}-{name}", std::process::id()));
        let screens = root.join("packages/Shop/Sources/ShopUI/Loom");
        fs::create_dir_all(&screens).unwrap();
        fs::write(screens.join("shop.home.loom"), HOME).unwrap();
        fs::write(screens.join("shop.empty.loom"), "Text(\"Nothing here\")\n").unwrap();
        fs::create_dir(root.join("overrides")).unwrap();
        fs::write(
            root.join("overrides/shop.empty.loom"),
            "Text(\"Changed\")\n",
        )
        .unwrap();
        fs::write(root.join("profile.json"),r#"{"name":"Shop","docs":{"checkout":"checkout.md"},"prelude":"prelude.loom","libraries":["shop.json"],"contracts":"contracts.json"}"#).unwrap();
        fs::write(root.join("contracts.json"),r#"{"version":1,"contracts":{"PriceTag":{"component":"PriceTag","family":"shop","parameters":["label"],"summary":"Price","sample":"label: \"Tea\"","version":1}}}"#).unwrap();
        fs::write(
            root.join("prelude.loom"),
            "let pageInset = 16\ncomponent PriceTag(label) { Text(label) }\n",
        )
        .unwrap();
        fs::write(
            root.join("checkout.md"),
            "# Checkout guide\n\nShow the currency.\n",
        )
        .unwrap();
        fs::write(root.join("shop.json"),r#"{"name":"shop","summary":"Shop helpers.","functions":[{"name":"shop.buy","parameters":["id"],"kind":"action","access":"user","optional":0,"summary":"Buys an item."},{"name":"shop.refund","parameters":["id"],"kind":"action","access":"app","optional":0,"summary":"Returns an item."}]}"#).unwrap();
        Self(root)
    }
    fn tool(&self, name: &str, args: &str) -> Value {
        let (text, ok) = command(
            "tool",
            &[
                format!("loom_{name}"),
                args.into(),
                "--repo".into(),
                self.0.display().to_string(),
                "--overrides".into(),
                self.0.join("overrides").display().to_string(),
                "--profile".into(),
                self.0.display().to_string(),
            ],
        )
        .unwrap();
        let value = json::parse(&text).unwrap();
        assert_eq!(value.field("ok"), &Value::Bool(ok));
        value
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

#[test]
fn portable_tools_publish_requirements() {
    let all = schemas(" Host topics: checkout (Checkout guide).");
    let tools = all.as_list().unwrap();
    let get = |name: &str| {
        tools
            .iter()
            .find(|v| v.string("name") == Some(name))
            .unwrap()
    };
    assert!(
        get("loom_docs")
            .string("description")
            .unwrap()
            .ends_with("Host topics: checkout (Checkout guide).")
    );
    let check = get("loom_check").field("input_schema");
    assert_eq!(
        check.field("properties").field("fix").string("type"),
        Some("boolean")
    );
    let read = get("loom_read_screen").field("input_schema");
    assert_eq!(read.field("required"), &list(["id"].into_iter()));
    assert_eq!(
        read.field("properties").field("id").string("type"),
        Some("string")
    );
    assert_eq!(
        get("loom_write_screen")
            .field("input_schema")
            .field("required"),
        &list(["id", "source"].into_iter())
    );
    assert_eq!(
        get("loom_write_components")
            .field("input_schema")
            .field("required"),
        &list(["source"].into_iter())
    );
    assert_eq!(
        get("loom_previews").field("input_schema").field("required"),
        &list(["variants"].into_iter())
    );
    assert!(tools.iter().any(|tool| tool.string("name") == Some("loom_render")));
}

#[test]
fn previews_are_routed_to_the_desktop_renderer() {
    let repo = Repo::new("previews-route");
    let result = repo.tool(
        "previews",
        r#"{"screen":"shop.home","variants":[{"label":"Day","theme":"light"}]}"#,
    );
    let error = result.string("error").unwrap();
    assert!(error.contains("desktop-tools"), "{error}");
    assert!(!error.contains("unavailable on this host"), "{error}");
}

#[test]
fn render_returns_a_png_and_tree_from_shot() {
    let repo = Repo::new("render-route");
    let result = repo.tool(
        "render",
        r##"{"source":"Rect().fill(\"#dc4242\").fillWidth().fillHeight()","width":24,"height":18,"theme":"dark"}"##,
    );
    assert_eq!(result.field("ok"), &Value::Bool(true), "{result:?}");
    let images = result.field("images").as_list().unwrap();
    assert_eq!(images.len(), 1);
    assert!(
        images[0]
            .string("base64")
            .unwrap()
            .starts_with("iVBORw0KGgo")
    );
    assert!(result.contains("tree"));
    assert_eq!(result.integer("width"), Some(48));
    assert_eq!(result.integer("height"), Some(36));
    assert_eq!(result.string("theme"), Some("dark"));
}

#[test]
fn render_rejects_missing_or_ambiguous_source() {
    let repo = Repo::new("render-errors");
    assert_eq!(repo.tool("render", "{}").string("error"), Some("loom_render needs source or id"));
    assert_eq!(
        repo.tool("render", r#"{"id":"shop.home","source":"Text(\"Hello\")"}"#).string("error"),
        Some("pass source or id, not both")
    );
}

#[test]
fn docs_reference_includes_the_user_library_before_the_host_vocabulary() {
    let repo = Repo::new("reference");
    let path = repo.0.join("overrides/components.loom");
    let read = || repo.tool("docs", r#"{"topic":"reference"}"#);
    let plain = read();
    let initial = plain.string("text").unwrap();
    assert!(initial.contains("## Prelude components\n\n- `PriceTag(label)`"));
    assert!(!initial.contains("## User components"));
    assert!(initial.contains("## Theme colour tokens"));
    assert!(initial.contains("## Font styles"));

    let source =
        "component Tag(title, size = 2) { Text(title) }\ncomponent Badge() { Text(\"Saved\") }\n";
    let saved = format!("\u{feff}{source}");
    fs::write(&path, &saved).unwrap();
    let result = read();
    let text = result.string("text").unwrap();
    let section =
        format!("## User components\n\n- `Tag(title, size)`\n- `Badge()`\n\n```\n{source}```\n\n");
    assert!(text.contains(&section));
    assert!(text.find("## Prelude components") < text.find(&section));
    assert!(text.find(&section) < text.find("## Theme colour tokens"));
    assert_eq!(text.replace(&section, ""), initial);
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
}

#[test]
fn docs_reference_pages_include_the_user_library() {
    let repo = Repo::new("reference-pages");
    let path = repo.0.join("overrides/components.loom");
    let source = format!("component Tag() {{ Text(\"{}\") }}\n", "x".repeat(14000));
    fs::write(&path, &source).unwrap();
    let first = repo.tool("docs", r#"{"topic":"reference"}"#);
    let second = repo.tool("docs", r#"{"topic":"reference 2"}"#);
    assert!(
        first
            .string("text")
            .unwrap()
            .starts_with("reference: part 1 of ")
    );
    assert!(
        second
            .string("text")
            .unwrap()
            .starts_with("reference: part 2 of ")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn reads_overrides_but_preserves_bundled_state_contracts() {
    let repo = Repo::new("read");
    let found = repo.tool("list_screens", "{}");
    assert_eq!(
        found.field("screens"),
        &json::parse(
            r#"[{"id":"shop.empty","origin":"override"},{"id":"shop.home","origin":"bundled"}]"#
        )
        .unwrap()
    );
    let home = repo.tool("read_screen", r#"{"id":"shop.home"}"#);
    assert_eq!(home.string("source"), Some(HOME));
    assert_eq!(
        home.field("contract"),
        &json::parse(r#"[{"name":"count","initial":1}]"#).unwrap()
    );
    assert_eq!(
        repo.tool("read_screen", r#"{"id":"shop.empty"}"#)
            .string("source"),
        Some("Text(\"Changed\")\n")
    );
    assert_eq!(
        repo.tool("read_screen", r#"{"id":"shop.gone"}"#)
            .string("error"),
        Some("unknown screen shop.gone; see loom_list_screens")
    );
    assert_eq!(
        repo.tool("read_screen", r#"{"id":7}"#).string("error"),
        Some("missing id")
    );
    assert_eq!(
        repo.tool("unknown", "[]").string("error"),
        Some("arguments must be a JSON object")
    );
    assert!(
        repo.tool("unknown", "{}")
            .string("error")
            .unwrap()
            .starts_with("unknown tool loom_unknown; tools: loom_docs")
    );
}

#[test]
fn screen_files_drop_one_leading_utf8_signature() {
    let repo = Repo::new("screen-bom");
    let bundled = repo
        .0
        .join("packages/Shop/Sources/ShopUI/Loom/shop.home.loom");
    let changed = repo.0.join("overrides/shop.home.loom");
    let args = r#"{"id":"shop.home"}"#;
    let original = repo.tool("read_screen", args);
    fs::write(&bundled, format!("\u{feff}{HOME}")).unwrap();
    assert_eq!(repo.tool("read_screen", args), original);
    assert_eq!(
        repo.tool("check", args).field("state"),
        &list(["count"].into_iter())
    );

    let source = "state count = 2\r\nText(\"a\u{feff}b\")\r\n";
    fs::write(&changed, format!("\u{feff}{source}")).unwrap();
    let result = repo.tool("read_screen", args);
    assert_eq!(result.string("source"), Some(source));
    assert_eq!(result.field("contract"), original.field("contract"));

    fs::write(&changed, "\u{feff}\u{feff}Text(1)").unwrap();
    assert_eq!(
        repo.tool("read_screen", args).string("source"),
        Some("\u{feff}Text(1)")
    );
    assert!(repo.tool("check", args).contains("errors"));
    assert!(
        repo.tool("check", r#"{"source":"\ufeffText(1)"}"#)
            .contains("errors")
    );
}

#[test]
fn text_edits_match_whole_characters_and_keep_untouched_bytes() {
    let repo = Repo::new("edit-text");
    let path = repo.0.join("overrides/shop.empty.loom");
    fs::write(&path, "Text(\"a\u{301} Cafe\u{301} 뒤\")\r\n").unwrap();
    let args = r#"{"id":"shop.empty","edits":[{"old":"Café","new":"茶"},{"old":"뒤","new":"요"}]}"#;
    let result = repo.tool("edit_screen", args);
    assert_eq!(result.integer("version"), Some(2), "{result:?}");
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "Text(\"a\u{301} 茶 요\")\r\n"
    );
    let check = r#"{"id":"shop.empty","edits":[{"old":"á","new":"B"}]}"#;
    assert!(
        repo.tool("check", check)
            .string("diff")
            .unwrap()
            .contains("+Text(\"B 茶 요\")")
    );
}

#[test]
fn ambiguous_partial_and_equivalent_edits_leave_history_untouched() {
    let repo = Repo::new("edit-ambiguous");
    let path = repo.0.join("overrides/shop.empty.loom");
    for (text, old, new, error) in [
        ("Café Cafe\u{301}", "Café", "Tea", "occurs more than once"),
        ("ééé", "e\u{301}é", "x", "occurs more than once"),
        ("aaa", "aa", "x", "occurs more than once"),
        ("a\u{301}", "a", "x", "not in the screen"),
        ("👩‍💻", "👩", "x", "not in the screen"),
        ("Café", "Café", "Cafe\u{301}", "the edits change nothing"),
    ] {
        let source = format!("Text(\"{text}\")");
        fs::write(&path, &source).unwrap();
        let args = format!(r#"{{"id":"shop.empty","edits":[{{"old":"{old}","new":"{new}"}}]}}"#);
        assert!(
            failure(&repo, "edit_screen", &args).contains(error),
            "{text}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        assert!(!path.with_extension("loom.history").exists());
    }
}

#[test]
fn check_compiler_errors_edits_and_missing_state() {
    let repo = Repo::new("check");
    let check = |text: &str| repo.tool("check", text);
    let good = check(&format!("{{\"source\":{}}}", docs::quote(HOME)));
    assert!(!good.contains("errors"), "{good:?}");
    assert_eq!(good.field("state"), &list(["count"].into_iter()));
    assert!(good.integer("nodes").unwrap() > 0);
    let broken = check(r#"{"source":"VStack {\r\n    Text(missing)\r\n}\r\n"}"#);
    let issue = &broken.field("errors").as_list().unwrap()[0];
    assert_eq!(issue.integer("line"), Some(2));
    assert_eq!(issue.string("text"), Some("    Text(missing)"));
    assert!(
        check(r#"{"source":"import shop\nButton(\"No\") { shop.refund(\"tea\") }\n"}"#)
            .contains("errors")
    );
    let result = check(r#"{"id":"shop.home","source":"Text(\"Tea\")\n"}"#);
    assert_eq!(result.string("contract"), Some("missing state: count"));
    assert!(result.string("diff").unwrap().contains("+Text(\"Tea\")"));
    let result = check(r#"{"id":"shop.home","edits":[{"old":"\"Tea\"","new":"\"Coffee\""}]}"#);
    assert!(!result.contains("errors"));
    assert!(
        result
            .string("diff")
            .unwrap()
            .contains("+    PriceTag(label: \"Coffee\")")
    );
    assert_eq!(
        fs::read_to_string(
            repo.0
                .join("packages/Shop/Sources/ShopUI/Loom/shop.home.loom")
        )
        .unwrap(),
        HOME
    );
    assert_eq!(
        check(r#"{"source":true}"#).string("error"),
        Some("missing source")
    );
    assert_eq!(
        check(r#"{"id":"shop.home","edits":"x"}"#).string("error"),
        Some("edits is a list of {\"old\": text, \"new\": text}")
    );
    assert_eq!(
        check(r#"{"id":"shop.home","edits":[{"old":"absent"}]}"#).string("error"),
        Some(
            "edit 1: old text is not in the screen; copy it exactly from loom_read_screen, including spaces"
        )
    );
    assert_eq!(
        check(r#"{"id":"shop.gone","source":"Text(\"Tea\")"}"#).string("error"),
        Some("no screen shop.gone")
    );
}

#[test]
fn check_uses_the_current_screen_when_source_is_absent() {
    let repo = Repo::new("check-current");
    let check = |text: &str| repo.tool("check", text);
    let home = check(r#"{"id":"shop.home"}"#);
    assert_eq!(home.field("state"), &list(["count"].into_iter()));
    assert!(!home.contains("diff"));

    let path = repo.0.join("overrides/shop.empty.loom");
    let source = "state price = 3\nText(price)\n";
    fs::write(&path, source).unwrap();
    let current = check(r#"{"id":"shop.empty"}"#);
    assert_eq!(current.field("state"), &list(["price"].into_iter()));
    assert!(!current.contains("diff"));
    for id in ["shop.gone", "../secret"] {
        let missing = check(&format!(r#"{{"id":"{id}"}}"#));
        assert_eq!(missing.string("error"), Some("missing source"));
    }
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn check_prefers_edits_then_even_an_empty_source_over_the_screen() {
    let repo = Repo::new("check-empty");
    let empty = repo.tool("check", r#"{"id":"shop.empty","source":""}"#);
    let errors = empty.field("errors").as_list().unwrap();
    assert_eq!(errors[0].string("message"), Some("no views"));
    let edited = repo.tool(
        "check",
        r#"{"id":"shop.empty","source":"","edits":[{"old":"Changed","new":"Edited"}]}"#,
    );
    assert!(edited.string("diff").unwrap().contains("+Text(\"Edited\")"));
    assert_eq!(
        fs::read_to_string(repo.0.join("overrides/shop.empty.loom")).unwrap(),
        "Text(\"Changed\")\n"
    );
}

#[test]
fn check_prefers_local_modules_and_keeps_bundled_imports_for_the_contract() {
    let repo = Repo::new("check-local-module");
    let folder = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let overrides = repo.0.join("overrides");
    let bundled = "import \"./parts.loom\"\nstate count = 1\nOld()";
    fs::write(folder.join("shop.home.loom"), bundled).unwrap();
    fs::write(folder.join("parts.loom"), "component Old() { Text(1) }").unwrap();
    let local = overrides.join("parts.loom");
    fs::write(&local, "component Badge() { Text(2) }").unwrap();
    let screen = overrides.join("shop.home.loom");
    let source = "import \"./parts.loom\"\nBadge().keyframes(opacity: [1, 0], duration: 0.2)";
    fs::write(&screen, source).unwrap();
    let current = repo.tool("check", r#"{"id":"shop.home"}"#);
    assert_eq!(current.string("contract"), Some("missing state: count"));
    let fixed = repo.tool("check", r#"{"id":"shop.home","fix":true}"#);
    assert_eq!(fixed.integer("nodes"), Some(1));
    assert_eq!(fixed.field("repaired").as_list().unwrap().len(), 1);
    assert_eq!(fs::read_to_string(screen).unwrap(), source);

    let check_old = || {
        repo.tool(
            "check",
            &format!(r#"{{"id":"shop.home","source":{}}}"#, docs::quote(bundled)),
        )
    };
    assert!(check_old().contains("errors"));
    fs::remove_file(local).unwrap();
    assert_eq!(check_old().integer("nodes"), Some(1));
}

#[test]
fn check_resolves_nested_local_imports_without_falling_back_on_invalid_files() {
    let repo = Repo::new("check-nested-module");
    let folder = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let local = repo.0.join("overrides/parts");
    fs::create_dir(folder.join("parts")).unwrap();
    fs::create_dir(&local).unwrap();
    fs::write(
        folder.join("parts/card.loom"),
        "import \"./badge.loom\"\ncomponent Card() { Badge() }",
    )
    .unwrap();
    let badge = local.join("badge.loom");
    let module = "component Badge() { Text(2) }";
    fs::write(&badge, module).unwrap();
    let check = || {
        repo.tool(
            "check",
            r#"{"id":"shop.empty","source":"import \"./parts/card.loom\"\nCard()"}"#,
        )
    };
    assert_eq!(check().integer("nodes"), Some(1));
    fs::write(folder.join("parts/badge.loom"), module).unwrap();
    fs::write(&badge, [0xff]).unwrap();
    assert!(check().contains("errors"));
    fs::write(&badge, vec![b' '; (1 << 20) + 1]).unwrap();
    assert!(check().contains("errors"));
    #[cfg(unix)]
    {
        fs::remove_file(&badge).unwrap();
        let outside = repo.0.join("outside.loom");
        fs::write(&outside, module).unwrap();
        std::os::unix::fs::symlink(outside, badge).unwrap();
        assert!(check().contains("errors"));
    }
}

#[test]
fn check_uses_user_components_in_edits_and_repair_passes() {
    let repo = Repo::new("check-components");
    let path = repo.0.join("overrides/components.loom");
    let library = "component Offer(label) { PriceTag(label: label) }";
    fs::write(&path, library).unwrap();
    let result = repo.tool(
        "check",
        r#"{"id":"shop.home","edits":[{"old":"PriceTag","new":"Offer"}]}"#,
    );
    assert_eq!(result.field("state"), &list(["count"].into_iter()));
    let source = r#"Offer(label: "Tea").keyframes(opacity: [1, 0], duration: 0.2)"#;
    let fixed = repo.tool(
        "check",
        &format!(r#"{{"source":{},"fix":true}}"#, docs::quote(source)),
    );
    assert_eq!(fixed.integer("nodes"), Some(1));
    assert_eq!(fixed.field("repaired").as_list().unwrap().len(), 1);
    assert_eq!(fixed.field("findings"), &Value::list(vec![]));
    assert_eq!(fs::read_to_string(path).unwrap(), library);
}

#[test]
fn check_keeps_the_bundled_contract_independent_of_user_components() {
    let repo = Repo::new("check-base");
    let path = repo.0.join("overrides/components.loom");
    fs::write(&path, "component PriceTag() { Text(\"Sale\") }").unwrap();
    let result = repo.tool("check", r#"{"id":"shop.home","source":"PriceTag()"}"#);
    assert_eq!(result.string("contract"), Some("missing state: count"));
    fs::write(path, "component Broken() {").unwrap();
    let broken = repo.tool("check", r#"{"source":"Text(1)"}"#);
    let issue = &broken.field("errors").as_list().unwrap()[0];
    assert!(issue.string("message").unwrap().contains("never closed"));
    let both = repo.tool("check", r#"{"source":"Price("}"#);
    let issue = &both.field("errors").as_list().unwrap()[0];
    assert_eq!(issue.string("message"), Some("expected an expression"));
}

#[test]
fn check_fix_returns_the_repaired_override_without_installing_it() {
    let repo = Repo::new("check-fix");
    let path = repo.0.join("overrides/shop.home.loom");
    let fade = HOME.replace(".padding(8)", ".keyframes(opacity: [1, 0], duration: 0.2)");
    fs::write(&path, &fade).unwrap();
    let before = repo.tool("check", r#"{"id":"shop.home"}"#);
    let warnings = before.field("findings").as_list().unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].string("file"), Some("shop.home.loom"));
    assert_eq!(warnings[0].field("line"), &Value::Int(5));
    assert_eq!(warnings[0].field("repairable"), &Value::Bool(true));
    assert!(!before.contains("repaired"));

    let fixed = repo.tool("check", r#"{"id":"shop.home","fix":true}"#);
    let after = fade.replace(".keyframes", ".opacity(0).keyframes");
    assert_eq!(fixed.string("source"), Some(after.as_str()));
    assert_eq!(fixed.field("repaired"), before.field("findings"));
    assert_eq!(fixed.field("findings"), &Value::list(vec![]));
    assert_eq!(
        fixed.string("diff").unwrap(),
        crate::diff::short(&fade, &after, "shop.home.loom")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), fade);
}

#[test]
fn check_fix_reports_only_repairs_to_the_proposal_even_on_errors() {
    let repo = Repo::new("check-fix-unchanged");
    for source in ["Text(\"New\")", "MissingView()"] {
        let args = format!(
            r#"{{"id":"shop.empty","source":{},"fix":true}}"#,
            docs::quote(source)
        );
        let report = repo.tool("check", &args);
        assert_eq!(report.string("source"), Some(source));
        assert_eq!(report.string("diff"), Some(""));
        assert_eq!(report.field("repaired"), &Value::list(vec![]));
        assert_eq!(report.contains("errors"), source == "MissingView()");
    }
}

#[test]
fn graph_follows_user_components_into_the_profile() {
    let repo = Repo::new("graph-components");
    let path = repo.0.join("overrides/components.loom");
    let library = "component Offer(label) { PriceTag(label: label) }\n";
    fs::write(&path, library).unwrap();
    fs::write(
        repo.0.join("overrides/shop.empty.loom"),
        "Offer(label: \"Tea\")",
    )
    .unwrap();
    let graph = |args: &str| repo.tool("graph", args);
    let screen = graph(r#"{"query":"shop.empty"}"#);
    assert_eq!(
        screen.field("components"),
        &list(["Offer", "PriceTag"].into_iter())
    );
    let hits = graph(r#"{"query":"Offer"}"#);
    assert_eq!(hits.integer("scanned"), Some(2));
    assert!(!hits.contains("errors"));
    let users = hits.field("users").as_list().unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].string("screen"), Some("shop.empty"));
    assert_eq!(users[0].field("edges"), &list(["components"].into_iter()));
    assert_eq!(fs::read_to_string(path).unwrap(), library);
}

#[test]
fn graph_follows_the_user_definition_when_it_replaces_a_profile_component() {
    let repo = Repo::new("graph-shadow");
    fs::write(
        repo.0.join("overrides/components.loom"),
        "component Badge(label) { Text(label) }\ncomponent PriceTag(label) { Badge(label: label) }",
    )
    .unwrap();
    let result = repo.tool("graph", r#"{"query":"shop.home"}"#);
    assert_eq!(
        result.field("components"),
        &list(["Badge", "PriceTag"].into_iter())
    );
}

#[test]
fn graph_reports_broken_user_components_for_the_requested_page() {
    let repo = Repo::new("graph-broken");
    fs::write(
        repo.0.join("overrides/components.loom"),
        "component Broken() {",
    )
    .unwrap();
    let graph = |args: &str| repo.tool("graph", args);
    assert!(graph(r#"{"query":"shop.home"}"#).contains("error"));
    let page = graph(r#"{"query":"Broken","offset":1}"#);
    assert_eq!(page.integer("scanned"), Some(1));
    assert_eq!(page.integer("errors"), Some(1));
    assert_eq!(page.field("unavailable"), &list(["shop.home"].into_iter()));
    let empty = graph(r#"{"query":"Broken","offset":2}"#);
    assert_eq!(empty.integer("scanned"), Some(0));
    assert!(!empty.contains("errors"));
}

#[test]
fn graph_cursor_checks_type_and_range() {
    let repo = Repo::new("graph");
    let graph = |args: &str| repo.tool("graph", args);
    let home = graph(r#"{"query":"shop.home"}"#);
    assert_eq!(home.field("components"), &list(["PriceTag"].into_iter()));
    assert_eq!(home.field("actions"), &list(["shop.buy"].into_iter()));
    let users = graph(r#"{"query":"PriceTag"}"#);
    assert_eq!(
        users.field("users").as_list().unwrap()[0].string("screen"),
        Some("shop.home")
    );
    let offset = |n| graph(&format!(r#"{{"query":"PriceTag","offset":{n}}}"#));
    for (n, scanned) in [("0", 2), ("1", 1), ("1.0", 1), ("1000000", 0)] {
        assert_eq!(offset(n).integer("scanned"), Some(scanned))
    }
    for n in [
        "true", "false", "1.5", "-1", "1000001", "\"1\"", "null", "[1]",
    ] {
        assert_eq!(
            offset(n).string("error"),
            Some("offset must be a whole number")
        )
    }
    assert_eq!(
        graph(r#"{"query":"PriceTag","limit":true}"#).string("error"),
        Some("limit must be a whole number")
    )
}

#[test]
fn screen_ids_and_modules_cannot_leave_source_folders() {
    let repo = Repo::new("paths");
    let folder = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    fs::write(repo.0.join("secret.loom"), "Text(\"secret\")").unwrap();
    fs::write(
        folder.parent().unwrap().join("secret.loom"),
        "component Secret() { Text(\"secret\") }",
    )
    .unwrap();
    fs::write(
        folder.join("shop.parts.loom"),
        "component Part() { Text(\"part\") }",
    )
    .unwrap();
    fs::write(
        repo.0.join("overrides/components.loom"),
        "component Extra() { Text(\"extra\") }",
    )
    .unwrap();
    for id in [
        "../secret",
        "../../secret",
        "..",
        "/secret",
        "a/../../secret",
        r"..\secret",
        "components",
        repo.0.join("secret").to_str().unwrap(),
    ] {
        let args = format!(r#"{{"id":{},"source":"Text(\"a\")"}}"#, docs::quote(id));
        assert_eq!(
            repo.tool("read_screen", &args).string("error"),
            Some(format!("unknown screen {id}; see loom_list_screens").as_str())
        );
        assert_eq!(
            repo.tool("check", &args).string("error"),
            Some(format!("no screen {id}").as_str())
        )
    }
    let broken = repo.tool("check", r#"{"id":"../secret","source":"Text("}"#);
    assert!(broken.contains("errors"));
    assert!(!broken.contains("diff"));
    let check = |name: &str, path: &str| {
        repo.tool(
            "check",
            &format!(
                r#"{{"id":"shop.home","source":"import \"{path}\"\nstate count = 1\n{name}()\n"}}"#
            ),
        )
    };
    assert!(!check("Part", "./shop.parts.loom").contains("errors"));
    let escaped = check("Secret", "../secret.loom");
    assert!(
        escaped.field("errors").as_list().unwrap()[0]
            .string("message")
            .unwrap()
            .contains("module path leaves the source directory")
    );
    fs::write(
        folder.join("shop.large.loom"),
        format!("Text(\"{}\")", "a".repeat(1 << 20)),
    )
    .unwrap();
    assert_eq!(
        repo.tool("read_screen", r#"{"id":"shop.large"}"#)
            .string("error"),
        Some("no screen shop.large")
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(repo.0.join("secret.loom"), folder.join("shop.link.loom"))
            .unwrap();
        assert_eq!(
            repo.tool("read_screen", r#"{"id":"shop.link"}"#)
                .string("error"),
            Some("no screen shop.link")
        );
        std::os::unix::fs::symlink(
            folder.parent().unwrap().join("secret.loom"),
            folder.join("escape.loom"),
        )
        .unwrap();
        assert!(check("Secret", "./escape.loom").contains("errors"));
    }
}

fn failure(repo: &Repo, name: &str, args: &str) -> String {
    let value = repo.tool(name, args);
    assert_eq!(value.field("ok"), &Value::Bool(false), "{name} {args}");
    value.string("error").unwrap().to_owned()
}

fn written(repo: &Repo, id: &str) -> Option<String> {
    fs::read_to_string(repo.0.join(format!("overrides/{id}.loom"))).ok()
}

#[test]
fn write_edit_and_revert_screen() {
    let repo = Repo::new("write");
    let coffee = HOME.replace("\"Tea\"", "\"Coffee\"");
    let args = crate::protocol::encode(&object([
        ("id", Value::string("shop.home")),
        ("source", Value::string(&coffee)),
        ("request", Value::string("switch to coffee")),
    ]));
    let done = repo.tool("write_screen", &args);
    assert_eq!(done.integer("version"), Some(1));
    assert_eq!(done.integer("versions"), Some(2));
    assert_eq!(done.field("canUndo"), &Value::Bool(true));
    assert_eq!(done.field("canRedo"), &Value::Bool(false));
    assert_eq!(done.string("renderCheck"), Some("skipped"));
    assert_eq!(
        done.string("note"),
        Some("Render check did not run on this platform.")
    );
    assert!(done.string("diff").unwrap().contains("\"Coffee\""));
    assert_eq!(written(&repo, "shop.home").as_deref(), Some(coffee.as_str()));
    assert_eq!(
        repo.tool("read_screen", r#"{"id":"shop.home"}"#).string("source"),
        Some(coffee.as_str())
    );

    let broken = repo.tool(
        "write_screen",
        r#"{"id":"shop.home","source":"state count = 1\nText(missing)\n"}"#,
    );
    assert_eq!(broken.field("installed"), &Value::Bool(false));
    assert!(broken.contains("errors"));
    let contract = repo.tool(
        "write_screen",
        r#"{"id":"shop.home","source":"Text(\"No state\")\n"}"#,
    );
    assert_eq!(contract.field("installed"), &Value::Bool(false));
    assert_eq!(contract.string("contract"), Some("missing state: count"));
    let refused = repo.tool(
        "write_screen",
        r#"{"id":"shop.home","source":"import shop\nstate count = 1\nButton(\"No\") { shop.refund(\"tea\") }\n"}"#,
    );
    assert_eq!(refused.field("installed"), &Value::Bool(false));
    assert!(refused.contains("errors"));
    assert_eq!(written(&repo, "shop.home").as_deref(), Some(coffee.as_str()));

    let dry = repo.tool(
        "edit_screen",
        r#"{"id":"shop.home","edits":[{"old":"\"Coffee\"","new":"\"Matcha\""}],"dry_run":true}"#,
    );
    assert_eq!(dry.field("installed"), &Value::Bool(false));
    assert_eq!(dry.string("renderCheck"), Some("skipped"));
    assert!(dry.string("diff").unwrap().contains("\"Matcha\""));
    assert_eq!(written(&repo, "shop.home").as_deref(), Some(coffee.as_str()));

    let edited = repo.tool(
        "edit_screen",
        r#"{"id":"shop.home","edits":[{"old":"\"Coffee\"","new":"\"Matcha\""}],"request":"try matcha"}"#,
    );
    assert_eq!(edited.integer("version"), Some(2));
    assert_eq!(edited.integer("versions"), Some(3));
    assert!(written(&repo, "shop.home").unwrap().contains("\"Matcha\""));

    let reverted = repo.tool("revert_screen", r#"{"id":"shop.home"}"#);
    assert_eq!(reverted.integer("version"), Some(0));
    assert_eq!(reverted.field("canUndo"), &Value::Bool(false));
    assert_eq!(reverted.field("canRedo"), &Value::Bool(true));
    assert!(reverted.string("diff").unwrap().contains("\"Tea\""));
    assert_eq!(written(&repo, "shop.home"), None);
    assert_eq!(
        repo.tool("read_screen", r#"{"id":"shop.home"}"#).string("source"),
        Some(HOME)
    );
    let restored = repo.tool("redo", r#"{"id":"shop.home","steps":2}"#);
    assert_eq!(restored.integer("version"), Some(2));
    assert!(written(&repo, "shop.home").unwrap().contains("\"Matcha\""));
}

#[test]
fn screen_history_uses_the_current_user_library_alongside_the_host() {
    let repo = Repo::new("history-components");
    let id = r#"{"id":"shop.home"}"#;
    let path = repo.0.join("overrides/components.loom");
    let library = r#"component Offer() { PriceTag(label: "Tea") }"#;
    fs::write(&path, library).unwrap();
    let first = r#"{"id":"shop.home","source":"state count = 1\nOffer()"}"#;
    let next = r#"{"id":"shop.home","source":"state count = 1\nText(\"Next\")"}"#;
    assert_eq!(repo.tool("write_screen", first).integer("version"), Some(1));
    assert_eq!(repo.tool("write_screen", next).integer("version"), Some(2));
    assert_eq!(repo.tool("undo", id).integer("version"), Some(1));
    assert_eq!(
        written(&repo, "shop.home").as_deref(),
        Some("state count = 1\nOffer()")
    );
    assert_eq!(repo.tool("undo", id).integer("version"), Some(0));
    fs::remove_file(&path).unwrap();
    assert!(failure(&repo, "redo", id).contains("unknown view Offer"));
    assert_eq!(repo.tool("history", id).integer("current"), Some(0));
    assert_eq!(written(&repo, "shop.home"), None);
    fs::write(&path, library).unwrap();
    assert_eq!(repo.tool("redo", id).integer("version"), Some(1));
    let go = repo.tool("goto", r#"{"id":"shop.home","version":2}"#);
    assert_eq!(go.integer("version"), Some(2));
    let go = repo.tool("goto", r#"{"id":"shop.home","version":1}"#);
    assert_eq!(go.integer("version"), Some(1));
    assert_eq!(written(&repo, "components").as_deref(), Some(library));
}

#[test]
fn restoring_a_user_component_still_requires_bundled_state() {
    let repo = Repo::new("history-state");
    let overrides = repo.0.join("overrides");
    fs::write(
        overrides.join("components.loom"),
        r#"component Offer() { Text("Tea") }"#,
    )
    .unwrap();
    fs::write(overrides.join("shop.home.loom"), "Offer()").unwrap();
    let id = r#"{"id":"shop.home"}"#;
    assert_eq!(repo.tool("undo", id).integer("version"), Some(0));
    assert!(failure(&repo, "redo", id).ends_with("missing state: count"));
    assert_eq!(repo.tool("history", id).integer("current"), Some(0));
    assert_eq!(written(&repo, "shop.home"), None);
}

#[test]
fn history_undo_redo_and_goto() {
    let repo = Repo::new("history");
    for (old, new, request) in [
        ("padding(8)", "padding(16)", "more padding"),
        ("\"Tea\"", "\"Cocoa\"", "rename drink"),
    ] {
        let args = format!(
            r#"{{"id":"shop.home","edits":[{{"old":"{}","new":"{}"}}],"request":"{request}"}}"#,
            old.replace('"', "\\\""),
            new.replace('"', "\\\"")
        );
        repo.tool("edit_screen", &args);
    }
    let history = repo.tool("history", r#"{"id":"shop.home"}"#);
    assert_eq!(history.integer("current"), Some(2));
    let versions = history.field("versions").as_list().unwrap();
    let requests = versions
        .iter()
        .map(|v| v.string("request").unwrap())
        .collect::<Vec<_>>();
    assert_eq!(requests, ["", "more padding", "rename drink"]);
    assert_eq!(
        versions.iter().map(|v| v.integer("version")).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)]
    );

    let undone = repo.tool("undo", r#"{"id":"shop.home"}"#);
    assert_eq!(undone.integer("version"), Some(1));
    assert_eq!(undone.field("canUndo"), &Value::Bool(true));
    assert_eq!(undone.field("canRedo"), &Value::Bool(true));
    assert!(written(&repo, "shop.home").unwrap().contains("\"Tea\""));
    let redone = repo.tool("redo", r#"{"id":"shop.home"}"#);
    assert_eq!(redone.integer("version"), Some(2));
    assert_eq!(redone.field("canRedo"), &Value::Bool(false));

    let jumped = repo.tool("goto", r#"{"id":"shop.home","version":1}"#);
    assert_eq!(jumped.integer("version"), Some(1));
    let branched = repo.tool(
        "edit_screen",
        r#"{"id":"shop.home","edits":[{"old":"\"Tea\"","new":"\"Chai\""}],"request":"chai"}"#,
    );
    assert_eq!(branched.integer("version"), Some(2));
    assert_eq!(branched.integer("versions"), Some(3));
    assert_eq!(branched.field("canRedo"), &Value::Bool(false));

    let id = r#""id":"shop.home""#;
    assert_eq!(
        failure(&repo, "goto", &format!("{{{id}}}")),
        "missing version; see loom_history"
    );
    assert_eq!(
        failure(&repo, "goto", &format!("{{{id},\"version\":9}}")),
        "shop.home has no version 9; versions: 0, 1, 2"
    );
    assert_eq!(
        failure(&repo, "goto", &format!("{{{id},\"version\":0,\"property\":\"padding\"}}")),
        "Specify an element to restore"
    );
    assert_eq!(
        failure(&repo, "undo", &format!("{{{id},\"steps\":true}}")),
        "steps must be a whole number"
    );
    assert_eq!(
        failure(&repo, "redo", &format!("{{{id},\"steps\":-1}}")),
        "steps must be a whole number"
    );
}

#[test]
fn read_components_keeps_shared_constants_separate_across_line_endings() {
    let repo = Repo::new("component-lines");
    fs::write(repo.0.join("prelude.loom"), "let gap = 1\nlet pad = 2\n").unwrap();
    for end in [
        "\n", "\r\n", "\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}",
    ] {
        let source = format!("let gap = 3{end}let gap = 7{end}let pad = 11");
        fs::write(repo.0.join("overrides/components.loom"), &source).unwrap();
        let report = repo.tool("read_components", "{}");
        assert_eq!(report.string("source"), Some(source.as_str()));
        let constants = report.field("constants").as_list().unwrap();
        assert_eq!(constants.len(), 2);
        assert_eq!(constants[0].string("user"), Some("7"), "{end:?}");
        assert_eq!(constants[1].string("user"), Some("11"), "{end:?}");
    }
}

#[test]
fn components_have_a_history_by_id() {
    let repo = Repo::new("components");
    fs::write(
        repo.0.join("overrides/components.loom"),
        "let pageInset = 24\ncomponent Badge(label) { Text(label) }\n",
    )
    .unwrap();
    let history = repo.tool("history", r#"{"id":"components"}"#);
    assert_eq!(history.integer("current"), Some(1));
    let back = repo.tool("goto", r#"{"id":"components","version":0}"#);
    assert_eq!(back.integer("version"), Some(0));
    assert_eq!(back.field("canRedo"), &Value::Bool(true));
    assert!(!repo.0.join("overrides/components.loom").exists());
    assert_eq!(repo.tool("read_components", "{}").string("source"), Some(""));
    let again = repo.tool("redo", r#"{"id":"components"}"#);
    assert_eq!(again.integer("version"), Some(1));
    assert!(
        fs::read_to_string(repo.0.join("overrides/components.loom"))
            .unwrap()
            .contains("Badge")
    );
}

#[test]
fn revert_components_keeps_the_override_for_redo_and_ignores_screen_ids() {
    let repo = Repo::new("revert-components");
    let path = repo.0.join("overrides/components.loom");
    let source = "let pageInset = 24\n";
    fs::write(&path, source).unwrap();
    let back = repo.tool("revert_components", r#"{"id":"shop.empty"}"#);
    assert_eq!(back.integer("version"), Some(0));
    assert_eq!(back.field("canUndo"), &Value::Bool(false));
    assert_eq!(back.field("canRedo"), &Value::Bool(true));
    assert_eq!(
        back.string("diff"),
        Some(
            "--- a/components.loom\n+++ b/components.loom\n@@ -1,2 +1,1 @@\n-let pageInset = 24\n \n"
        )
    );
    assert!(!path.exists());
    assert_eq!(
        fs::read_to_string(repo.0.join("overrides/shop.empty.loom")).unwrap(),
        "Text(\"Changed\")\n"
    );
    let again = repo.tool("redo", r#"{"id":"components"}"#);
    assert_eq!(again.integer("version"), Some(1));
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn revert_components_without_an_override_stays_at_version_zero() {
    let repo = Repo::new("no-components");
    let back = repo.tool("revert_components", "{}");
    assert_eq!(back.integer("version"), Some(0));
    assert_eq!(back.field("canRedo"), &Value::Bool(false));
    assert!(!repo.0.join("overrides/components.loom").exists());
}

#[test]
fn write_components_dry_run_and_history_round_trip() {
    let repo = Repo::new("write-components");
    let path = repo.0.join("overrides/components.loom");
    let source = "let pageInset = 24\ncomponent Badge(label) { Text(label) }\ncomponent Pill() { Text(\"New\") }\n";
    let dry_args = crate::protocol::encode(&object([
        ("source", Value::string(source)),
        ("dry_run", Value::Bool(true)),
    ]));
    let dry = repo.tool("write_components", &dry_args);
    assert_eq!(dry.field("ok"), &Value::Bool(true), "{dry:?}");
    assert_eq!(dry.field("written"), &Value::Bool(false));
    assert_eq!(dry.field("components"), &list(["Badge", "Pill"].into_iter()));
    assert_eq!(dry.field("constants"), &list(["pageInset"].into_iter()));
    let diff = dry.string("diff").unwrap();
    assert!(diff.contains("--- a/components.loom"), "{diff}");
    assert!(diff.contains("+let pageInset = 24"), "{diff}");
    assert!(diff.contains("+component Badge(label) { Text(label) }"), "{diff}");
    assert!(!path.exists());

    let write_args = crate::protocol::encode(&object([
        ("source", Value::string(source)),
        ("request", Value::string("add badge")),
    ]));
    let first = repo.tool("write_components", &write_args);
    assert_eq!(first.field("ok"), &Value::Bool(true), "{first:?}");
    assert_eq!(first.integer("version"), Some(1));
    assert_eq!(first.integer("versions"), Some(2));
    assert_eq!(first.field("canUndo"), &Value::Bool(true));
    assert_eq!(first.field("canRedo"), &Value::Bool(false));
    assert!(first.string("diff").unwrap().contains("+let pageInset = 24"));
    assert_eq!(fs::read_to_string(&path).unwrap(), source);

    let read = repo.tool("read_components", "{}");
    assert_eq!(read.string("source"), Some(source));
    let constants = read.field("constants").as_list().unwrap();
    assert_eq!(constants[0].string("user"), Some("24"));

    let next = "let pageInset = 32\ncomponent Badge(label) { PriceTag(label: label) }\n";
    let next_args = crate::protocol::encode(&object([
        ("source", Value::string(next)),
        ("request", Value::string("bigger inset")),
    ]));
    let second = repo.tool("write_components", &next_args);
    assert_eq!(second.integer("version"), Some(2));
    assert_eq!(second.integer("versions"), Some(3));
    assert_eq!(fs::read_to_string(&path).unwrap(), next);

    let history = repo.tool("history", r#"{"id":"components"}"#);
    assert_eq!(history.integer("current"), Some(2));
    let versions = history.field("versions").as_list().unwrap();
    let requests = versions
        .iter()
        .map(|v| v.string("request").unwrap())
        .collect::<Vec<_>>();
    assert_eq!(requests, ["", "add badge", "bigger inset"]);

    let undone = repo.tool("undo", r#"{"id":"components"}"#);
    assert_eq!(undone.integer("version"), Some(1));
    assert_eq!(fs::read_to_string(&path).unwrap(), source);

    let redone = repo.tool("redo", r#"{"id":"components"}"#);
    assert_eq!(redone.integer("version"), Some(2));
    assert_eq!(fs::read_to_string(&path).unwrap(), next);

    let reverted = repo.tool("revert_components", "{}");
    assert_eq!(reverted.integer("version"), Some(0));
    assert_eq!(reverted.field("canUndo"), &Value::Bool(false));
    assert_eq!(reverted.field("canRedo"), &Value::Bool(true));
    assert!(!path.exists());
    assert_eq!(repo.tool("read_components", "{}").string("source"), Some(""));
}

#[test]
fn component_diffs_ignore_equivalent_spelling_without_rewriting_history() {
    let repo = Repo::new("component-diff");
    let path = repo.0.join("overrides/components.loom");
    let write = |source: &str| {
        repo.tool(
            "write_components",
            &crate::protocol::encode(&object([("source", Value::string(source))])),
        )
    };
    let first = "let gap = 4\ncomponent Tag() { Text(\"Café\") }";
    let second = "let gap = 4\ncomponent Tag() { Text(\"Cafe\u{301}\") }";
    assert_eq!(write(first).integer("version"), Some(1));
    let saved = write(second);
    assert_eq!(saved.integer("version"), Some(2));
    assert_eq!(saved.string("diff"), Some(""));
    for (step, expected) in [("undo", first), ("redo", second)] {
        let moved = repo.tool(step, r#"{"id":"components"}"#);
        assert_eq!(moved.string("diff"), Some(""));
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
    let changed = write(&first.replace("gap = 4", "gap = 8"));
    assert_eq!(
        changed.string("diff"),
        Some(
            "--- a/components.loom\n+++ b/components.loom\n@@ -1,2 +1,2 @@\n-let gap = 4\n+let gap = 8\n component Tag() { Text(\"Cafe\u{301}\") }\n"
        )
    );
}

#[test]
fn write_components_rejects_invalid_and_restricted_sources() {
    let repo = Repo::new("write-components-reject");
    let path = repo.0.join("overrides/components.loom");
    assert_eq!(failure(&repo, "write_components", "{}"), "missing source");
    assert_eq!(
        failure(&repo, "write_components", r#"{"source":""}"#),
        "missing source"
    );
    for bad in [
        "import shop\nfunc act() { shop.buy(\"tea\") }\n",
        "import shop\nButton(\"No\") { shop.refund(\"tea\") }\n",
        "component Bad( { Text(\"x\") }",
        "component Broken() {\n",
    ] {
        let args = crate::protocol::encode(&object([("source", Value::string(bad))]));
        let error = failure(&repo, "write_components", &args);
        assert!(error.starts_with("components do not compile: "), "{bad:?}: {error}");
    }
    assert!(!path.exists());
}

#[test]
fn agent_tools_refuse_sensitive_user_functions_and_keep_app_baseline() {
    let repo = Repo::new("sensitive-user");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let pay_screen = "import shop\nstate count = 1\nButton(\"Pay\") { shop.pay(\"tea\") }\n";
    fs::write(screens.join("shop.home.loom"), pay_screen).unwrap();
    fs::write(
        repo.0.join("shop.json"),
        r#"{"name":"shop","summary":"Shop helpers.","functions":[{"name":"shop.buy","parameters":["id"],"kind":"action","access":"user","optional":0,"summary":"Buys an item."},{"name":"shop.pay","parameters":["id"],"kind":"action","access":"user","optional":0,"summary":"Pays for an item.","sensitive":"money"},{"name":"shop.refund","parameters":["id"],"kind":"action","access":"app","optional":0,"summary":"Returns an item."}]}"#,
    )
    .unwrap();
    let expected =
        "shop.pay moves money (payments, Stars, TON or gifts), so a screen change can't use it";
    let assert_refused = |report: &Value, expected_line: i64, expected_text: &str| {
        let errors = report.field("errors").as_list().unwrap();
        assert_eq!(errors.len(), 1, "{report:?}");
        assert_eq!(errors[0].string("message"), Some(expected), "{report:?}");
        assert_eq!(errors[0].integer("line"), Some(expected_line), "{report:?}");
        assert_eq!(errors[0].integer("column"), Some(1), "{report:?}");
        assert_eq!(errors[0].string("text"), Some(expected_text), "{report:?}");
    };

    let read = repo.tool("read_screen", r#"{"id":"shop.home"}"#);
    assert_eq!(
        read.field("contract"),
        &json::parse(r#"[{"name":"count","initial":1}]"#).unwrap(),
        "{read:?}"
    );

    let checked = repo.tool(
        "check",
        &crate::protocol::encode(&object([("source", Value::string(pay_screen))])),
    );
    assert_refused(&checked, 3, "Button(\"Pay\") { shop.pay(\"tea\") }");

    let checked_crlf = repo.tool(
        "check",
        &crate::protocol::encode(&object([(
            "source",
            Value::string("import shop\r\nButton(\"Pay\") { shop.pay(\"tea\") }\r\n"),
        )])),
    );
    assert_refused(&checked_crlf, 2, "Button(\"Pay\") { shop.pay(\"tea\") }");

    let write_report = repo.tool(
        "write_screen",
        &crate::protocol::encode(&object([
            ("id", Value::string("shop.home")),
            ("source", Value::string(pay_screen)),
        ])),
    );
    assert_eq!(write_report.field("installed"), &Value::Bool(false));
    assert_refused(&write_report, 3, "Button(\"Pay\") { shop.pay(\"tea\") }");
    assert_eq!(written(&repo, "shop.home"), None);

    let edit_report = repo.tool(
        "edit_screen",
        r#"{"id":"shop.empty","edits":[{"old":"Text(\"Changed\")","new":"import shop\nButton(\"Pay\") { shop.pay(\"tea\") }"}]}"#,
    );
    assert_eq!(edit_report.field("installed"), &Value::Bool(false));
    assert_refused(&edit_report, 2, "Button(\"Pay\") { shop.pay(\"tea\") }");
    assert_eq!(
        written(&repo, "shop.empty").as_deref(),
        Some("Text(\"Changed\")\n")
    );

    let component_source = "import shop\nButton(\"Pay\") { shop.pay(\"tea\") }\n";
    let error = failure(
        &repo,
        "write_components",
        &crate::protocol::encode(&object([("source", Value::string(component_source))])),
    );
    assert_eq!(error, format!("components do not compile: {expected}"));
    assert!(!repo.0.join("overrides/components.loom").exists());

    assert_eq!(first_line_mentioning("no dotted name", "a\nb"), 0);
    assert_eq!(first_line_mentioning("shop.pay moves money", "Text(\"hi\")"), 0);
}

#[test]
fn editing_tools_reject_invalid_ids_and_create_the_overrides_folder() {
    let repo = Repo::new("ids");
    for id in ["../secret", "..\\\\secret", "shop.gone", "components"] {
        let unknown = format!("unknown screen {}; see loom_list_screens", id.replace("\\\\", "\\"));
        let args = |extra: &str| format!("{{\"id\":\"{id}\"{extra}}}");
        assert_eq!(failure(&repo, "write_screen", &args(",\"source\":\"Text(\\\"a\\\")\"")), unknown);
        assert_eq!(failure(&repo, "edit_screen", &args(",\"edits\":[{\"old\":\"a\",\"new\":\"b\"}]")), unknown);
        assert_eq!(failure(&repo, "revert_screen", &args("")), unknown);
        if id != "components" {
            for tool in ["history", "undo", "redo"] {
                assert_eq!(failure(&repo, tool, &args("")), unknown);
            }
            assert_eq!(failure(&repo, "goto", &args(",\"version\":0")), unknown);
        }
    }
    let fresh = repo.0.join("fresh");
    let (text, ok) = command(
        "tool",
        &[
            "loom_write_screen".into(),
            r#"{"id":"shop.empty","source":"Text(\"Own\")\n"}"#.into(),
            "--repo".into(),
            repo.0.display().to_string(),
            "--overrides".into(),
            fresh.display().to_string(),
        ],
    )
    .unwrap();
    assert!(ok, "{text}");
    assert_eq!(fs::read_to_string(fresh.join("shop.empty.loom")).unwrap(), "Text(\"Own\")\n");
}

#[test]
fn version_and_pending_changes_without_a_running_build() {
    let repo = Repo::new("pending");
    assert_eq!(repo.tool("version", "{}").field("tracked"), &Value::Bool(false));
    assert_eq!(repo.tool("pending_changes", "{}").field("changes"), &Value::list(vec![]));
    assert_eq!(
        failure(&repo, "pending_changes", r#"{"failed":"shop.home","reason":"x"}"#),
        "shop.home has no change waiting to be redone"
    );
    assert_eq!(
        failure(&repo, "pending_changes", r#"{"retry":"shop.home"}"#),
        "shop.home has no failed change to retry"
    );
}

#[test]
fn pending_changes_keep_the_last_character_whole_in_both_reports() {
    use crate::overrides::{Folder, State, Versioning};
    let repo = Repo::new("pending-text");
    let mut folder = Folder::new(repo.0.join("overrides"), None, false);
    folder.versioning = Some(Versioning::new("flavour", "1", "abi"));
    let prefix = "x".repeat(64 * 1024 - 1);
    let source = format!("{prefix}e\u{301}!");
    folder
        .write_override("shop.empty", &source, "", None, State::Pending)
        .unwrap();
    let mut record = folder.record("shop.empty").unwrap();
    let args = [
        "loom_pending_changes".into(),
        "--repo".into(),
        repo.0.display().to_string(),
        "--overrides".into(),
        repo.0.join("overrides").display().to_string(),
    ];
    for (field, last) in [("previousSource", "e\u{301}"), ("diff", "👩‍💻")] {
        if field == "diff" {
            record.diff = format!("{prefix}{last}!");
            folder.write_record(&record).unwrap();
        }
        let (output, ok) = command("tool", &args).unwrap();
        assert!(ok);
        let list = json::read(
            output.as_bytes(),
            json::NODE_LIMIT,
            json::DEPTH_LIMIT,
            false,
        )
        .unwrap();
        let entry = &list.field("changes").as_list().unwrap()[0];
        let text = entry.string(field).unwrap();
        assert_eq!(text.strip_prefix(&prefix), Some(last));
    }
}

#[test]
fn pending_changes_list_records_that_wait_and_move_on() {
    use crate::overrides::{Folder, State, Versioning};
    let repo = Repo::new("records");
    let mut folder = Folder::new(repo.0.join("overrides"), None, false);
    folder.versioning = Some(Versioning::new("flavour", "1", "abi"));
    folder.now = Some(std::rc::Rc::new(|| 1_700_000_000.0));
    folder
        .write_override(
            "shop.empty",
            "Text(\"Waiting\")\n",
            "make it wait",
            Some("Text(\"Nothing here\")\n"),
            State::Pending,
        )
        .unwrap();
    let list = repo.tool("pending_changes", "{}");
    let changes = list.field("changes").as_list().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].string("id"), Some("shop.empty"));
    assert_eq!(changes[0].string("state"), Some("pending"));
    assert_eq!(changes[0].string("request"), Some("make it wait"));
    assert_eq!(changes[0].string("changed"), Some("2023-11-14T22:13:20Z"));
    assert!(changes[0].string("diff").unwrap().contains("+Text(\"Waiting\")"));
    let failed = repo.tool(
        "pending_changes",
        r#"{"failed":"shop.empty","reason":"no title"}"#,
    );
    let entry = &failed.field("changes").as_list().unwrap()[0];
    assert_eq!(entry.string("state"), Some("failed"));
    assert_eq!(entry.string("reason"), Some("no title"));
    let retried = repo.tool("pending_changes", r#"{"retry":"shop.empty"}"#);
    assert_eq!(
        retried.field("changes").as_list().unwrap()[0].string("state"),
        Some("pending")
    );
    assert_eq!(
        failure(&repo, "pending_changes", r#"{"retry":"shop.empty"}"#),
        "shop.empty has no failed change to retry"
    );
}

#[test]
fn inspection_tools_answer_like_the_commands() {
    let repo = Repo::new("inspect");
    let tree = repo.tool("tree", r#"{"screen":"shop.empty"}"#);
    let rows = tree.field("elements").as_list().unwrap();
    assert!(!rows.is_empty());
    assert_eq!(rows[0].string("kind"), Some("text"));
    assert_eq!(rows[0].string("text"), Some("Changed"));
    let missing = repo.tool("tree", r#"{"screen":"shop.empty","element":"nope"}"#);
    assert_eq!(missing.field("ok"), &Value::Bool(false));
    assert!(missing.string("error").unwrap().starts_with("No element nope"));
    let query = repo.tool("query", r#"{"screen":"shop.empty","selector":"kind=text"}"#);
    assert_eq!(query.field("ok"), &Value::Bool(true));
    assert!(query.contains("matches") || query.contains("count") || query.contains("elements"));
    let why = repo.tool(
        "why",
        r#"{"screen":"shop.empty","element":"@0","question":"why this position"}"#,
    );
    assert!(why.field("elements").as_list().unwrap()[0].contains("why"));
    let budget = repo.tool("budget", r#"{"screen":"shop.empty"}"#);
    assert_eq!(budget.string("kind"), Some("screen"));
    assert!(budget.contains("limits") && budget.contains("measured"));
}

#[test]
fn inspection_tools_follow_the_user_component_into_the_host_prelude() {
    let repo = Repo::new("inspect-components");
    let path = repo.0.join("overrides/components.loom");
    let library = "component Offer(label) { PriceTag(label: label) }";
    fs::write(&path, library).unwrap();
    fs::write(
        repo.0.join("overrides/shop.empty.loom"),
        r#"Offer(label: "Tea")"#,
    )
    .unwrap();
    let tree = repo.tool("tree", r#"{"screen":"shop.empty"}"#);
    let row = &tree.field("elements").as_list().unwrap()[0];
    assert_eq!(row.string("text"), Some("Tea"));
    let query = repo.tool("query", r#"{"screen":"shop.empty","selector":"kind=text"}"#);
    assert_eq!(query.integer("count"), Some(1));
    let why = repo.tool(
        "why",
        r#"{"screen":"shop.empty","element":"@0","question":"position"}"#,
    );
    assert!(why.field("elements").as_list().unwrap()[0].contains("why"));
    assert_eq!(fs::read_to_string(path).unwrap(), library);
}

#[test]
fn inspection_reports_invalid_components_after_checking_arguments() {
    let repo = Repo::new("inspect-broken");
    fs::write(
        repo.0.join("overrides/components.loom"),
        "component Broken() {",
    )
    .unwrap();
    let missing = repo.tool("query", r#"{"screen":"shop.empty"}"#);
    assert_eq!(missing.string("error"), Some("missing selector"));
    let tree = repo.tool("tree", r#"{"screen":"shop.empty"}"#);
    let issue = &tree.field("errors").as_list().unwrap()[0];
    assert!(issue.string("message").unwrap().contains("never closed"));
    assert!(!issue.contains("text"));

    fs::write(
        repo.0.join("overrides/components.loom"),
        "component Broken() { MissingView() }",
    )
    .unwrap();
    fs::write(repo.0.join("overrides/shop.empty.loom"), "Broken()").unwrap();
    let query = repo.tool("query", r#"{"screen":"shop.empty","selector":"kind=text"}"#);
    let issue = &query.field("errors").as_list().unwrap()[0];
    assert_eq!(issue.string("message"), Some("unknown view MissingView"));
}

#[test]
fn inspection_tools_check_their_arguments() {
    let repo = Repo::new("inspect-args");
    for (name, args, error) in [
        ("tree", "{}", "missing screen"),
        ("tree", r#"{"screen":"nope"}"#, "unknown screen nope"),
        ("query", r#"{"screen":"shop.empty"}"#, "missing selector"),
        ("why", r#"{"screen":"shop.empty","element":"@0"}"#, "missing question"),
        ("why", r#"{"screen":"shop.empty","question":"why"}"#, "missing element"),
    ] {
        let answer = repo.tool(name, args);
        assert_eq!(answer.field("ok"), &Value::Bool(false), "{name} {args}");
        assert!(answer.string("error").unwrap().starts_with(error), "{name} {args}");
    }
}

#[test]
fn task_resolves_user_and_host_components_on_the_current_screen() {
    let repo = Repo::new("task-components");
    let overrides = repo.0.join("overrides");
    let library = "component Offer() { PriceTag(label: \"Tea\") }";
    fs::write(overrides.join("components.loom"), library).unwrap();
    let args = r#"{"screen":"shop.empty","goal":"truncation","budget":1}"#;
    fs::write(overrides.join("shop.empty.loom"), "Offer()").unwrap();
    let answer = repo.tool("task", args);
    assert_eq!(answer.string("stop"), Some("satisfied"), "{answer:?}");
    assert_eq!(answer.field("installed"), &Value::Bool(false));
    assert_eq!(written(&repo, "shop.empty").as_deref(), Some("Offer()"));
    fs::remove_file(overrides.join("shop.empty.loom")).unwrap();
    fs::write(
        repo.0
            .join("packages/Shop/Sources/ShopUI/Loom/shop.empty.loom"),
        "Offer()",
    )
    .unwrap();
    assert_eq!(repo.tool("task", args).string("stop"), Some("satisfied"));
    assert_eq!(written(&repo, "components").as_deref(), Some(library));
    assert_eq!(written(&repo, "shop.empty"), None);
}

#[test]
fn task_checks_arguments_and_screen_syntax_before_component_errors() {
    let repo = Repo::new("task-errors");
    let overrides = repo.0.join("overrides");
    fs::write(overrides.join("components.loom"), "component Bad() {").unwrap();
    let invalid = r#"{"screen":"shop.empty","goal":"truncation","budget":1,"variants":[{}]}"#;
    assert_eq!(
        failure(&repo, "task", invalid),
        "Each variant needs structural edits"
    );
    let args = r#"{"screen":"shop.empty","goal":"truncation","budget":1}"#;
    assert!(failure(&repo, "task", args).contains("never closed"));
    fs::write(overrides.join("shop.empty.loom"), "Text(").unwrap();
    assert!(failure(&repo, "task", args).starts_with("1:6:"));
}

#[test]
fn contract_test_diff_task_and_ast_tools() {
    let repo = Repo::new("part-two");
    let contract = repo.tool("contract_test", r#"{"component":"PriceTag"}"#);
    assert_eq!(contract.field("passed"), &Value::Bool(true), "{contract:?}");
    assert!(contract.contains("frames") && contract.contains("fired"));
    for (args, error) in [
        (r#"{"component":"Nope"}"#, "Unknown component"),
        (r#"{"component":"PriceTag","skin":"x"}"#, "Unknown skin"),
        ("{}", "missing component"),
    ] {
        let answer = repo.tool("contract_test", args);
        assert_eq!(answer.string("error"), Some(error));
    }
    let diff = repo.tool("diff", r#"{"id":"shop.empty","version":0}"#);
    assert!(!diff.field("changes").as_list().unwrap().is_empty());
    let same = repo.tool("diff", r#"{"id":"shop.home","version":0}"#);
    assert!(same.field("changes").as_list().unwrap().is_empty());
    let missing = repo.tool("diff", r#"{"id":"shop.empty","version":3}"#);
    assert_eq!(missing.string("error"), Some("No such version"));
    let task = repo.tool(
        "task",
        r#"{"screen":"shop.empty","goal":"truncation","budget":1}"#,
    );
    assert_eq!(task.string("stop"), Some("satisfied"));
    let task = repo.tool(
        "task",
        r#"{"screen":"shop.empty","goal":"truncation","budget":0}"#,
    );
    assert!(task.string("error").unwrap().starts_with("Use 1"));
    let bad = repo.tool(
        "ast",
        r#"{"id":"shop.home","edits":[{"old":"a","new":"b"}]}"#,
    );
    assert_eq!(bad.string("error"), Some("Expected structural operations"));
    let edit = r#"{"id":"shop.home","edits":[{"op":"addModifier","element":"title","value":"padding(3)"}]}"#;
    let good = repo.tool("ast", edit);
    assert_eq!(good.integer("version"), Some(1));
    assert!(good.string("diff").unwrap().contains("padding(3)"));
    assert!(fs::read_to_string(repo.0.join("overrides/shop.home.loom")).unwrap().contains("padding(3)"));
}

#[test]
fn budget_measures_a_screen_using_the_user_component_library() {
    let repo = Repo::new("budget-components");
    let overrides = repo.0.join("overrides");
    let library = "component Offer() { PriceTag(label: \"Tea\") }";
    fs::write(overrides.join("components.loom"), library).unwrap();
    fs::write(overrides.join("shop.empty.loom"), "Offer()").unwrap();
    let result = repo.tool("budget", r#"{"screen":"shop.empty"}"#);
    assert_eq!(result.string("kind"), Some("screen"));
    assert!(result.field("measured").contains("frameMs"));
    assert_eq!(
        fs::read_to_string(overrides.join("components.loom")).unwrap(),
        library
    );
}

#[test]
fn diff_resolves_components_before_comparing_both_versions() {
    let repo = Repo::new("diff-components");
    let overrides = repo.0.join("overrides");
    let path = overrides.join("components.loom");
    fs::write(&path, "component Offer(label) { PriceTag(label: label) }").unwrap();
    let source = r#"Offer(label: "Tea")"#;
    fs::write(overrides.join("shop.empty.loom"), source).unwrap();
    let args = r#"{"id":"shop.empty","version":0}"#;
    let result = repo.tool("diff", args);
    let change = &result.field("changes").as_list().unwrap()[0];
    assert_eq!(
        change.field("text"),
        &list(["Nothing here", "Tea"].into_iter())
    );
    fs::write(&path, "component Offer(label) { MissingView() }").unwrap();
    assert_eq!(failure(&repo, "diff", args), "Cannot preview shop.empty");
    assert_eq!(
        fs::read_to_string(overrides.join("shop.empty.loom")).unwrap(),
        source
    );
}

#[test]
fn diff_and_ast_go_through_the_history() {
    let repo = Repo::new("diffs");
    let ast = r#"{"id":"shop.home","edits":[{"op":"addModifier","element":"title","value":"padding(3)"}],"request":"pad"}"#;
    assert_eq!(repo.tool("ast", ast).integer("version"), Some(1));
    repo.tool(
        "edit_screen",
        r#"{"id":"shop.home","edits":[{"old":"\"Tea\"","new":"\"Cocoa\""}]}"#,
    );
    let rows = |args: &str| repo.tool("diff", args).field("changes").as_list().unwrap().len();
    assert!(rows(r#"{"id":"shop.home","version":0,"to":1}"#) > 0);
    assert!(rows(r#"{"id":"shop.home","version":0}"#) > 0);
    assert_eq!(rows(r#"{"id":"shop.home","version":2}"#), 0);
    assert_eq!(rows(r#"{"id":"shop.home","version":2,"to":2}"#), 0);
    assert_eq!(
        rows(r#"{"id":"shop.home","version":1}"#),
        rows(r#"{"id":"shop.home","version":1,"to":2}"#)
    );
    assert_eq!(
        failure(&repo, "diff", r#"{"id":"shop.home","version":7}"#),
        "No such version"
    );
    assert_eq!(
        failure(&repo, "diff", r#"{"id":"shop.home","version":0,"to":7}"#),
        "No such version"
    );
    assert_eq!(
        failure(&repo, "diff", r#"{"id":"shop.home"}"#),
        "Missing version"
    );
    assert!(!std::env::temp_dir().join(format!("loom-diff-{}-shop.home-version", std::process::id())).exists());
}

#[test]
fn goto_restores_an_element_or_a_property_of_a_version() {
    let repo = Repo::new("restore");
    repo.tool("edit_screen", r#"{"id":"shop.home","edits":[{"old":"padding(8)","new":"padding(16)"}],"request":"more padding"}"#);
    repo.tool("edit_screen", r#"{"id":"shop.home","edits":[{"old":"\"Tea\"","new":"\"Cocoa\""}],"request":"rename drink"}"#);
    let restored = repo.tool(
        "goto",
        r#"{"id":"shop.home","version":0,"element":"title","property":"padding"}"#,
    );
    assert_eq!(restored.integer("version"), Some(3));
    let after = written(&repo, "shop.home").unwrap();
    assert!(after.contains("padding(8)"), "{after}");
    assert!(after.contains("\"Cocoa\""), "{after}");
    assert_eq!(
        failure(&repo, "goto", r#"{"id":"shop.home","version":0,"element":"nothing"}"#),
        "1:1: Expected one literal id nothing, found 0"
    );
    assert_eq!(
        failure(&repo, "goto", r#"{"id":"shop.home","version":9,"element":"title"}"#),
        "No such version"
    );
    assert_eq!(
        failure(&repo, "goto", r#"{"id":"shop.home","element":"title"}"#),
        "Missing version"
    );
}

const TASK_ROWS: &str = "VStack(spacing: 7) {\n    Rect().width(40).height(20).id(\"a\")\n    Rect().width(40).height(20)\n}\n";
const TASK_LIMITS: &str = r#"{"cpuMs":1e9,"firstFrameMs":1e9,"frameMs":1e9,"hitches":1000,"memoryMB":1e9,"prepareMs":1e9}"#;

#[test]
fn task_installs_winning_fix_unless_dry_run() {
    for (suffix, args) in [
        ("omitted", r#"{"screen":"shop.spacing","goal":"spacing","budget":3}"#),
        ("false", r#"{"screen":"shop.spacing","goal":"spacing","budget":3,"dry_run":false}"#),
    ] {
        let repo = Repo::new(&format!("task-install-{suffix}"));
        let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
        fs::write(screens.join("shop.spacing.loom"), TASK_ROWS).unwrap();
        fs::write(screens.join("shop.spacing.budget.json"), TASK_LIMITS).unwrap();
        let answer = repo.tool("task", args);
        assert_eq!(answer.string("stop"), Some("success"), "{suffix}: {answer:?}");
        assert_eq!(answer.field("installed"), &Value::Bool(true), "{suffix}: {answer:?}");
        assert_eq!(answer.integer("version"), Some(1), "{suffix}: {answer:?}");
        assert_eq!(answer.integer("versions"), Some(2), "{suffix}: {answer:?}");
        assert_eq!(answer.field("canUndo"), &Value::Bool(true), "{suffix}: {answer:?}");
        assert!(
            answer.string("diff").unwrap().contains("+VStack(spacing: 6) {"),
            "{suffix}: {answer:?}"
        );
        let installed = written(&repo, "shop.spacing").unwrap();
        assert!(installed.contains("VStack(spacing: 6) {"), "{suffix}: {installed}");
        let history = repo.tool("history", r#"{"id":"shop.spacing"}"#);
        assert_eq!(history.integer("current"), Some(1), "{suffix}: {history:?}");
        let versions = history.field("versions").as_list().unwrap();
        assert_eq!(versions.len(), 2, "{suffix}: {history:?}");
        assert_eq!(versions[1].string("request"), Some("spacing"), "{suffix}: {history:?}");
    }
}

#[test]
fn task_dry_run_leaves_screen_untouched() {
    let repo = Repo::new("task-dry-run");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    fs::write(screens.join("shop.spacing.loom"), TASK_ROWS).unwrap();
    fs::write(screens.join("shop.spacing.budget.json"), TASK_LIMITS).unwrap();
    let args = r#"{"screen":"shop.spacing","goal":"spacing","budget":3,"dry_run":true}"#;
    let answer = repo.tool("task", args);
    assert_eq!(answer.string("stop"), Some("success"), "{answer:?}");
    assert_eq!(answer.field("installed"), &Value::Bool(false), "{answer:?}");
    assert!(answer.string("diff").unwrap().contains("+VStack(spacing: 6) {"), "{answer:?}");
    assert!(!answer.contains("version"), "{answer:?}");
    assert_eq!(written(&repo, "shop.spacing"), None);
    assert!(!repo.0.join("overrides/shop.spacing.loom.history").exists());
}

#[test]
fn task_satisfied_does_not_install() {
    let repo = Repo::new("task-satisfied");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let satisfied = TASK_ROWS.replace("spacing: 7", "spacing: 6");
    fs::write(screens.join("shop.spacing.loom"), &satisfied).unwrap();
    fs::write(screens.join("shop.spacing.budget.json"), TASK_LIMITS).unwrap();
    let answer = repo.tool(
        "task",
        r#"{"screen":"shop.spacing","goal":"spacing","budget":3}"#,
    );
    assert_eq!(answer.string("stop"), Some("satisfied"), "{answer:?}");
    assert_eq!(answer.field("installed"), &Value::Bool(false), "{answer:?}");
    assert!(!answer.contains("version"), "{answer:?}");
    assert_eq!(written(&repo, "shop.spacing"), None);
}

#[test]
fn docs_reference_uses_default_vocabulary_without_themes_json() {
    let repo = Repo::new("reference-default-vocab");
    let text = repo.tool("docs", r#"{"topic":"reference"}"#);
    let body = text.string("text").unwrap();
    let expected = crate::docs::lookup_with_components(
        "reference",
        true,
        &fs::read_to_string(repo.0.join("prelude.loom")).unwrap(),
        String::new,
    )
    .unwrap();
    assert_eq!(body, expected.as_ref());
    assert!(!body.contains("## Images"));
}

#[test]
fn docs_reference_loads_theme_vocabulary_from_overrides_and_profile() {
    let repo = Repo::new("reference-theme-vocab");
    fs::write(
        repo.0.join("profile.json"),
        r#"{"name":"Shop","docs":{"checkout":"checkout.md"},"prelude":"prelude.loom","libraries":["shop.json"],"contracts":"contracts.json","tooling":{"themeDirectory":"host-theme"}}"#,
    )
    .unwrap();

    let host_theme = repo.0.join("host-theme");
    fs::create_dir_all(host_theme.join("images")).unwrap();
    fs::write(
        host_theme.join("themes.json"),
        r##"{"order":["Brand","Alt"],"Brand":{"colors":{"brand":"#112233ff","accent":"#224466ff","systemBlue":"#007affff"},"fonts":{"headline":[16,"semibold"],"body":[13,"regular"]},"isDark":false},"Alt":{"colors":{"unused":"#000000ff"},"isDark":true}}"##,
    )
    .unwrap();
    fs::write(host_theme.join("images/logo.png"), b"png").unwrap();
    fs::write(host_theme.join("images/arrow.png"), b"png").unwrap();
    fs::write(host_theme.join("images/ignore.txt"), b"txt").unwrap();

    let from_profile = repo.tool("docs", r#"{"topic":"reference"}"#);
    let profile_text = from_profile.string("text").unwrap();
    assert!(profile_text.ends_with(
        "## Theme colour tokens\n\naccent, brand, systemBlue, systemOrange, systemTeal, systemYellow\n\n## Font styles\n\nbody, headline\n\n## Images\n\narrow, logo\n\nAny other name is drawn as an SF Symbol.\n\n"
    ), "{profile_text}");

    let override_theme = repo.0.join("overrides/theme");
    fs::create_dir_all(override_theme.join("images")).unwrap();
    fs::write(
        override_theme.join("themes.json"),
        r##"{"order":["Custom"],"Custom":{"colors":{"surface":"#ffffff"},"isDark":false}}"##,
    )
    .unwrap();
    fs::write(override_theme.join("images/badge.png"), b"png").unwrap();

    let from_override = repo.tool("docs", r#"{"topic":"reference"}"#);
    let override_text = from_override.string("text").unwrap();
    assert!(override_text.ends_with(
        "## Theme colour tokens\n\nsurface, systemBlue, systemOrange, systemTeal, systemYellow\n\n## Font styles\n\nbody, callout, caption, footnote, headline, largeTitle, subheadline, title, title2\n\n## Images\n\nbadge\n\nAny other name is drawn as an SF Symbol.\n\n"
    ), "{override_text}");

    fs::write(override_theme.join("themes.json"), b"not json").unwrap();
    let malformed = repo.tool("docs", r#"{"topic":"reference"}"#);
    let malformed_text = malformed.string("text").unwrap();
    assert!(malformed_text.contains(
        "## Theme colour tokens\n\naccent, accentText, background, black, blue, card, clear, gray, green, groupedBackground, indigo, muted, orange, overlay, pink, purple, red, secondary, separator, surface, systemBlue, systemOrange, systemTeal, systemYellow, teal, text, track, white, yellow\n\n"
    ), "{malformed_text}");
    assert!(malformed_text.contains(
        "## Images\n\nbadge\n\nAny other name is drawn as an SF Symbol.\n\n"
    ), "{malformed_text}");
}

#[test]
fn pages_of_the_tools_take_the_first_theme_of_the_overrides_or_the_project() {
    let repo = Repo::new("page-theme");
    let source = "VStack {\n    Text(\"Tea\").foreground(.accent)\n    Text(\"Cup\")\n}";
    fs::write(repo.0.join("overrides/shop.empty.loom"), source).unwrap();
    let profile = r#"{"name":"Shop","libraries":[],"tooling":{"themeDirectory":"look"}}"#;
    fs::write(repo.0.join("profile.json"), profile).unwrap();
    for (folder, color) in [("look", "#010101"), ("overrides/theme", "#020202")] {
        fs::create_dir_all(repo.0.join(folder)).unwrap();
        let theme = |color| format!(r#"{{"colors":{{"accent":"{color}"}},"isDark":true}}"#);
        let themes = format!(
            r#"{{"order":["Own","Day"],"Day":{},"Own":{}}}"#,
            theme("#030303"),
            theme(color)
        );
        fs::write(repo.0.join(folder).join("themes.json"), themes).unwrap();
        let tree = repo.tool("tree", r#"{"screen":"shop.empty"}"#);
        let rows = tree.field("elements").as_list().unwrap();
        let inks = [1, 2].map(|row| rows[row].field("style").string("foreground").unwrap());
        assert_eq!(inks, [&format!("{color}FF"), "#FFFFFFFF"]);
    }
}

#[test]
fn a_task_checks_the_light_and_the_dark_page_in_the_theme_of_that_kind() {
    let repo = Repo::new("task-themes");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    fs::write(screens.join("shop.price.loom"), "Text(\"Tea\").id(\"tea\")\n").unwrap();
    fs::write(screens.join("shop.price.budget.json"), TASK_LIMITS).unwrap();
    fs::create_dir_all(repo.0.join("overrides/theme")).unwrap();
    let themes = r##"{"order":["Paper","Ink"],
        "Paper":{"colors":{"text":"#000000"},"isDark":false},
        "Ink":{"colors":{"text":"#ffffff"},"isDark":true}}"##;
    fs::write(repo.0.join("overrides/theme/themes.json"), themes).unwrap();
    let args = r#"{"screen":"shop.price","goal":"contrast","budget":1}"#;
    let answer = repo.tool("task", args);
    assert_eq!(answer.string("stop"), Some("satisfied"), "{answer:?}");
}

#[test]
fn task_installs_winning_fix_on_utf8_bom_screen() {
    let repo = Repo::new("task-install-utf8-bom");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    fs::write(screens.join("shop.spacing.loom"), format!("\u{feff}{TASK_ROWS}")).unwrap();
    fs::write(screens.join("shop.spacing.budget.json"), TASK_LIMITS).unwrap();
    let answer = repo.tool(
        "task",
        r#"{"screen":"shop.spacing","goal":"spacing","budget":3}"#,
    );
    assert_eq!(answer.string("stop"), Some("success"), "{answer:?}");
    assert_eq!(answer.field("installed"), &Value::Bool(true), "{answer:?}");
    assert_eq!(answer.integer("version"), Some(1), "{answer:?}");
    let installed = written(&repo, "shop.spacing").unwrap();
    assert!(installed.contains("VStack(spacing: 6) {"), "{installed}");
}

#[test]
fn screen_with_local_svg_asset_reads_checks_and_edits() {
    let repo = Repo::new("svg-asset");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let source = "state count = 1\nVStack {\n    Svg(\"icon.svg\").id(\"icon\")\n}\n";
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16"/></svg>"#;
    let inline = format!("state count = 1\nVStack {{\n    Svg({svg:?}).id(\"icon\")\n}}\n");
    fs::write(screens.join("shop.svg.loom"), source).unwrap();
    fs::write(screens.join("icon.svg"), svg).unwrap();

    let read = repo.tool("read_screen", r#"{"id":"shop.svg"}"#);
    assert_eq!(read.string("source"), Some(source), "{read:?}");
    assert_eq!(
        read.field("contract"),
        &json::parse(r#"[{"name":"count","initial":1}]"#).unwrap(),
        "{read:?}"
    );

    let file_check = repo.tool("check", r#"{"id":"shop.svg"}"#);
    let file_err = &file_check.field("errors").as_list().unwrap()[0];
    assert_eq!(
        file_err.string("message"),
        Some("Svg requires inline data at user trust"),
        "{file_check:?}"
    );

    let inline_check = repo.tool(
        "check",
        &format!(r#"{{"id":"shop.svg","source":{}}}"#, docs::quote(&inline)),
    );
    assert!(!inline_check.contains("errors"), "{inline_check:?}");
    assert!(!inline_check.contains("error"), "{inline_check:?}");
    assert!(inline_check.integer("nodes").unwrap() > 0, "{inline_check:?}");
    assert_eq!(inline_check.field("state"), &list(["count"].into_iter()));

    let edit_args = crate::protocol::encode(&object([
        ("id", Value::string("shop.svg")),
        (
            "edits",
            Value::list(vec![object([
                ("old", Value::string("\"icon.svg\"")),
                ("new", Value::string(&docs::quote(svg))),
            ])]),
        ),
    ]));
    let edited = repo.tool("edit_screen", &edit_args);
    assert_eq!(edited.integer("version"), Some(1), "{edited:?}");
    assert!(!edited.contains("errors"), "{edited:?}");
    assert!(written(&repo, "shop.svg").unwrap().contains("<svg "));

    fs::remove_file(screens.join("icon.svg")).unwrap();
    let missing_read = repo.tool("read_screen", r#"{"id":"shop.svg"}"#);
    assert_eq!(missing_read.field("contract"), &Value::list(vec![]));
    let missing_check = repo.tool(
        "check",
        &format!(r#"{{"id":"shop.svg","source":{}}}"#, docs::quote(&inline)),
    );
    assert_eq!(missing_check.string("error"), Some("no screen shop.svg"));
}

#[test]
fn screen_with_binary_aseprite_asset_checks_via_binary_resolver() {
    let repo = Repo::new("aseprite-asset");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let source = "spritesheet hero(aseprite: \"hero.ase\")\nSprite(\"hero\")\n";
    let mut ase = vec![0u8; 144];
    for (offset, n) in [
        (0, 144u16),
        (4, 0xa5e0),
        (6, 1),
        (8, 2),
        (10, 2),
        (12, 32),
        (14, 3),
        (128, 16),
        (132, 0xf1fa),
        (136, 100),
    ] {
        ase[offset..offset + 2].copy_from_slice(&n.to_le_bytes());
    }
    fs::write(screens.join("shop.sprite.loom"), source).unwrap();
    fs::write(screens.join("hero.ase"), &ase).unwrap();

    let checked = repo.tool("check", r#"{"id":"shop.sprite"}"#);
    assert!(!checked.contains("errors"), "{checked:?}");
    assert!(!checked.contains("error"), "{checked:?}");
    assert_eq!(checked.integer("nodes"), Some(1), "{checked:?}");

    fs::remove_file(screens.join("hero.ase")).unwrap();
    let missing = repo.tool("check", r#"{"id":"shop.sprite"}"#);
    assert!(missing.contains("errors"), "{missing:?}");
}

#[test]
fn baseline_prefers_valid_sibling_loomb() {
    let repo = Repo::new("baseline-loomb");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    let libraries = loom_compiler::libraries::Libraries::default();
    let options = Options {
        libraries: &libraries,
        trust: Trust::App,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };

    fs::write(screens.join("shop.binary.loom"), "state fallback = 0\nText(\"Fallback\")\n").unwrap();
    let binary_bytes = loom_compiler::compile("state count = 42\nText(\"Binary\")\n", &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    fs::write(screens.join("shop.binary.loomb"), binary_bytes).unwrap();

    fs::write(screens.join("shop.guarded.loom"), "state fallback = 0\nText(\"Fallback\")\n").unwrap();
    let guarded_bytes =
        loom_compiler::compile("meta sensitive = true\nstate token = \"ok\"\nText(\"Guarded\")\n", &options)
            .unwrap()
            .document
            .encoded()
            .unwrap();
    fs::write(screens.join("shop.guarded.loomb"), guarded_bytes).unwrap();

    let listed = repo.tool("list_screens", "{}");
    let listed_ids = listed
        .field("screens")
        .as_list()
        .unwrap()
        .iter()
        .filter_map(|v| v.string("id"))
        .collect::<Vec<_>>();
    assert!(listed_ids.contains(&"shop.binary"), "{listed:?}");
    assert!(listed_ids.contains(&"shop.guarded"), "{listed:?}");

    let binary_read = repo.tool("read_screen", r#"{"id":"shop.binary"}"#);
    assert_eq!(
        binary_read.field("contract"),
        &json::parse(r#"[{"name":"count","initial":42}]"#).unwrap(),
        "{binary_read:?}"
    );
    let binary_check = repo.tool("check", r#"{"id":"shop.binary","source":"Text(\"Updated\")\n"}"#);
    assert_eq!(
        binary_check.string("contract"),
        Some("missing state: count"),
        "{binary_check:?}"
    );
    let binary_write = repo.tool(
        "write_screen",
        r#"{"id":"shop.binary","source":"Text(\"Updated\")\n"}"#,
    );
    assert_eq!(binary_write.field("installed"), &Value::Bool(false), "{binary_write:?}");
    assert_eq!(
        binary_write.string("contract"),
        Some("missing state: count"),
        "{binary_write:?}"
    );

    let guarded_read = repo.tool("read_screen", r#"{"id":"shop.guarded"}"#);
    assert_eq!(
        guarded_read.field("contract"),
        &json::parse(r#"[{"name":"token","initial":"ok"}]"#).unwrap(),
        "{guarded_read:?}"
    );
    let guarded_check = repo.tool("check", r#"{"id":"shop.guarded","source":"state token = \"x\"\nText(\"Updated\")\n"}"#);
    assert_eq!(
        guarded_check.string("error"),
        Some("shop.guarded is a sensitive screen and can't be changed"),
        "{guarded_check:?}"
    );
    let guarded_write = repo.tool(
        "write_screen",
        r#"{"id":"shop.guarded","source":"state token = \"x\"\nText(\"Updated\")\n"}"#,
    );
    assert_eq!(
        guarded_write.string("error"),
        Some("shop.guarded is a sensitive screen and can't be changed"),
        "{guarded_write:?}"
    );
}

#[test]
fn baseline_falls_back_to_loom_when_loomb_is_corrupt() {
    let repo = Repo::new("baseline-corrupt-loomb");
    let screens = repo.0.join("packages/Shop/Sources/ShopUI/Loom");
    fs::write(screens.join("shop.home.loomb"), b"not a valid loomb").unwrap();

    let home = repo.tool("read_screen", r#"{"id":"shop.home"}"#);
    assert_eq!(
        home.field("contract"),
        &json::parse(r#"[{"name":"count","initial":1}]"#).unwrap(),
        "{home:?}"
    );
    let checked = repo.tool("check", r#"{"id":"shop.home","source":"Text(\"No state\")\n"}"#);
    assert_eq!(
        checked.string("contract"),
        Some("missing state: count"),
        "{checked:?}"
    );
    let written_res = repo.tool(
        "write_screen",
        r#"{"id":"shop.home","source":"state count = 2\nText(\"Ok\")\n"}"#,
    );
    assert_eq!(written_res.field("ok"), &Value::Bool(true), "{written_res:?}");
    assert_eq!(written_res.integer("version"), Some(1), "{written_res:?}");
}
