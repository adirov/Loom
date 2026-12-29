use super::{documentation::Output, symbols::Document};
use crate::{LoomBridgeAnswer, find, keep};
use loom_compiler::{
    Trust, json,
    language::{
        Fields, Hints,
        completion::Data,
        entries::{Entry, Library},
        index::{Index, Search},
    },
    libraries::Libraries,
    service,
};
use loom_runtime::session::{Input, packet};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

struct EditorIndex {
    hints: Hints,
    completions: Index,
    libraries: Libraries,
    declared: Vec<Arc<Library>>,
    prelude: Option<String>,
    keys: Vec<Search>,
    signatures: BTreeMap<String, String>,
}

pub(crate) fn library_docs(id: u64, input: &[u8]) -> LoomBridgeAnswer {
    use Input::{Int, List, Text};
    crate::bytes(|| {
        packet::page(input, |fields| {
            let List([which, Int(function)]) = fields else {
                return None;
            };
            let library = match which {
                Int(index) => find::<EditorIndex>(id)?
                    .declared
                    .get(usize::try_from(*index).ok()?)?
                    .clone(),
                Text(json) if id == 0 => Arc::new(Library::declared(&json::read(
                    json.as_bytes(),
                    2_000_000,
                    48,
                    true,
                )?)),
                _ => return None,
            };
            let mut out = Output::default();
            if *function == -2 {
                out.count(1);
                out.catalog_entry(None, &library.entry());
            } else {
                let functions = match *function {
                    -1 => library.functions.as_slice(),
                    i => std::slice::from_ref(library.functions.get(usize::try_from(i).ok()?)?),
                };
                out.list(functions, |out, function| {
                    out.catalog_entry(Some(&function.name), &function.entry(&library));
                });
            }
            Some(out.0)
        })?
    })
}

pub(crate) fn index(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let config = json::read(input, 2_000_000, 48, true)?;
            let manifests = config.field("libraries");
            let libraries = service::libraries(Some(manifests)).ok()?;
            let user = config.integer("trust") == Some(1);
            let grants = config.field("grants").as_list();
            let declared: Vec<_> = manifests
                .as_list()?
                .iter()
                .map(|m| Arc::new(Library::declared(m)))
                .collect();
            let available = declared.iter().cloned().map(|mut lib| {
                if user && let Some(grants) = grants {
                    Arc::make_mut(&mut lib).functions.retain(|item| {
                        item.permission.as_deref().is_none_or(|word| {
                            word.is_empty() || grants.iter().any(|g| g.as_str() == Some(word))
                        })
                    });
                }
                lib
            });
            let prelude = config.string("prelude").map(str::to_owned);
            let name = config.string("name").unwrap_or_default();
            let docs = config.string("docs").unwrap_or_default();
            let mut signatures = BTreeMap::new();
            let bundled = include_str!("../../../tools/resources/entries.jsonl")
                .lines()
                .map(|line| {
                    json::parse(line).map(|v| {
                        let entry = Entry::bundled(&v);
                        if let Some(label) = v.string("shortSignature") {
                            signatures.insert(entry.name.clone(), label.to_owned());
                        }
                        entry
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            let completions = Index::new(
                name,
                prelude.as_deref().unwrap_or_default(),
                docs,
                available,
                bundled,
            );
            let hints = Hints::from(&config);
            let keys = config
                .field("keys")
                .as_list()?
                .iter()
                .filter_map(|v| v.as_str().map(Search::new))
                .collect();
            Some(EditorIndex {
                hints,
                completions,
                declared,
                libraries,
                prelude,
                keys,
                signatures,
            })
        },
    )
}

fn library_call(entry: &Entry) -> Option<(&str, &str)> {
    entry.access?;
    if !matches!(entry.kind, "pure" | "source" | "action" | "async") {
        return None;
    }
    let call = entry.insert.as_deref()?.strip_suffix(')')?;
    let (function, _) = call.split_once('(')?;
    let (library, member) = function.split_once('.')?;
    (!library.is_empty() && !member.is_empty()).then_some((library, function))
}

impl Output {
    fn entry_fields(&mut self, entry: &Entry) {
        self.text(&entry.name);
        self.text(entry.kind);
        self.text(&entry.signature);
        self.text(&entry.category);
        self.list(&entry.parameters, Self::parameter);
        self.optional(entry.returns.as_deref());
        self.0.push(match entry.access {
            None => 255,
            Some(Trust::Untrusted) => 0,
            Some(Trust::User) => 1,
            Some(Trust::App) => 2,
        });
        self.optional(entry.permission.as_deref());
        self.text(&entry.summary);
        self.text(&entry.detail);
        self.optional(entry.example.as_deref());
        self.optional(entry.insert.as_deref());
    }

    fn catalog_entry(&mut self, function: Option<&str>, entry: &Entry) {
        self.optional(function);
        self.entry_fields(entry);
        self.0.push(0);
    }

    pub(super) fn entry(&mut self, entry: &Entry) {
        self.entry_fields(entry);
        if let Some(range) = &entry.declaration {
            self.0.push(1);
            self.range(range);
        } else if let Some((library, function)) = library_call(entry) {
            self.0.push(2);
            self.text(library);
            self.text(function);
        } else {
            self.0.push(0);
        }
    }
}

pub(super) fn query(
    request: &[u8],
    ask: &dyn Fn(u32, Vec<u8>) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    packet::page(request, |input| {
        let Input::List(
            [
                Input::Int(index),
                Input::Int(document),
                Input::Int(cursor),
                Input::Int(trust),
                id,
                Input::Bool(modules),
                Input::Text(command),
            ],
        ) = input
        else {
            return None;
        };
        let index = find::<EditorIndex>(u64::try_from(*index).ok()?)?;
        let cached = find::<Mutex<Document>>(u64::try_from(*document).ok()?)?;
        let doc = cached.try_lock().ok()?;
        let trust = match trust {
            2 => Trust::App,
            1 => Trust::User,
            _ => Trust::Untrusted,
        };
        let prelude = index
            .prelude
            .as_deref()
            .and_then(|s| service::prelude(s).ok());
        let data = Data {
            source: &doc.source,
            units: &doc.units,
            symbols: &doc.symbols,
            index: &index.completions,
            hints: &index.hints,
            localized_keys: &|| &index.keys,
            trust,
            prelude: prelude.as_deref(),
            libraries: &index.libraries,
            modules: &BTreeMap::new(),
            resolver: &|path, importer| service::module(ask, path, importer).map(|m| m.0),
            has_modules: *modules,
            source_id: if let Input::Text(id) = id {
                Some(*id)
            } else {
                None
            },
            cursor: usize::try_from(*cursor).ok()?.min(doc.units.len()),
        };
        let mut out = Output::default();
        match *command {
            "modules" => {
                out.list(data.browser_modules(), |out, item| {
                    let mut doc = (*item.doc).clone();
                    let head = doc.signature.strip_prefix("let ").unwrap_or(&doc.signature);
                    let name = head.split('(').next().unwrap_or(&doc.name);
                    let prefix = name.strip_suffix(&doc.name).unwrap_or_default();
                    doc.insert = Some(format!("{prefix}{}", item.insert));
                    out.entry(&doc);
                });
            }
            "complete" | "members" => {
                let (range, items) = if *command == "members" {
                    data.typed_at_cursor()?
                } else {
                    data.complete()
                };
                out.range(&range);
                out.list(&items, |out, item| {
                    out.text(&item.label);
                    out.text(&item.insert);
                    out.text(&item.detail);
                    out.text(item.kind);
                    out.0.push(u8::from(item.retriggers));
                    out.entry(&item.doc);
                });
            }
            "compact" => {
                let call =
                    loom_compiler::language::cursor::signature_call(data.units, data.cursor)?;
                let name = call.callee;
                let params = data
                    .symbols
                    .components
                    .iter()
                    .find(|c| loom_strings::equal(&c.name, &name))
                    .map(|c| &c.parameters)
                    .or_else(|| {
                        data.index
                            .components
                            .iter()
                            .find(|c| loom_strings::equal(&c.item.label, &name))
                            .map(|c| &c.item.doc.parameters)
                    });
                if let Some(params) = params {
                    let labels = params
                        .iter()
                        .map(|p| format!("{}:", p.name))
                        .collect::<Vec<_>>()
                        .join(" ");
                    out.text(&format!("{name}({labels})"));
                } else if let Some(label) = index.signatures.get(&name) {
                    out.text(label);
                } else {
                    out.text(&data.help(data.cursor)?.entry.signature);
                }
            }
            "signature" => {
                let help = data.help(data.cursor)?;
                out.count(help.active as usize);
                out.entry(&help.entry);
            }
            "documentation" => {
                let (range, entry) = data.documentation()?;
                out.range(&range);
                out.entry(&entry);
            }
            _ => return None,
        }
        Some(out.0)
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_library_call_identifies_an_editor_entry() {
        let manifest = json::parse(
            r#"{"name":"inbox","functions":[{"name":"inbox.messages.read","kind":"async","parameters":["id"]}]}"#,
        )
        .unwrap();
        let library = Library::declared(&manifest);
        let mut entry = library.functions[0].entry(&library);
        assert_eq!(entry.name, "read");
        assert_eq!(library_call(&entry), Some(("inbox", "inbox.messages.read")));
        entry.kind = "string";
        assert_eq!(library_call(&entry), None);
        entry.kind = "pure";
        for call in [
            "read(id: )",
            "inbox.read",
            "inbox.read(",
            ".read()",
            "inbox.()",
        ] {
            entry.insert = Some(call.into());
            assert_eq!(library_call(&entry), None);
        }
        entry.access = None;
        entry.insert = Some("module.read(id: )".into());
        assert_eq!(library_call(&entry), None);
    }
}
