pub mod manifest;
use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;

use crate::PropKey;
use crate::{Value, json};

use crate::features::{self, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionKind {
    Pure,
    Action,
    Source,
    Async,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<String>,
    pub optional: usize,
    pub kind: FunctionKind,
    pub waits: bool,
    pub return_type: Option<String>,
    pub refusal: Option<String>,
    pub sensitive: Option<String>,
    pub access: crate::Trust,
}

impl Function {
    pub fn arity(&self) -> RangeInclusive<usize> {
        self.parameters.len() - self.optional..=self.parameters.len()
    }

    pub fn signature(&self) -> String {
        let first_optional = self.parameters.len() - self.optional;
        let params: Vec<String> = self
            .parameters
            .iter()
            .enumerate()
            .map(|(i, p)| if i >= first_optional { format!("{p}?") } else { p.clone() })
            .collect();
        format!("{}({})", self.name, params.join(", "))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub name: String,
    pub summary: String,
    pub binding: Option<String>,
    pub functions: Vec<Function>,
    pub modifiers: Vec<Function>,
}

impl Library {
    pub fn from_json(text: &str) -> Result<Library, String> {
        let value = json::read(text.as_bytes(), 1 << 20, 8, false).ok_or("a library manifest must be JSON")?;
        Self::from_value(&value)
    }

    pub(crate) fn from_value(value: &Value) -> Result<Library, String> {
        let text = |v: Option<&Value>, what: &str| {
            v.and_then(Value::as_str).map(str::to_owned).ok_or(format!("{what} must be text"))
        };
        let record = value.as_record().ok_or("a library manifest is a JSON object")?;
        let name = text(record.get("name"), "name")?;
        let summary = text(record.get("summary"), "summary").unwrap_or_default();
        let mut functions = Vec::new();
        for f in record.get("functions").and_then(Value::as_list).ok_or("functions must be a list")? {
            let f = f.as_record().ok_or("each function is a JSON object")?;
            let function_name = text(f.get("name"), "a function's name")?;
            let parameters = match f.get("parameters") {
                None => Vec::new(),
                Some(list) => list
                    .as_list()
                    .ok_or(format!("{function_name}: parameters must be a list"))?
                    .iter()
                    .map(|p| p.as_str().map(str::to_owned).ok_or(format!("{function_name}: parameters are text")))
                    .collect::<Result<Vec<_>, _>>()?,
            };
            let optional =
                f.get("optional").and_then(Value::as_int).unwrap_or(0).clamp(0, parameters.len() as i64) as usize;
            let kind = match f.get("kind").and_then(Value::as_str) {
                Some("source") => FunctionKind::Source,
                Some("action") => FunctionKind::Action,
                Some("async") => FunctionKind::Async,
                _ => FunctionKind::Pure,
            };
            let prefix = format!("{name}.");
            let full = if function_name.starts_with(&prefix) { function_name } else { prefix + &function_name };
            let waits = matches!(f.get("timeout"), Some(Value::Null));
            let access = match f.get("access") {
                None => crate::Trust::Untrusted,
                Some(value) => match value.as_str() {
                    Some("public") => crate::Trust::Untrusted,
                    Some("user") => crate::Trust::User,
                    Some("app") => crate::Trust::App,
                    _ => return Err(format!("{full}: unknown access")),
                },
            };
            let return_type = f.get("returnType").and_then(Value::as_str).map(str::to_owned);
            let refusal = f.get("refusal").and_then(Value::as_str).map(str::to_owned);
            let sensitive = f.get("sensitive").and_then(Value::as_str).map(str::to_owned);
            functions.push(Function {
                name: full,
                parameters,
                optional,
                kind,
                waits,
                access,
                return_type,
                refusal,
                sensitive,
            });
        }
        let mut modifiers = Vec::new();
        for m in record.get("modifiers").and_then(Value::as_list).unwrap_or_default() {
            let m = m.as_record().ok_or("each modifier is a JSON object")?;
            let modifier_name = text(m.get("name"), "a modifier's name")?;
            if features::find(Kind::Modifier, &modifier_name).is_some() || PropKey::named(&modifier_name).is_some() {
                return Err(format!(".{modifier_name} is a modifier of the language"));
            }
            let parameters = match m.get("parameters") {
                None => Vec::new(),
                Some(list) => list
                    .as_list()
                    .ok_or(format!("{modifier_name}: parameters must be a list"))?
                    .iter()
                    .map(|p| p.as_str().map(str::to_owned).ok_or(format!("{modifier_name}: parameters are text")))
                    .collect::<Result<Vec<_>, _>>()?,
            };
            let optional =
                m.get("optional").and_then(Value::as_int).unwrap_or(0).clamp(0, parameters.len() as i64) as usize;
            modifiers.push(Function {
                name: modifier_name,
                parameters,
                optional,
                kind: FunctionKind::Pure,
                waits: false,
                return_type: None,
                refusal: None,
                sensitive: None,
                access: crate::Trust::App,
            });
        }
        let binding = record.get("binding").and_then(Value::as_str).map(String::from);
        Ok(Library { name, summary, functions, modifiers, binding })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Libraries {
    libraries: BTreeMap<String, Library>,
    functions: HashMap<String, Function>,
    async_functions: HashMap<String, Function>,
}

const STANDARD: [&str; 13] = [
    include_str!("../libraries/theme.json"),
    include_str!("../libraries/format.json"),
    include_str!("../libraries/text.json"),
    include_str!("../libraries/time.json"),
    include_str!("../libraries/motion.json"),
    include_str!("../libraries/p2d.json"),
    include_str!("../libraries/g3d.json"),
    include_str!("../libraries/audio.json"),
    include_str!("../libraries/events.json"),
    include_str!("../libraries/journal.json"),
    include_str!("../libraries/scroll.json"),
    include_str!("../libraries/haptic.json"),
    include_str!("../libraries/effects.json"),
];

impl Libraries {
    pub fn standard() -> Libraries {
        let mut out = Libraries::default();
        for text in STANDARD {
            out.declare(Library::from_json(text).expect("the standard libraries are valid manifests"));
        }
        out
    }

    pub fn declare_if_absent(&mut self, library: Library) {
        if !self.has_library(&library.name) {
            self.declare(library);
        }
    }

    pub fn declare(&mut self, library: Library) {
        if let Some(old) = self.libraries.get(&library.name) {
            for f in &old.functions {
                if f.kind == FunctionKind::Async {
                    self.async_functions.remove(&f.name);
                    if self.functions.get(&f.name).is_some_and(|g| g.kind == FunctionKind::Async) {
                        self.functions.remove(&f.name);
                    }
                } else {
                    self.functions.remove(&f.name);
                }
            }
        }
        for f in &library.functions {
            if f.kind == FunctionKind::Async {
                self.async_functions.insert(f.name.clone(), f.clone());
                self.functions.entry(f.name.clone()).or_insert_with(|| f.clone());
            } else {
                self.functions.insert(f.name.clone(), f.clone());
            }
        }
        self.libraries.insert(library.name.clone(), library);
    }

    pub fn all(&self) -> impl Iterator<Item = &Library> {
        self.libraries.values()
    }

    pub fn library(&self, name: &str) -> Option<&Library> {
        self.libraries.get(name)
    }

    pub fn has_library(&self, name: &str) -> bool {
        self.libraries.contains_key(name)
    }

    pub fn modifier<'a>(&'a self, name: &str, mut imported: impl FnMut(&str) -> bool) -> Option<&'a Function> {
        self.libraries.values().filter(|l| imported(&l.name)).find_map(|l| l.modifiers.iter().find(|m| m.name == name))
    }

    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.get(name)
    }

    pub fn function_of_kind(&self, name: &str, kind: FunctionKind) -> Option<&Function> {
        if kind == FunctionKind::Async {
            return self.async_functions.get(name);
        }
        self.functions.get(name).filter(|f| f.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_declares_modifiers_of_the_app_s_own() {
        let text = r#"{"name": "look", "functions": [], "modifiers": [{"name": "sheen", "parameters": ["color"], "optional": 1}]}"#;
        let mut libraries = Libraries::standard();
        libraries.declare(Library::from_json(text).unwrap());
        let sheen = libraries.modifier("sheen", |l| l == "look").unwrap();
        assert_eq!((sheen.arity(), sheen.signature()), (0..=1, "sheen(color?)".into()));
        assert!(libraries.modifier("sheen", |_| false).is_none(), "only when the page imports it");
        for taken in ["padding", "opacity", "hoverColor", "onTap"] {
            let text = format!(r#"{{"name": "look", "functions": [], "modifiers": [{{"name": "{taken}"}}]}}"#);
            assert_eq!(Library::from_json(&text), Err(format!(".{taken} is a modifier of the language")));
        }
    }

    #[test]
    fn the_standard_libraries_load() {
        let libraries = Libraries::standard();
        let tick = libraries.function_of_kind("time.tick", FunctionKind::Source).unwrap();
        assert_eq!(tick.arity(), 1..=4);
        assert!(libraries.has_library("journal") && !libraries.has_library("app"));
    }

    #[test]
    fn ui_uses_the_host_signatures_and_access_levels() {
        let text = r#"{"name": "ui", "functions": [{"name": "pass", "parameters": ["key"]}, {"name": "menu", "parameters": []}]}"#;
        let mut libraries = Libraries::standard();
        assert!(!libraries.has_library("ui"));
        libraries.declare(Library::from_json(text).unwrap());
        let pass = libraries.function_of_kind("ui.pass", FunctionKind::Pure).unwrap();
        assert_eq!(pass.arity(), 1..=1);
        assert!(libraries.function("ui.menu").is_some());
        let host =
            r#"{"name":"ui","functions":[{"name":"ui.pass","kind":"action","access":"user"},{"name":"ui.menu","kind":"action","access":"user"}]}"#;
        libraries.declare(Library::from_json(host).unwrap());
        libraries.declare_if_absent(Library::from_json(text).unwrap());
        let pass = libraries.function_of_kind("ui.pass", FunctionKind::Action).unwrap();
        assert_eq!(pass.arity(), 0..=0);
        assert_eq!(pass.access, crate::Trust::User);
        assert!(libraries.function("ui.menu").is_some());
    }

    #[test]
    fn functions_take_their_library_name() {
        let text = r#"{"name": "host", "summary": "", "functions": [{"name": "share", "parameters": ["text", "title"], "optional": 1, "kind": "action"}]}"#;
        let library = Library::from_json(text).unwrap();
        assert_eq!(library.functions[0].name, "host.share");
        assert_eq!(library.functions[0].signature(), "host.share(text, title?)");
    }

    #[test]
    fn manifests_preserve_sensitive_tag() {
        let text = r#"{"name":"shop","summary":"Shop.","functions":[{"name":"shop.pay","parameters":["amount"],"optional":0,"kind":"action","access":"user","summary":"Pays.","sensitive":"money"},{"name":"shop.view","parameters":[],"optional":0,"kind":"pure","access":"public","summary":"Views."}]}"#;
        let from_manifest = Library::from_manifest(text.as_bytes()).unwrap();
        assert_eq!(from_manifest.functions[0].sensitive.as_deref(), Some("money"));
        assert_eq!(from_manifest.functions[1].sensitive, None);
        let from_json = Library::from_json(text).unwrap();
        assert_eq!(from_json.functions[0].sensitive.as_deref(), Some("money"));
        assert_eq!(from_json.functions[1].sensitive, None);
        assert_eq!(
            Library::from_manifest(text.replace("money", "cash").as_bytes()).unwrap_err(),
            "invalid function sensitivity cash"
        );
    }
}
