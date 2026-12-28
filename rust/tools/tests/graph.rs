#![forbid(unsafe_code)]
use loom_tools::{json, protocol::Fields, runner::graph::command};
use std::fs;

#[test]
fn finds_pages_directly_under_sources_and_in_named_targets() {
    let root = std::env::temp_dir().join(format!("graph-calls-{}", std::process::id()));
    let flat = root.join("packages/Calls/Sources/Loom");
    let nested = root.join("packages/Chat/Sources/Chat/Loom");
    for folder in [&flat, &nested] {
        fs::create_dir_all(folder).unwrap();
    }
    for name in ["call.peer", "call.peer.mock", "call.peer.test"] {
        fs::write(flat.join(format!("{name}.loom")), r#"Text("Call")"#).unwrap();
    }
    fs::write(nested.join("chat.loom"), r#"Text("Chat")"#).unwrap();
    let pages = loom_tools::files::screens(&root, true);
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages["call.peer"], flat.join("call.peer.loom"));
    assert_eq!(pages["chat"], nested.join("chat.loom"));
}

#[test]
fn inspects_screen_edges_reverse_users_pagination_and_errors() {
    let root = std::env::temp_dir().join(format!("graph-shop-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    fs::write(
        root.join("profile.json"),
        r#"{"name":"Shop","libraries":[],"prelude":"prelude.loom","contracts":"contracts.json"}"#,
    )
    .unwrap();
    fs::write(root.join("contracts.json"),r#"{"version":1,"contracts":{"card":{"component":"ContractCard","family":"shop","parameters":["label"],"summary":"Card","sample":"ContractCard(label: \"Tea\")","version":1}}}"#).unwrap();
    fs::write(root.join("prelude.loom"),"component PriceTag(label) { Text(label) }\ncomponent ContractCard(label) { Text(label) }\n").unwrap();
    let lib = root.join("shop.json");
    fs::write(&lib,r#"{"name":"shop","summary":"Shop helpers","functions":[
        {"name":"shop.items","parameters":[],"optional":0,"kind":"source","access":"public","summary":"Items"},
        {"name":"shop.buy","parameters":["id"],"optional":0,"kind":"action","access":"public","summary":"Buy"}
    ]}"#).unwrap();
    fs::write(
        loom.join("alpha.loom"),
        r#"import shop
state count = 0
state items = [] from shop.items()
on reset() { count = 0 }
VStack {
    PriceTag(label: "Tea")
    ContractCard(label: "Featured")
    Button("Buy") {
        count = count + 1
        shop.buy("tea")
    }
}"#,
    )
    .unwrap();
    fs::write(
        loom.join("beta.loom"),
        r#"import shop
VStack {
    PriceTag(label: "Coffee")
    Button("Order") { shop.buy("coffee") }
}"#,
    )
    .unwrap();
    fs::write(loom.join("broken.loom"), "VStack { Text( }\n").unwrap();
    let query = |words: &[&str]| {
        let mut args = vec![
            "--repo".into(),
            root.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
            "--library".into(),
            lib.display().to_string(),
            "--json".into(),
        ];
        args.extend(words.iter().map(|s| s.to_string()));
        command(&args).map(|s| json::parse(&s).unwrap())
    };
    let alpha = query(&["alpha"]).unwrap();
    assert!(alpha.field("ok").is_truthy() && alpha.field("symbols").is_truthy());
    assert_eq!(alpha.string("screen"), Some("alpha"));
    for (key, expected) in [
        ("components", "ContractCard,PriceTag"),
        ("contracts", "ContractCard"),
        ("sources", "shop.items"),
        ("actions", "shop.buy"),
        ("writes", "count"),
        ("state", "count,items"),
        ("libraries", "shop"),
        ("handlers", "reset"),
    ] {
        assert_eq!(
            alpha
                .field(key)
                .as_list()
                .unwrap()
                .iter()
                .filter_map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(","),
            expected
        )
    }
    let reverse = query(&["PriceTag"]).unwrap();
    assert_eq!(reverse.integer("errors"), Some(1));
    assert_eq!(
        reverse.field("unavailable").as_list().unwrap()[0].as_str(),
        Some("broken")
    );
    assert_eq!(
        reverse
            .field("users")
            .as_list()
            .unwrap()
            .iter()
            .filter_map(|v| v.string("screen"))
            .collect::<Vec<_>>(),
        ["alpha", "beta"]
    );
    let paged = query(&["PriceTag", "--limit", "1"]).unwrap();
    assert_eq!(paged.field("users").as_list().unwrap().len(), 1);
    assert_eq!(paged.integer("next"), Some(1));
    for key in ["--limit", "--offset"] {
        for value in ["1.5", "92233720368547758070"] {
            assert_eq!(
                query(&["PriceTag", key, value]).unwrap_err(),
                format!("{key} takes an integer")
            )
        }
    }
    assert!(
        query(&["PriceTag", "--offset", "-1"])
            .unwrap_err()
            .contains("nonnegative offset")
    );
    assert_eq!(
        command(&["PriceTag".into()]).unwrap_err(),
        "A project root is required"
    );
    fs::remove_dir_all(root).unwrap()
}

fn names(value: &loom_tools::Value, key: &str) -> Vec<String> {
    value
        .field(key)
        .as_list()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str().map(str::to_owned))
        .collect()
}

fn users(value: &loom_tools::Value) -> Vec<String> {
    value
        .field("users")
        .as_list()
        .unwrap()
        .iter()
        .filter_map(|v| v.string("screen").map(str::to_owned))
        .collect()
}

#[test]
fn reports_transitive_module_components_in_forward_and_reverse_queries() {
    let root = std::env::temp_dir().join(format!("graph-transitive-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    fs::write(
        loom.join("mod_b.loom"),
        "component LeafBadge(label) { Text(label) }\n",
    )
    .unwrap();
    fs::write(
        loom.join("mod_a.loom"),
        "import \"./mod_b.loom\"\ncomponent WrapperCard(label) { LeafBadge(label: label) }\n",
    )
    .unwrap();
    fs::write(
        loom.join("entry.loom"),
        "import \"./mod_a.loom\"\nVStack { WrapperCard(label: \"Tea\") }\n",
    )
    .unwrap();
    let query = |target: &str| {
        command(&[
            "--repo".into(),
            root.display().to_string(),
            "--json".into(),
            target.into(),
        ])
        .map(|s| json::parse(&s).unwrap())
    };
    let entry = query("entry").unwrap();
    assert!(entry.field("symbols").is_truthy());
    assert_eq!(names(&entry, "components"), ["LeafBadge", "WrapperCard"]);
    for component in ["LeafBadge", "WrapperCard"] {
        let reverse = query(component).unwrap();
        assert_eq!(reverse.integer("errors"), None);
        assert_eq!(users(&reverse), ["entry"]);
        assert_eq!(
            names(&reverse.field("users").as_list().unwrap()[0], "edges"),
            ["components"]
        );
    }
    fs::remove_dir_all(root).unwrap()
}

#[test]
fn reports_prelude_family_components_in_forward_and_reverse_queries() {
    let root = std::env::temp_dir().join(format!("graph-family-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    fs::write(
        root.join("profile.json"),
        r#"{"name":"Shop","libraries":[],"prelude":"prelude.loom"}"#,
    )
    .unwrap();
    fs::write(
        root.join("prelude.loom"),
        "//@family badges\ncomponent FamilyBadge(label) { Text(label) }\n//@family cards\ncomponent FamilyCard(label) { FamilyBadge(label: label) }\n",
    )
    .unwrap();
    fs::write(
        loom.join("home.loom"),
        "VStack { FamilyCard(label: \"Featured\") }\n",
    )
    .unwrap();
    let query = |target: &str| {
        command(&[
            "--repo".into(),
            root.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
            "--json".into(),
            target.into(),
        ])
        .map(|s| json::parse(&s).unwrap())
    };
    let home = query("home").unwrap();
    assert!(home.field("symbols").is_truthy());
    assert_eq!(names(&home, "components"), ["FamilyBadge", "FamilyCard"]);
    for component in ["FamilyBadge", "FamilyCard"] {
        let reverse = query(component).unwrap();
        assert_eq!(reverse.integer("errors"), None);
        assert_eq!(users(&reverse), ["home"]);
        assert_eq!(
            names(&reverse.field("users").as_list().unwrap()[0], "edges"),
            ["components"]
        );
    }
    fs::remove_dir_all(root).unwrap()
}

#[test]
fn compiles_screens_with_local_svg_assets() {
    let root = std::env::temp_dir().join(format!("graph-svg-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    fs::write(
        loom.join("icon.svg"),
        r#"<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>"#,
    )
    .unwrap();
    fs::write(loom.join("logo.loom"), "VStack { Svg(\"icon.svg\") }\n").unwrap();
    let query = |target: &str| {
        command(&[
            "--repo".into(),
            root.display().to_string(),
            "--json".into(),
            target.into(),
        ])
        .map(|s| json::parse(&s).unwrap())
    };
    let logo = query("logo").unwrap();
    assert!(logo.field("ok").is_truthy());
    assert_eq!(logo.string("screen"), Some("logo"));
    assert_eq!(logo.field("symbols").is_truthy(), false);
    assert!(names(&logo, "components").is_empty());
    let reverse = query("NoSuchComponent").unwrap();
    assert_eq!(reverse.integer("errors"), None);
    assert_eq!(reverse.integer("scanned"), Some(1));
    assert!(users(&reverse).is_empty());
    fs::remove_dir_all(root).unwrap()
}

#[test]
fn repository_discovery_and_imports_consume_one_utf8_signature() {
    let root = std::env::temp_dir().join(format!("graph-bom-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    let module = loom.join("shared.loom");
    let source = "let subtitle = \"Привет 🌍\"\r\n";
    fs::write(&module, format!("\u{feff}{source}")).unwrap();
    fs::write(
        loom.join("main.loom"),
        "import \"./shared.loom\"\r\nText(subtitle)\r\n",
    )
    .unwrap();
    let graph = command(&[
        "--repo".into(),
        root.display().to_string(),
        "--json".into(),
        "screens".into(),
    ])
    .unwrap();
    let result = json::parse(&graph).unwrap();
    assert_eq!(result.integer("scanned"), Some(1));
    assert_eq!(result.integer("errors"), None);
    fs::write(loom.join("shared.loomb"), []).unwrap();
    assert!(loom_tools::files::screens(&root, true).contains_key("shared"));
    fs::write(&module, format!("\u{feff}\u{feff}{source}")).unwrap();
    assert_eq!(
        loom_tools::files::module(&loom, "./shared.loom", None)
            .unwrap()
            .text,
        format!("\u{feff}{source}")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn graph_matches_equivalent_screen_and_component_names() {
    let root = std::env::temp_dir().join(format!("graph-names-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    let graph = |query: &str| {
        let reply = command(&[
            "--repo".into(),
            root.display().to_string(),
            "--json".into(),
            query.into(),
        ])
        .unwrap();
        json::parse(&reply).unwrap()
    };
    for (name, query) in [
        ("Café", "Cafe\u{301}"),
        ("Cafe\u{301}", "Café"),
        ("Kite", "Kite"),
        ("Kite", "Kite"),
    ] {
        let source = format!("component {name}() {{ Text(\"hi\") }}\n{name}()");
        fs::write(loom.join("alpha.loom"), source).unwrap();
        assert!(graph("Cafe").field("users").as_list().unwrap().is_empty());
        let reply = graph(query);
        assert_eq!(reply.string("query"), Some(query));
        let users = reply.field("users").as_list().unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].string("screen"), Some("alpha"));
        assert_eq!(
            users[0].field("edges").as_list().unwrap()[0].as_str(),
            Some("components")
        );
        let screen = loom.join(format!("{name}.loom"));
        fs::write(&screen, "Text(\"screen\")").unwrap();
        assert_eq!(graph(query).string("screen"), Some(query));
        fs::remove_file(screen).unwrap();
    }
    fs::remove_dir_all(root).unwrap();
}
