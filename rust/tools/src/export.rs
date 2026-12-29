use crate::{
    Record, Value,
    docs::quote,
    files, json,
    profile::Profile,
    protocol::{Fields, encode},
};
use loom_compiler::libraries::Libraries;
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) fn pretty(value: &Value) -> String {
    pretty_with(value, encode, |_, _| Ordering::Equal)
}

type Leaf = fn(&Value) -> String;
type Order = fn(&str, &str) -> Ordering;

pub(crate) fn pretty_with(value: &Value, leaf: Leaf, order: Order) -> String {
    fn write(out: &mut String, value: &Value, depth: usize, leaf: Leaf, order: Order) {
        let (start, end) = match value {
            Value::Record(_) => ('{', '}'),
            Value::List(_) => ('[', ']'),
            _ => {
                out.push_str(&leaf(value));
                return;
            }
        };
        out.push(start);
        out.push('\n');
        let mut entry = |i: usize, key: Option<&str>, v: &Value| {
            if i > 0 {
                out.push_str(",\n")
            }
            out.extend(std::iter::repeat_n(' ', depth + 2));
            if let Some(k) = key {
                out.push_str(&quote(k));
                out.push_str(" : ");
            }
            write(out, v, depth + 2, leaf, order);
        };
        if let Some(record) = value.as_record() {
            let mut fields = record.iter().collect::<Vec<_>>();
            fields.sort_by(|a, b| order(a.0, b.0));
            for (i, (k, v)) in fields.into_iter().enumerate() {
                entry(i, Some(k), v)
            }
        } else if let Some(list) = value.as_list() {
            for (i, v) in list.iter().enumerate() {
                entry(i, None, v)
            }
        }
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth));
        out.push(end)
    }
    let mut out = String::new();
    write(&mut out, value, 0, leaf, order);
    out
}

fn select(value: &Value, keys: &[&str]) -> Record {
    Record::from_pairs(keys.iter().filter_map(|&k| match value.field(k) {
        Value::Null => None,
        v => Some((k.into(), v.clone())),
    }))
}

fn contract(value: &Value) -> Value {
    let mut c = select(
        value,
        &[
            "name",
            "family",
            "version",
            "summary",
            "parameters",
            "sample",
            "events",
            "ids",
            "roles",
            "sizes",
            "protected",
            "variants",
        ],
    );
    for key in ["roles", "ids", "variants"] {
        if c.get(key).is_none() {
            c.set(key, Value::list(vec![]))
        }
    }
    for key in ["events", "sizes"] {
        if c.get(key).is_none() {
            c.set(key, Value::Record(Record::empty()))
        }
    }
    if c.get("protected").is_none() {
        c.set("protected", Value::Bool(false))
    }
    Value::Record(c)
}

fn manifest(value: &Value) -> Value {
    let mut lib = select(value, &["name", "binding", "summary"]);
    let functions = value
        .field("functions")
        .as_list()
        .unwrap_or_default()
        .iter()
        .map(|f| {
            let mut normalized = select(
                f,
                &[
                    "name",
                    "parameters",
                    "optional",
                    "kind",
                    "access",
                    "summary",
                    "permission",
                    "returnType",
                    "sensitive",
                ],
            );
            if let Some(first) = f.field("examples").as_list().and_then(|l| l.first()) {
                normalized.set("examples", Value::list(vec![first.clone()]));
            }
            if let (Some(names), Some(details)) = (
                f.field("parameters").as_list(),
                f.field("parameterDetails").as_list(),
            ) && !names.is_empty()
                && names.len() == details.len()
                && names
                    .iter()
                    .zip(details)
                    .all(|(name, d)| name == d.field("name"))
            {
                normalized.set(
                    "parameterDetails",
                    Value::list(
                        details
                            .iter()
                            .map(|v| Value::Record(select(v, &["name", "type", "nullable"])))
                            .collect(),
                    ),
                );
            }
            Value::Record(normalized)
        })
        .collect();
    lib.set("functions", Value::list(functions));
    Value::Record(lib)
}

fn read(path: &Path) -> Result<Value, String> {
    json::read(&files::bytes(path, 2 << 20, false)?, 65_536, 24, true).ok_or("Invalid JSON".into())
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let target = dir.join(name);
    let parent = target.parent().ok_or("Invalid path")?;
    if parent.is_symlink() || target.is_symlink() {
        return Err(format!("{name} is outside the profile"));
    }
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    if target
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
        && fs::read(&target).is_ok_and(|v| v == bytes)
    {
        return Ok(());
    }
    let temporary = parent.join(format!(".loom-profile-{}", std::process::id()));
    let mut file = fs::File::create_new(&temporary).map_err(|e| e.to_string())?;
    let result = file.write_all(bytes).and_then(|_| {
        drop(file);
        fs::rename(&temporary, &target)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|e| e.to_string())
}

fn save(
    folder: &Path,
    name: &str,
    profile: Option<Profile>,
    prelude: Option<&str>,
    icons: Option<&[u8]>,
    libs: BTreeMap<String, Value>,
) -> Result<(), String> {
    let mut file = Record::empty();
    let mut paths = vec![];
    if folder.join("libraries").is_symlink() {
        return Err("libraries is outside the profile".into());
    }
    fs::create_dir_all(folder.join("libraries")).map_err(|e| e.to_string())?;
    for (key, v) in libs {
        let path = format!("libraries/{key}.json");
        write(folder, &path, pretty(&v).as_bytes())?;
        paths.push(Value::string(&path));
    }
    file.set("name", Value::string(name));
    file.set("libraries", Value::list(paths));
    if let Some(bytes) = icons {
        write(folder, "icons.lvt", bytes)?;
        file.set("icons", Value::string("icons.lvt"));
    }
    if let Some(text) = prelude.or_else(|| profile.as_ref()?.prelude.as_deref()) {
        write(folder, "prelude.loom", text.as_bytes())?;
        file.set("prelude", Value::string("prelude.loom"));
    }
    if let Some(profile) = profile {
        if let Some(text) = profile.prelude_docs {
            write(folder, "prelude.md", text.as_bytes())?;
            file.set("preludeDocs", Value::string("prelude.md"))
        }
        if let Some(text) = profile.reference_prelude {
            write(folder, "reference.loom", text.as_bytes())?;
            file.set("referencePrelude", Value::string("reference.loom"))
        }
        if !profile.docs.is_empty() {
            let mut docs = Record::empty();
            for (key, text) in profile.docs {
                let path = format!("docs/{key}.md");
                write(folder, &path, text.as_bytes())?;
                docs.set(&key, Value::string(&path))
            }
            file.set("docs", Value::Record(docs));
        }
        if !profile.modules.is_empty() {
            let mut modules = Record::empty();
            // The resolver identifies host modules by name, not their source file
            // paths. Use portable, unique paths independent of either.
            for (index, (name, text)) in profile.modules.into_iter().enumerate() {
                let path = format!("modules/{index}.loom");
                write(folder, &path, text.as_bytes())?;
                modules.set(&name, Value::string(&path));
            }
            file.set("modules", Value::Record(modules));
        }
        if !profile.contracts.is_empty() {
            let catalog = Value::Record(Record::from_pairs(
                profile
                    .contracts
                    .iter()
                    .map(|(k, v)| (k.as_str().into(), contract(v))),
            ));
            write(folder, "contracts.json", pretty(&catalog).as_bytes())?;
            file.set("contracts", Value::string("contracts.json"))
        }
    }
    write(
        folder,
        "profile.json",
        pretty(&Value::Record(file)).as_bytes(),
    )
}

pub fn command(args: &[String]) -> Result<String, String> {
    let (dir, options) = args
        .split_first()
        .filter(|(dir, _)| !dir.starts_with('-'))
        .ok_or(loom_compiler::command::USAGE)?;
    let option = |name: &str| options.windows(2).find(|pair| pair[0] == name).map(|pair| &pair[1]);
    let mut paths = Vec::<PathBuf>::new();
    let mut icons = None;
    let mut name = String::from("Loom");
    let profile = if let Some(dir) = option("--profile") {
        let root = Path::new(dir);
        let profile = Profile::load(root).map_err(|e| format!("{dir}: {e}"))?;
        name = profile.name.clone();
        let file = read(&root.join("profile.json"))?;
        for v in file.field("libraries").as_list().unwrap_or_default() {
            paths.push(files::profile_path(
                root,
                v.as_str().ok_or("Invalid library path")?,
            )?)
        }
        if let Some(raw) = file.string("icons") {
            icons = Some(files::bytes(
                &files::profile_path(root, raw)?,
                loom_vectors::table::MAX_ICON_SET_BYTES,
                true,
            )?)
        }
        Some(profile)
    } else {
        None
    };
    let prelude = option("--prelude")
        .map(|path| {
            fs::read_to_string(path).map_err(|_| format!("{path}: cannot read the prelude"))
        })
        .transpose()?;
    let standard = Libraries::standard();
    let mut libs = BTreeMap::new();
    let base_len = paths.len();
    paths.extend(
        options
            .windows(2)
            .filter(|pair| pair[0] == "--library")
            .map(|pair| PathBuf::from(&pair[1])),
    );
    for (i, path) in paths.iter().enumerate() {
        let raw = if i < base_len {
            read(path)?
        } else {
            crate::profile::manifest(path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .1
        };
        let key = raw.string("name").ok_or("name must be text")?;
        if key.is_empty() || key.contains(['.', '/', '\\', ':', '\0']) {
            return Err(format!("invalid library name {key}"));
        }
        if i >= base_len && libs.contains_key(key) {
            continue;
        }
        if !standard.has_library(key) {
            libs.insert(key.to_owned(), manifest(&raw));
        }
    }
    save(
        Path::new(dir),
        &name,
        profile,
        prelude.as_deref(),
        icons.as_deref(),
        libs,
    )
    .map_err(|e| format!("{dir}: {e}"))?;
    Ok(format!("{dir}: {name} profile"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{arguments::Arguments, check::Environment, runner::contracts};

    #[test]
    fn exported_profile_compiles_with_manifest_and_prelude() {
        let dir = std::env::temp_dir().join(format!("loom-export-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let out = dir.join("host");
        fs::write(dir.join("profile.json"),r#"{"name":"Shop","prelude":"shop.loom","preludeDocs":"shop.md","docs":{"shopguide":"guide.md"},"libraries":["shop.json"]}"#).unwrap();
        fs::write(
            dir.join("shop.loom"),
            "component PriceBadge(item) { Text(shop.price(item)) }\n",
        )
        .unwrap();
        fs::write(
            dir.join("shop.md"),
            "# Shop prelude\n\nUse PriceBadge(item) for prices.\n",
        )
        .unwrap();
        fs::write(
            dir.join("guide.md"),
            "# Shop guide\n\n## Checkout\n\nAlways show the currency.\n",
        )
        .unwrap();
        fs::write(dir.join("shop.json"),r#"{"name":"shop","summary":"Sample shop helpers.","functions":[{"name":"shop.price","parameters":["item","currency"],"optional":1,"kind":"pure","access":"public","summary":"Formats a price.","parameterDetails":[{"name":"item","type":"string","nullable":false},{"name":"currency","type":"string","nullable":true}],"returnType":"string","examples":["shop.price(\"tea\")"]},{"name":"shop.buy","parameters":["item"],"kind":"action","access":"user","permission":"shop.buy","optional":0,"summary":"Buys an item."},{"name":"shop.stock","parameters":[],"kind":"source","access":"app","optional":0,"summary":"Current stock."},{"name":"shop.search","parameters":["query"],"kind":"async","access":"public","optional":0,"summary":"Searches catalog."}]}"#).unwrap();
        let args = [
            out.display().to_string(),
            "--profile".into(),
            dir.display().to_string(),
        ];
        assert_eq!(
            command(&args).unwrap(),
            format!("{}: Shop profile", out.display())
        );
        let before = Profile::load(&dir).unwrap();
        let after = Profile::load(&out).unwrap();
        assert_eq!(before.name, after.name);
        assert!(after.modules.is_empty());
        assert!(!out.join("modules").exists());
        assert!(read(&out.join("profile.json")).unwrap().field("modules").as_record().is_none());
        assert_eq!(before.docs, after.docs);
        assert_eq!(before.prelude, after.prelude);
        assert_eq!(before.prelude_docs, after.prelude_docs);
        assert_eq!(before.libraries, after.libraries);
        let screen = dir.join("cart.loom");
        fs::write(&screen,"import shop\nVStack { PriceBadge(item: \"tea\")\nButton(\"Buy\") { shop.buy(\"tea\") } }\n").unwrap();
        let mut env = Environment::default();
        after.configure(&mut env).unwrap();
        assert!(env.check(&screen).unwrap().ok());
        let flags = [
            "--prelude".into(),
            out.join("prelude.loom").display().to_string(),
            "--library".into(),
            out.join("libraries/shop.json").display().to_string(),
        ];
        let config = Arguments::parse("check", &flags, &["--prelude", "--library"], &[])
            .unwrap()
            .environment()
            .unwrap();
        assert!(config.env.check(&screen).unwrap().ok());
        fs::remove_dir_all(dir).unwrap()
    }

    #[test]
    fn host_modules_roundtrip() {
        let root = std::env::temp_dir().join(format!("loom-export-modules-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let out = root.join("host");
        fs::create_dir_all(root.join("a")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        fs::write(
            root.join("profile.json"),
            r#"{"name":"Sample","libraries":[],"modules":{"host:one":"a/same.loom","host:alias":"a/same.loom","host:two":"b/same.loom","host:Case":"b/extra.loom","host:case":"b/extra.loom","host:..":"a/same.loom","host:relative":"relative.loom"}}"#,
        )
        .unwrap();
        fs::write(
            root.join("a/same.loom"),
            "import other from \"host:two\"\r\nfunc caption() = \"café \" + other.suffix()\r\n",
        )
        .unwrap();
        fs::write(root.join("b/same.loom"), "func suffix() = \"雪\"\n").unwrap();
        fs::write(root.join("b/extra.loom"), "let label = \"Alias\"\n").unwrap();
        fs::write(
            root.join("local.loom"),
            "import first from \"host:one\"\nfunc message() = first.caption()\n",
        )
        .unwrap();
        // A named host module has a logical identifier, not a local
        // directory. The existing resolver rejects its relative imports.
        fs::write(
            root.join("relative.loom"),
            "import local from \"./local.loom\"\nfunc message() = local.message()\n",
        )
        .unwrap();
        let unresolved = root.join("unresolved.loom");
        fs::write(
            &unresolved,
            "import relative from \"host:relative\"\nText(relative.message())\n",
        )
        .unwrap();
        let screen = root.join("page.loom");
        fs::write(
            &screen,
            "import local from \"./local.loom\"\nimport alias from \"host:alias\"\nimport upper from \"host:Case\"\nimport lower from \"host:case\"\nVStack { Text(local.message())\nText(alias.caption())\nText(upper.label + lower.label) }\n",
        )
        .unwrap();
        let before = Profile::load(&root).unwrap();
        let expected = before.modules.clone();
        let mut env = Environment::default();
        before.configure(&mut env).unwrap();
        assert!(env.check(&screen).unwrap().ok());
        let rejected = env.check(&unresolved).unwrap();
        assert!(!rejected.ok());

        command(&[
            out.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
        ])
        .unwrap();
        let after = Profile::load(&out).unwrap();
        assert_eq!(after.modules, expected);
        let manifest = read(&out.join("profile.json")).unwrap();
        let paths = manifest.field("modules").as_record().unwrap();
        for (i, (name, source)) in expected.iter().enumerate() {
            let path = format!("modules/{i}.loom");
            assert_eq!(paths.get(name).and_then(Value::as_str), Some(path.as_str()));
            assert_eq!(fs::read(out.join(path)).unwrap(), source.as_bytes());
        }
        let mut env = Environment::default();
        after.configure(&mut env).unwrap();
        assert!(env.check(&screen).unwrap().ok());
        assert_eq!(env.check(&unresolved).unwrap().json(), rejected.json());

        let again = root.join("again");
        command(&[
            again.display().to_string(),
            "--profile".into(),
            out.display().to_string(),
        ])
        .unwrap();
        assert_eq!(
            fs::read(out.join("profile.json")).unwrap(),
            fs::read(again.join("profile.json")).unwrap()
        );
        assert_eq!(Profile::load(&again).unwrap().modules, expected);
        // Existing destination with a changed set: stale files are
        // not registered by the new manifest.
        fs::write(
            root.join("profile.json"),
            r#"{"name":"Sample","libraries":[],"modules":{"host:two":"b/same.loom"}}"#,
        )
        .unwrap();
        command(&[
            out.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
        ])
        .unwrap();
        let remaining = Profile::load(&out).unwrap();
        assert_eq!(remaining.modules.len(), 1);
        assert_eq!(remaining.modules["host:two"], expected["host:two"]);
        let mut env = Environment::default();
        remaining.configure(&mut env).unwrap();
        assert!(!env.check(&screen).unwrap().ok());
        fs::write(root.join("profile.json"), r#"{"name":"Sample","libraries":[]}"#).unwrap();
        command(&[
            out.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
        ])
        .unwrap();
        assert!(Profile::load(&out).unwrap().modules.is_empty());
        assert!(read(&out.join("profile.json")).unwrap().field("modules").as_record().is_none());
        fs::remove_dir_all(root).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn module_export_refuses_symlink_destination() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("loom-export-links-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let out = root.join("host");
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::create_dir(&out).unwrap();
        fs::write(
            root.join("profile.json"),
            r#"{"name":"Sample","libraries":[],"modules":{"host:one":"a.loom"}}"#,
        )
        .unwrap();
        fs::write(root.join("a.loom"), "let label = 1\n").unwrap();
        fs::write(outside.join("0.loom"), "untouched").unwrap();
        let args = [
            out.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
        ];
        symlink(&outside, out.join("modules")).unwrap();
        assert!(command(&args).unwrap_err().contains("outside the profile"));
        assert_eq!(fs::read_to_string(outside.join("0.loom")).unwrap(), "untouched");
        assert!(!out.join("profile.json").exists());
        fs::remove_file(out.join("modules")).unwrap();

        fs::create_dir(out.join("modules")).unwrap();
        symlink(outside.join("0.loom"), out.join("modules/0.loom")).unwrap();
        assert!(command(&args).unwrap_err().contains("outside the profile"));
        assert_eq!(fs::read_to_string(outside.join("0.loom")).unwrap(), "untouched");
        assert!(!out.join("profile.json").exists());
        fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn overridden_prelude_retains_contract_and_reference() {
        let root = std::env::temp_dir().join(format!("loom-reference-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let out = root.join("host");
        let active = root.join("active.loom");
        let silent = root.join("silent.loom");
        fs::write(root.join("profile.json"),r#"{"name":"Sample","prelude":"silent.loom","referencePrelude":"silent.loom","contracts":"catalog.json","libraries":[]}"#).unwrap();
        fs::write(&active,r#"component Action(h = 32) { Text("Open").frame(height: h).id("press").accessibility(role: "button").onTap { emit("open") } }"#).unwrap();
        fs::write(&silent,r#"component Action(h = 32) { Text("Open").frame(height: h).id("press").accessibility(role: "button") }"#).unwrap();
        fs::write(root.join("catalog.json"),r#"{"Action":{"family":"test","version":1,"summary":"","parameters":["h = 32"],"sample":"","events":{"open":[0]},"ids":["press"],"roles":["button"]}}"#).unwrap();
        command(&[
            out.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
            "--prelude".into(),
            active.display().to_string(),
        ])
        .unwrap();
        let loaded = Profile::load(&out).unwrap();
        assert_eq!(loaded.contracts.keys().collect::<Vec<_>>(), ["Action"]);
        assert_eq!(
            loaded.reference_prelude.unwrap(),
            fs::read_to_string(&silent).unwrap()
        );
        let mut args = vec!["--profile".into(), out.display().to_string()];
        let (report, passed) = contracts::command(&args).unwrap();
        assert!(passed);
        assert_eq!(json::parse(&report).unwrap().integer("events"), Some(1));
        args.extend(["--prelude".into(), silent.display().to_string()]);
        let (report, passed) = contracts::command(&args).unwrap();
        assert!(passed);
        assert_eq!(
            json::parse(&report)
                .unwrap()
                .field("conditional")
                .field("Action"),
            &Value::list(vec![Value::string("event missing open")])
        );
        args.extend(["--reference".into(), active.display().to_string()]);
        assert!(!contracts::command(&args).unwrap().1);
        fs::remove_dir_all(root).unwrap()
    }
}
