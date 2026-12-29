use super::{bounded, catalog, index_sources, lookup, quote, reference, sections, topics};
use crate::{
    Value,
    arguments::Arguments,
    protocol::{Fields, object},
};
use loom_compiler::libraries::Library;
use std::collections::BTreeMap;

pub(super) fn document(lib: &Library, manifest: &Value) -> Value {
    let functions = lib
        .functions
        .iter()
        .zip(manifest.field("functions").as_list().unwrap_or_default())
        .map(|(f, v)| {
            let kind = match v.string("kind") {
                Some("pure") => "value",
                k => k.unwrap_or_default(),
            };
            object([
                ("name", Value::string(&f.name)),
                ("kind", Value::string(kind)),
                ("access", v.field("access").clone()),
                ("signature", Value::string(&f.signature())),
                ("summary", v.field("summary").clone()),
                ("permission", v.field("permission").clone()),
                ("sensitive", Value::Bool(v.string("sensitive").is_some())),
            ])
        })
        .collect();
    object([
        ("name", Value::string(&lib.name)),
        ("summary", Value::string(&lib.summary)),
        ("functions", Value::list(functions)),
    ])
}

fn reference_with(source: &str, desktop: bool) -> String {
    let mut out = reference::reference(false);
    loom_compiler::documentation::reference::component_section(&mut out, "Prelude", source, None);
    if desktop {
        out.push_str(&reference::reference(true)[reference::reference(false).len()..])
    }
    out
}

fn custom(
    topic: &str,
    desktop: bool,
    docs: &BTreeMap<&str, &str>,
    prelude: Option<&str>,
    libraries: &[Value],
    profile_count: usize,
) -> Option<String> {
    let words = topic.split_whitespace().collect::<Vec<_>>();
    let (&first, rest) = words.split_first()?;
    let part = match rest {
        [] => Some(1),
        [n] => n.parse::<i64>().ok().map(|n| n.max(1) as usize),
        _ => None,
    };
    if let Some(&source) = docs.get(first) {
        return match part {
            Some(part) => Some(bounded(first, source, part).into_owned()),
            None if first != "prelude" => sections::section(source, &rest.join(" ")),
            _ => None,
        };
    }
    if first == "reference"
        && let Some(part) = part
        && let Some(source) = prelude.filter(|s| !s.is_empty())
    {
        return Some(bounded(first, &reference_with(source, desktop), part).into_owned());
    }
    if first == "libraries"
        && let Some(part) = part
        && !libraries.is_empty()
    {
        return Some(catalog::with(|c| {
            bounded(first, c.extending(libraries, Vec::new()).reference(), part).into_owned()
        }));
    }
    if (!docs.is_empty() || profile_count > 0)
        && (first.contains(['/', '.']) || matches!(first, "search" | "grep"))
    {
        let sections = docs
            .iter()
            .flat_map(|(&id, &body)| index_sources::markdown(body, id, id, id, 4000, 1.))
            .collect();
        let c = catalog::with(|c| c.extending(&libraries[..profile_count], sections));
        if !rest.is_empty() && matches!(first, "search" | "grep") {
            let terms = rest.join(" ");
            if first == "search"
                && let Some(found) = c.index().search(&terms, 6000)
            {
                return Some(found);
            }
            return sections::grep_with(
                &terms,
                c.reference(),
                docs.iter()
                    .filter(|(id, _)| **id != "prelude")
                    .map(|(&k, &v)| (k, v)),
            );
        }
        if let Some(part) = part
            && let Some(body) = c.index().read(first, part)
        {
            return Some(body);
        }
    }
    lookup(topic, desktop).map(|v| v.into_owned())
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let options = [
        "--repo",
        "--overrides",
        "--out",
        "--profile",
        "--prelude",
        "--library",
    ];
    let desktop = cfg!(target_os = "macos") && !args.iter().any(|a| a == "--json");
    let mut mac = Arguments::default();
    if desktop {
        for (i, arg) in args.iter().enumerate() {
            if options.contains(&arg.as_str())
                && let Some(value) = args.get(i + 1)
            {
                if arg == "--library" {
                    mac.libraries.push(value)
                } else {
                    mac.values.entry(arg).or_insert(value);
                }
            }
            if !arg.starts_with("--") && (i == 0 || !options.contains(&args[i - 1].as_str())) {
                mac.words.push(arg);
            }
        }
    }
    let args = if desktop && mac.words.first() != Some(&"cli") {
        mac
    } else {
        Arguments::parse("docs", args, &options, &["--host-prelude", "--help"])?
    };
    let mut libraries = Vec::new();
    let config = args.environment_with(|lib, v| libraries.push(document(lib, v)))?;
    let mut names = topics();
    let mut docs = BTreeMap::new();
    let mut profile_count = 0;
    if let Some(profile) = &config.profile {
        profile_count = profile.libraries.len();
        if let Some(body) = &profile.prelude_docs {
            docs.insert("prelude", body.as_str());
        }
        for (id, text) in &profile.docs {
            if !names.contains(&id.as_str()) {
                names.push(id);
                docs.insert(id.as_str(), text.as_str());
            }
        }
    }
    let cli_guide_paths: &[&str] = if config
        .profile
        .as_ref()
        .is_some_and(|profile| profile.name == "Telegram")
    {
        &["docs/loom/tools/cli.md", "docs/tools/cli.md"]
    } else {
        &["docs/tools/cli.md"]
    };
    let cli = config.root.as_ref().and_then(|root| {
        cli_guide_paths
            .iter()
            .find_map(|path| std::fs::read_to_string(root.join(path)).ok())
    });
    if cli.is_some() {
        names.push("cli")
    }
    let topic = args.words.join(" ");
    if topic.is_empty() {
        return Ok(if args.json {
            format!(
                "{{\"ok\":true,\"topics\":[{}]}}",
                names
                    .iter()
                    .map(|id| quote(id))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        } else {
            format!("topics: {}", names.join(", "))
        });
    }
    if desktop {
        profile_count = libraries.len();
    }
    let text=if topic=="cli" {cli} else {None}.or_else(||custom(&topic,desktop,&docs,config.prelude.as_ref().map(|(_,s)|s.as_str()),&libraries,profile_count)).ok_or_else(||format!(
        "nothing named {topic} in the docs; \"search {topic}\" finds lines that mention it. Topics: {}; also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"",
        names.join(", ")
    ))?;
    Ok(if args.json {
        format!(
            "{{\"ok\":true,\"text\":{},\"topic\":{}}}",
            quote(&text),
            quote(&topic)
        )
    } else {
        text.strip_suffix('\n').unwrap_or(&text).to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reference_lists_declared_parameters_and_keeps_unfinished_headers() {
        let source = r#"component Tile(name = "Doe, Jane", inset = [4, 8]) { Text(name) }
component Badge(label = "(new)", total = 3) { Text(label) }"#;
        let draft = "component Card(title, size = 2) {";
        let text = reference::with_host(false, source, draft, &Default::default());
        let signatures = "- `Tile(name, inset)`\n- `Badge(label, total)`";
        assert!(text.contains(signatures));
        assert!(reference_with(source, false).contains(signatures));
        assert!(text.contains("## User components\n\n- `Card(title, size)`"));
        assert!(!reference_with(draft, false).contains("- `Card("));
    }

    #[test]
    fn host_guides_symbols_library_pages_and_repository_cli() {
        let root = std::env::temp_dir().join(format!("loom-docs-{}", std::process::id()));
        fs::create_dir_all(root.join("docs/tools")).unwrap();
        let p = root.to_str().unwrap();
        fs::write(root.join("docs/tools/cli.md"), "# Shared CLI Guide\n").unwrap();
        fs::write(root.join("profile.json"),r#"{"name":"Shop","libraries":["shop.json"],"preludeDocs":"shop.md","docs":{"shopguide":"guide.md"}}"#).unwrap();
        fs::write(root.join("shop.json"),r#"{"name":"shop","summary":"Sample helpers.","functions":[{"name":"shop.price","parameters":["item"],"optional":0,"kind":"pure","access":"public","summary":"Formats an item."}]}"#).unwrap();
        fs::write(root.join("shop.md"), "Use PriceBadge for prices.").unwrap();
        fs::write(
            root.join("guide.md"),
            "# Shopping\n\n## Checkout\n\nAlways show the currency.",
        )
        .unwrap();
        let docs =
            |words: &[&str]| run(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        assert!(docs(&["--profile", p]).contains("shopguide"));
        assert!(
            docs(&["shopguide", "checkout", "--profile", p]).contains("Always show the currency.")
        );
        assert!(docs(&["prelude", "--profile", p]).contains("PriceBadge"));
        assert!(docs(&["library/shop.price", "--profile", p]).contains("shop.price(item)"));
        assert!(docs(&["--repo", p, "--json"]).contains("\"cli\""));
        assert_eq!(docs(&["cli", "--repo", p]), "# Shared CLI Guide");
        assert!((1..=8).any(|i| {
            docs(&[
                "libraries",
                &i.to_string(),
                "--library",
                root.join("shop.json").to_str().unwrap(),
            ])
            .contains("shop.price")
        }));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn symbol_definitions_include_table_headers_and_follow_topic_order() {
        let found = lookup("unknown", false).unwrap();
        assert!(
            found.starts_with(
                "troubleshooting topic, Compiler messages\n\n| Message | Cause | Fix |"
            )
        );
        assert!(
            lookup("missing", false)
                .unwrap()
                .starts_with("screens topic, Bundled screens and overrides")
        );
    }
}
