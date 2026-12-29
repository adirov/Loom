pub mod manifest;
use crate::Value;
use crate::{check::Environment, files, json, protocol::Fields};
use loom_compiler::{Prelude, libraries::Library};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Default)]
pub struct Profile {
    pub name: String,
    pub prelude: Option<String>,
    pub prelude_path: Option<std::path::PathBuf>,
    pub reference_prelude: Option<String>,
    pub prelude_docs: Option<String>,
    pub docs: BTreeMap<String, String>,
    pub modules: BTreeMap<String, String>,
    pub module_paths: BTreeMap<String, std::path::PathBuf>,
    pub icons: Option<loom_vectors::table::Table>,
    pub contracts: crate::catalog::Catalog,
    pub libraries: Vec<Library>,
    pub theme_directory: Option<String>,
}

pub(crate) fn module_source(path: &Path) -> Result<String, String> {
    let text = String::from_utf8(files::bytes(path, 1 << 20, true)?)
        .map_err(|_| "module must be UTF-8 and at most 1 MiB")?;
    Ok(text.replace("\r\n", "\n"))
}

impl Profile {
    pub fn load(dir: &Path) -> Result<Self, String> {
        Self::load_with(dir, &mut |_, _| {}, &mut |_| {})
    }

    pub(crate) fn load_with(
        dir: &Path,
        observe: &mut impl FnMut(&Library, &Value),
        track: &mut impl FnMut(&Path),
    ) -> Result<Self, String> {
        let manifest_path = dir.join("profile.json");
        let body = files::bytes(&manifest_path, 2 << 20, false)?;
        track(&manifest_path);
        std::str::from_utf8(&body).map_err(|_| "Invalid JSON")?;
        let value = json::read(&body, 65_536, 24, true).ok_or("Invalid JSON")?;
        let name = value
            .string("name")
            .ok_or("profile name must be text")?
            .into();
        let mut resolve = |raw: &str| {
            let path = files::profile_path(dir, raw)?;
            track(&path);
            Ok::<_, String>(path)
        };
        let read = |path: &Path| fs::read_to_string(path).map_err(|e| e.to_string());
        let prelude_path = value.string("prelude").map(&mut resolve).transpose()?;
        let prelude = prelude_path.as_deref().map(read).transpose()?;
        let prelude_docs = value
            .string("preludeDocs")
            .map(|raw| read(&resolve(raw)?))
            .transpose()?;
        let mut docs = BTreeMap::new();
        if let Some(entries) = value.field("docs").as_record() {
            for (name, path) in entries.iter() {
                if !name.is_empty()
                    && name.len() <= 64
                    && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                {
                    docs.insert(
                        name.to_string(),
                        read(&resolve(path.as_str().ok_or("doc path must be text")?)?)?,
                    );
                }
            }
        }
        let mut libraries = Vec::new();
        for lib in value
            .field("libraries")
            .as_list()
            .ok_or("profile libraries must be a list")?
        {
            let path = resolve(lib.as_str().ok_or("library path must be text")?)?;
            let (lib, raw) = manifest(&path)?;
            observe(&lib, &raw);
            libraries.push(lib);
        }
        let icons = value
            .string("icons")
            .map(|raw| icon_table(&resolve(raw)?))
            .transpose()?;
        let mut modules = BTreeMap::new();
        let mut module_paths = BTreeMap::new();
        if let Some(paths) = value.field("modules").as_record() {
            for (name, path) in paths.iter() {
                if !name.split_once(':').is_some_and(|(prefix, key)| {
                    !prefix.is_empty()
                        && !key.is_empty()
                        && prefix != "loom"
                        && !name.contains(['/', '\\'])
                }) {
                    return Err(format!("Invalid host module {name}"));
                }
                let path = resolve(path.as_str().ok_or("module path must be text")?)?;
                modules.insert(name.to_string(), module_source(&path)?);
                module_paths.insert(name.to_string(), path);
            }
        }
        let contracts = value
            .string("contracts")
            .map(|raw| crate::catalog::load(&resolve(raw)?))
            .transpose()?
            .unwrap_or_default();
        let reference_prelude = value
            .string("referencePrelude")
            .map(|raw| read(&resolve(raw)?))
            .transpose()?;
        let theme_directory = value
            .field("tooling")
            .string("themeDirectory")
            .filter(|raw| {
                !raw.is_empty()
                    && !raw.starts_with(['/', '\\'])
                    && raw.as_bytes().get(1) != Some(&b':')
                    && !Path::new(raw)
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
            })
            .map(str::to_owned);
        Ok(Self {
            name,
            prelude,
            reference_prelude,
            prelude_docs,
            prelude_path,
            docs,
            libraries,
            contracts,
            icons,
            modules,
            module_paths,
            theme_directory,
        })
    }

    pub fn configure(self, env: &mut Environment) -> Result<(), String> {
        if let Some(source) = self.prelude {
            env.prelude = Some(Prelude::parse(&source).map_err(|e| e.to_string())?)
        }
        env.modules = self.modules;
        for lib in self.libraries {
            env.libraries.declare(lib)
        }
        Ok(())
    }
}

pub(crate) fn manifest(path: &Path) -> Result<(Library, Value), String> {
    let data = files::bytes(path, 2 << 20, false)?;
    let source = std::str::from_utf8(&data).map_err(|_| "Invalid JSON")?;
    let value = json::read(&data, 65_536, 24, true).ok_or("Invalid JSON")?;
    manifest::validate(&value, source)?;
    Ok((Library::from_json(source)?, value))
}

pub fn library(path: &Path) -> Result<Library, String> {
    manifest(path).map(|(lib, _)| lib)
}

pub fn icon_table(path: &Path) -> Result<loom_vectors::table::Table, String> {
    use loom_vectors::{
        table::{MAX_ICON_SET_BYTES, MAX_ICON_SET_ENTRIES, Table},
        vector::Limits,
    };
    if path
        .metadata()
        .is_ok_and(|m| m.len() > MAX_ICON_SET_BYTES as u64)
    {
        return Err("Icon table too large".into());
    }
    let bytes = files::bytes(path, MAX_ICON_SET_BYTES, true)?;
    let table = Table::open(bytes, Limits::SKIN_ICON)?;
    if table.len() > MAX_ICON_SET_ENTRIES {
        return Err("Too many icons".into());
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;
    const WHOLE: &str = r#"{"name":"shop","summary":"S","binding":null,"extra":[1],"functions":[{"name":"shop.buy","parameters":["item","count"],"parameterDetails":[{"name":"item","type":"string","nullable":false},{"name":"count","type":"int","nullable":true}],"optional":1,"kind":"action","access":"app","summary":"Buys","permission":"shop.buy","returnType":null,"examples":["shop.buy(1)","x"],"sensitive":"money"}]}"#;

    #[test]
    fn manifest_types_and_sensitivity() {
        let read = |s: &str| {
            let value = json::read(s.as_bytes(), 65_536, 24, true).ok_or("Invalid JSON")?;
            manifest::validate(&value, s)?;
            Ok::<_, String>(value)
        };
        for (old, new) in [
            ("", ""),
            (r#""extra":[1]"#, r#""extra":[1,]"#),
            (r#""binding":null,"#, ""),
            ("null,\"extra\"", "\"Shop\",\"extra\""),
            (r#""optional":1"#, r#""optional":1.0"#),
            (r#""summary":"S""#, r#""summary":"😀""#),
            (r#""examples":["shop.buy(1)","x"]"#, r#""examples":[]"#),
        ] {
            read(&WHOLE.replace(old, new)).unwrap();
        }
        for (old, new) in [
            (r#""binding":null"#, r#""binding":1"#),
            (r#""optional":1"#, r#""optional":1.5"#),
            (r#""optional":1"#, r#""optional":true"#),
            (r#""optional":1"#, r#""optional":99999999999999999999"#),
            (r#""optional":1"#, r#""optional":01"#),
            (r#""optional":1"#, r#""optional":null"#),
            (r#""optional":1,"#, ""),
            (r#""nullable":true"#, r#""nullable":1"#),
            (r#""nullable":true"#, r#""nullable":null"#),
            (r#","nullable":true"#, ""),
            (r#""summary":"S""#, r#""summary":null"#),
            (r#""summary":"S""#, r#""summary":"\ud800""#),
            (r#""summary":"S""#, "\"summary\":\"\u{1}\""),
            (
                r#""parameters":["item","count"]"#,
                r#""parameters":["item",2]"#,
            ),
            (r#""parameters":["item","count"]"#, r#""parameters":{}"#),
            (r#""examples":["shop.buy(1)","x"]"#, r#""examples":[null]"#),
            (r#""functions":["#, r#""functions":[null,"#),
            (r#""functions":["#, r#""functions":[[],"#),
            (r#""extra":[1]"#, r#""name":"twice""#),
            (r#""sensitive":"money""#, r#""sensitive":7"#),
            ("}]}", "}]"),
        ] {
            assert!(read(&WHOLE.replace(old, new)).is_err(), "{new}");
        }
        for tag in [
            "signIn",
            "security",
            "sessions",
            "account",
            "secrets",
            "money",
            "developer",
            "connection",
        ] {
            let value = read(&WHOLE.replace("money", tag)).unwrap();
            let f = &value.field("functions").as_list().unwrap()[0];
            assert_eq!(f.string("sensitive"), Some(tag));
            let types = f
                .field("parameterDetails")
                .as_list()
                .unwrap()
                .iter()
                .map(|p| {
                    format!(
                        "{}{}",
                        p.string("type").unwrap(),
                        if p.field("nullable") == &Value::Bool(true) {
                            "?"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(types, ["string", "int?"]);
        }
        assert_eq!(
            read(&WHOLE.replace("money", "cash")).unwrap_err(),
            "invalid function sensitivity cash"
        );
    }

    #[test]
    fn profile_rejects_invalid_paths_utf8_and_repeated_keys() {
        let root =
            std::env::temp_dir().join(format!("loom-invalid-profile-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("profile.json");
        for raw in [
            "../outside.json",
            "/etc/passwd",
            r"\outside.json",
            r"C:\outside.json",
        ] {
            fs::write(
                &path,
                format!(
                    r#"{{"name":"Escape","libraries":[{}]}}"#,
                    crate::docs::quote(raw)
                ),
            )
            .unwrap();
            assert!(Profile::load(&root).is_err())
        }
        let mut bytes = br#"{"name":"Shop","libraries":[]}"#.to_vec();
        bytes[10] = 255;
        fs::write(&path, bytes).unwrap();
        assert!(Profile::load(&root).is_err());
        fs::write(&path, r#"{"name":"A","name":"B","libraries":[]}"#).unwrap();
        assert!(Profile::load(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
