use crate::Value;
use std::collections::BTreeMap;

pub mod cursor;

#[path = "../../tools/src/lsp/completion.rs"]
pub mod completion;
#[path = "../../tools/src/lsp/index.rs"]
pub mod index;

#[path = "../../tools/src/lsp/entries.rs"]
pub mod entries;
#[path = "../../tools/src/lsp/physics.rs"]
pub mod physics;
#[path = "../../tools/src/lsp/symbols.rs"]
pub mod symbols;
#[path = "../../tools/src/lsp/units.rs"]
pub mod units;

pub trait Fields {
    fn field(&self, name: &str) -> &Value;
    fn string(&self, name: &str) -> Option<&str>;
    fn integer(&self, name: &str) -> Option<i64>;
    fn contains(&self, name: &str) -> bool;
}

impl Fields for Value {
    fn field(&self, name: &str) -> &Value {
        self.as_record()
            .and_then(|r| r.get(name))
            .unwrap_or(&Value::Null)
    }
    fn string(&self, name: &str) -> Option<&str> {
        self.field(name).as_str()
    }
    fn integer(&self, name: &str) -> Option<i64> {
        match self.field(name) {
            Value::Int(n) => Some(*n),
            Value::Double(n)
                if n.is_finite()
                    && n.fract() == 0.
                    && *n >= i64::MIN as f64
                    && *n < -(i64::MIN as f64) =>
            {
                Some(*n as i64)
            }
            _ => None,
        }
    }
    fn contains(&self, name: &str) -> bool {
        self.as_record().is_some_and(|r| r.get(name).is_some())
    }
}

pub struct Hints {
    pub libraries: Vec<String>,
    pub choices: BTreeMap<String, (Vec<String>, String)>,
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub images: Vec<index::Search>,
    pub points: Vec<entries::Entry>,
}

impl Default for Hints {
    fn default() -> Self {
        Self {
            libraries: ["format", "text", "time", "motion", "p2d", "g3d", "audio"]
                .map(String::from)
                .to_vec(),
            choices: BTreeMap::new(),
            colors: vec![],
            fonts: vec![],
            images: vec![],
            points: vec![],
        }
    }
}

impl From<&Value> for Hints {
    fn from(value: &Value) -> Self {
        if value.as_record().is_none() {
            return Self::default();
        }
        let words = |v: &Value| {
            v.as_list()
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let choices = value.field("stringChoices").as_record().map(|record| {
            record
                .iter()
                .map(|(call, v)| {
                    let detail = v.string("detail").unwrap_or_default().to_owned();
                    (call.to_string(), (words(v.field("values")), detail))
                })
                .collect()
        });
        Self {
            libraries: words(value.field("libraryOrder")),
            choices: choices.unwrap_or_default(),
            colors: words(value.field("colors")),
            fonts: words(value.field("fonts")),
            images: words(value.field("images")).iter().map(|s| index::Search::new(s)).collect(),
            points: value.field("points").as_list().unwrap_or_default().iter().map(|v| {
                entries::Entry {
                    access: match v.integer("access") {
                        Some(0) => Some(crate::Trust::Untrusted),
                        Some(1) => Some(crate::Trust::User),
                        Some(2) => Some(crate::Trust::App),
                        _ => None,
                    },
                    ..entries::Entry::new(v.string("name").unwrap_or_default(), "string", "Extension Points",
                        v.string("signature").unwrap_or_default(), v.string("summary").unwrap_or_default())
                }
            }).collect(),
        }
    }
}

pub fn parse_module(source: &str) -> Option<crate::syntax::FileAst> {
    use crate::{Lexer, Parser, syntax::Stmt};
    let tokens = Lexer::new(source, 0, 1).tokens().ok()?;
    let file = Parser::new(tokens, false).file(false).ok()?;
    let is_module = file.roots.is_empty()
        && file.handlers.is_empty()
        && file.sources.is_empty()
        && file.meta.is_empty()
        && file.requirements.is_empty()
        && file.shaders.is_empty()
        && file.voxels.is_empty()
        && file.game_assets.is_empty()
        && file.title.is_empty()
        && file
            .state
            .iter()
            .all(|(name, _, _)| file.constant_names.contains(name))
        && (!file.components.is_empty()
            || !file.functions.is_empty()
            || file.action_functions.values().any(|f| {
                !f.is_async
                    && matches!(
                        f.body.as_slice(),
                        [Stmt::Host(..) | Stmt::CallAction { .. }]
                    )
            })
            || !file.state.is_empty()
            || !file.types.is_empty()
            || !file.module_imports.is_empty());
    is_module.then_some(file)
}
