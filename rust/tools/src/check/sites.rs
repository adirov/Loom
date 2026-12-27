use crate::cost::Site;
use loom_compiler::{Document, NodeKind, syntax::View};
use std::path::Path;

#[cfg(test)]
pub(super) fn collect(
    file: &Path,
    source: &str,
    doc: &Document,
    resolve: loom_compiler::Resolver<'_>,
) -> Vec<Option<Site>> {
    collect_paths(file, source, doc, resolve, false)
}
pub(super) fn collect_paths(
    file: &Path,
    source: &str,
    doc: &Document,
    resolve: loom_compiler::Resolver<'_>,
    full_paths: bool,
) -> Vec<Option<Site>> {
    let mut map = SourceMap {
        full_paths,
        doc,
        sites: vec![None; doc.nodes.len()],
        components: Default::default(),
        remaining: doc.nodes.len().saturating_mul(12) + 128,
    };
    let Ok(ast) = loom_compiler::parse(source) else {
        return map.sites;
    };
    for (name, component) in &ast.components {
        map.components
            .insert(name.clone(), (file.to_owned(), component.clone()));
    }
    let mut budget = 4 << 20;
    for module in &ast.module_imports {
        if let Ok(input) = resolve(&module.path, file.to_str()) {
            if input.text.len() > budget {
                break;
            }
            budget -= input.text.len();
            if let Ok(loaded) = loom_compiler::parse(&input.text) {
                for (name, component) in loaded.components {
                    let name = module
                        .alias
                        .as_ref()
                        .map(|a| format!("{a}.{name}"))
                        .unwrap_or(name);
                    map.components
                        .entry(name)
                        .or_insert_with(|| (input.id.clone().into(), component));
                }
            }
        }
    }
    map.roots(Origin { file, caller: None }, &ast.roots, doc.root, 0);
    map.sites
}

use loom_compiler::syntax::Component;
use std::{collections::BTreeMap, path::PathBuf, rc::Rc};
struct SourceMap<'a> {
    full_paths: bool,
    doc: &'a Document,
    sites: Vec<Option<Site>>,
    components: BTreeMap<String, (PathBuf, Rc<Component>)>,
    remaining: usize,
}
#[derive(Clone, Copy)]
struct Origin<'a> {
    file: &'a Path,
    caller: Option<(&'a Origin<'a>, &'a [View])>,
}
impl<'a> Origin<'a> {
    fn expand(self, views: &'a [View], out: &mut Vec<(Self, &'a View)>, remaining: &mut usize) {
        for view in views {
            if *remaining == 0 {
                return;
            }
            *remaining -= 1;
            let (name, fallback) = match view {
                View::Local(..) => continue,
                View::Content => ("content", None),
                View::Slot(name, _, fallback, _) => (name.as_str(), fallback.as_deref()),
                _ => {
                    out.push((self, view));
                    continue;
                }
            };
            if let Some((parent, children)) = self.caller {
                if let Some(body) = children.iter().find_map(|v| match v {
                    View::Slot(key, _, Some(body), _) if key == name => Some(body),
                    _ => None,
                }) {
                    parent.expand(body, out, remaining);
                    continue;
                }
                if name == "content" && children.iter().any(|v| !matches!(v, View::Slot(..))) {
                    for child in children {
                        if !matches!(child, View::Slot(..)) {
                            parent.expand(std::slice::from_ref(child), out, remaining)
                        }
                    }
                    continue;
                }
            }
            if let Some(body) = fallback {
                self.expand(body, out, remaining)
            }
        }
    }
}
impl SourceMap<'_> {
    fn roots(&mut self, origin: Origin, views: &[View], root: i32, depth: usize) {
        let Some(node) = self.doc.nodes.get(root as usize) else {
            return;
        };
        if node.kind == NodeKind::Bind
            || views
                .iter()
                .filter(|v| !matches!(v, View::Local(..)))
                .count()
                > 1
        {
            self.group(origin, views, &node.children, depth)
        } else {
            self.group(origin, views, &[root], depth)
        }
    }
    fn group(&mut self, origin: Origin, views: &[View], indices: &[i32], depth: usize) {
        if depth > 192 || self.remaining == 0 {
            return;
        }
        self.remaining -= 1;
        let mut flattened = Vec::new();
        let mut pending = indices.iter().rev().copied().collect::<Vec<_>>();
        while let Some(i) = pending.pop() {
            let Some(node) = self.doc.nodes.get(i as usize) else {
                return;
            };
            if node.kind == NodeKind::Bind {
                pending.extend(node.children.iter().rev().copied())
            } else {
                flattened.push(i)
            }
        }
        let mut expanded = Vec::new();
        origin.expand(views, &mut expanded, &mut self.remaining);
        if expanded.len() != flattened.len() {
            return;
        }
        for ((origin, view), i) in expanded.into_iter().zip(flattened) {
            let file = origin.file;
            let node = &self.doc.nodes[i as usize];
            match view {
                View::Conditional(_, yes, no) if node.kind == NodeKind::Conditional => {
                    for (branch, index) in std::iter::once(yes).chain(no.iter()).zip(&node.children)
                    {
                        if let Some(group) = self.doc.nodes.get(*index as usize) {
                            self.group(origin, branch, &group.children, depth + 1);
                        }
                    }
                }
                View::Conditional(loom_compiler::syntax::Expr::Literal(test), yes, no) => {
                    let branch = if test.is_truthy() {
                        yes.as_slice()
                    } else {
                        no.as_deref().unwrap_or_default()
                    };
                    self.roots(origin, branch, i, depth + 1)
                }
                View::ForEach { body, .. } if node.kind == NodeKind::ForEach => {
                    self.group(origin, body, &node.children, depth + 1);
                }
                View::Call {
                    name,
                    loc,
                    children,
                    ..
                } => {
                    if let Some((path, component)) = self.components.get(name).cloned() {
                        let nested = Origin {
                            file: &path,
                            caller: children.as_deref().map(|body| (&origin, body)),
                        };
                        self.roots(nested, &component.body, i, depth + 1);
                        continue;
                    }
                    if NodeKind::named(name) != Some(node.kind) {
                        continue;
                    }
                    self.sites[i as usize] = Some(Site {
                        file: if self.full_paths {
                            file.to_string_lossy().into_owned()
                        } else {
                            file.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        },
                        line: loc.line,
                        column: loc.column,
                    });
                    if let Some(children) = children {
                        self.group(origin, children, &node.children, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conditional_loop_and_imported_component_recover_their_definition_sites() {
        let source = r#"import "./row.loom"
state open = true
state items = [1,2]
VStack {
    if open {
        let title = count(items)
        Text(title)
        for item in items key item {
            Badge(value: item)
        }
    } else {
        Text("Empty")
    }
}"#;
        let module = "component Badge(value) {\n    Text(value)\n}";
        let resolve = |_: &str, _: Option<&str>| {
            Ok(loom_compiler::ModuleSource {
                id: "row.loom".into(),
                text: module.into(),
            })
        };
        let libraries = loom_compiler::libraries::Libraries::standard();
        let options = loom_compiler::Options {
            libraries: &libraries,
            trust: loom_compiler::Trust::App,
            prelude: None,
            resolver: Some(&resolve),
            source_id: Some("root.loom"),
            lints: true,
            pixels: false,
        };
        let doc = loom_compiler::compile(source, &options).unwrap().document;
        let sites = collect(Path::new("root.loom"), source, &doc, &resolve);
        let mut text = doc
            .nodes
            .iter()
            .zip(sites)
            .filter_map(|(node, site)| {
                let site = site?;
                (node.kind == NodeKind::Text).then_some((site.file, site.line, site.column))
            })
            .collect::<Vec<_>>();
        text.sort();
        assert_eq!(
            text,
            [
                ("root.loom".into(), 7, 9),
                ("root.loom".into(), 12, 9),
                ("row.loom".into(), 2, 5)
            ]
        );
    }
    use crate::check::Environment;
    #[test]
    fn tracks_text_passed_through_a_component() {
        let source = "component Card() { if true { content } }\nCard { Text(\"hello\") }";
        let env = Environment::default();
        let file = Path::new("page.loom");
        let resolve = |name: &str, from: Option<&str>| env.resolve(Path::new("."), name, from);
        let options = loom_compiler::Options {
            libraries: &env.libraries,
            trust: env.trust,
            prelude: None,
            resolver: Some(&resolve),
            source_id: file.to_str(),
            lints: false,
            pixels: false,
        };
        let doc = loom_compiler::compile(source, &options).unwrap().document;
        let result = collect(file, source, &doc, &resolve);
        let i = doc
            .nodes
            .iter()
            .position(|n| n.kind == NodeKind::Text)
            .unwrap();
        assert_eq!(
            result[i],
            Some(Site {
                file: "page.loom".into(),
                line: 2,
                column: 8
            })
        );
    }
}
