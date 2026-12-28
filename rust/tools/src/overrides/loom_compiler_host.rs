//! The Loom compiler as the `Compiler` of the screen resolver: compile errors, the library access check
//! and the state names of a document.

use super::{
    compile_cache::{Failure, Modules},
    module_overrides::Compiler,
};
use loom_compiler::{Document, Options, Prelude, Trust, libraries::Libraries};
use std::collections::BTreeMap;

/// `LoomCompilation.document` over `loom_compiler::compile`, with the standard libraries.
pub struct LoomCompiler {
    pub libraries: Libraries,
}

impl Default for LoomCompiler {
    fn default() -> Self {
        Self {
            libraries: Libraries::standard(),
        }
    }
}

fn trust_name(trust: Trust) -> &'static str {
    match trust {
        Trust::Untrusted => "untrusted",
        Trust::User => "user",
        Trust::App => "app",
    }
}

impl Compiler for LoomCompiler {
    type Doc = Document;

    fn compile(
        &self,
        source: &str,
        prelude: Option<&str>,
        trust: Trust,
        _refuses_sensitive: bool,
        modules: Option<Modules>,
        source_id: Option<&str>,
    ) -> Result<Document, Failure> {
        let fail = |message: String| Failure {
            message,
            transient: false,
        };
        let prelude = match prelude {
            Some(text) => Some(Prelude::parse(text).map_err(|e| fail(e.to_string()))?),
            None => None,
        };
        let options = Options {
            trust,
            prelude: prelude.as_ref(),
            libraries: &self.libraries,
            resolver: modules,
            source_id,
            lints: false,
            pixels: false,
        };
        loom_compiler::compile(source, &options)
            .map(|compiled| compiled.document)
            .map_err(|e| fail(e.to_string()))
    }

    fn violation(&self, doc: &Document, trust: Trust, _refuses_sensitive: bool) -> Option<String> {
        for name in &doc.functions {
            let Some(function) = self.libraries.function(name) else {
                return Some(format!("unknown function {name}"));
            };
            if trust < function.access {
                return Some(format!(
                    "{name} needs {} access; this screen is {}",
                    trust_name(function.access),
                    trust_name(trust)
                ));
            }
        }
        None
    }

    fn state_names(&self, doc: &Document) -> Vec<String> {
        doc.state.iter().map(|slot| slot.name.to_string()).collect()
    }

    fn is_sensitive(&self, doc: &Document) -> bool {
        use loom_compiler::Value;
        match doc.meta.get("sensitive") {
            Some(Value::Bool(flag)) => *flag,
            Some(Value::Int(number)) => *number != 0,
            Some(Value::String(text)) => !text.is_empty(),
            _ => false,
        }
    }

    fn libraries(&self, _refuses_sensitive: bool) -> BTreeMap<String, String> {
        self.libraries
            .all()
            .map(|library| {
                let functions: Vec<String> =
                    library.functions.iter().map(|f| f.signature()).collect();
                (library.name.clone(), functions.join(";"))
            })
            .collect()
    }
}
