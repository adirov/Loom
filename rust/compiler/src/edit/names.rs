use super::{Expr, Kind, Lexer, Node, Result, Token, Tree, View};
use crate::lexer::{CLOSE, OPEN};
use crate::parser::IdentifierUse;
use std::collections::BTreeSet;

pub(super) fn identifier(text: &str) -> Result<()> {
    if matches!(Lexer::new(text, 0, 1).tokens().as_deref(), Ok([Token { kind: Kind::Ident(name), .. }, _]) if name == text) {
        Ok(())
    } else {
        Err("1:1: Expected an identifier".into())
    }
}

fn ident(token: &Token) -> Option<&str> {
    match &token.kind {
        Kind::Ident(name) => Some(name),
        _ => None,
    }
}

fn reference(tokens: &[Token], i: usize) -> Option<&str> {
    let name = ident(&tokens[i])?;
    let next = &tokens.get(i + 1)?.kind;
    if matches!(next, Kind::Symbol("(")) {
        return None;
    }
    if i > 0 {
        let previous = &tokens[i - 1];
        if matches!(previous.kind, Kind::Symbol("." | "?.")) || ident(previous) == Some("func") {
            return None;
        }
        if matches!(next, Kind::Symbol(":")) && matches!(previous.kind, Kind::Symbol("(" | "," | "[" | "{")) {
            return None;
        }
    }
    Some(name)
}

fn interpolations(tokens: &[Token], mut visit: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let mut stack = Vec::new();
    let mut scan = |tokens: &[Token], inner: bool, stack: &mut Vec<Vec<Token>>| -> Result<()> {
        for (i, token) in tokens.iter().enumerate() {
            if inner && let Some(name) = reference(tokens, i) {
                visit(name)?;
            }
            if let Kind::String(value) = &token.kind
                && !token.interpolations.is_empty()
            {
                for part in value.split(OPEN).skip(1) {
                    let code = part.split(CLOSE).next().unwrap_or_default();
                    stack.push(Lexer::new(code, 0, 1).tokens().map_err(|e| e.to_string())?);
                }
            }
        }
        Ok(())
    };
    scan(tokens, false, &mut stack)?;
    while let Some(tokens) = stack.pop() {
        scan(&tokens, true, &mut stack)?;
    }
    Ok(())
}

impl Tree<'_> {
    fn event_bindings(&self, brace: usize, name: &str) -> bool {
        let mut head = brace.saturating_sub(1);
        let mut depth = 0usize;
        while head > 0 {
            match self.tokens[head].kind {
                Kind::Symbol(")") => depth += 1,
                Kind::Symbol("(") => depth = depth.saturating_sub(1),
                _ if depth == 0 => break,
                _ => {}
            }
            head -= 1;
        }
        if head == 0 || !matches!(self.tokens[head - 1].kind, Kind::Symbol(".")) {
            return false;
        }
        let Some(event) = ident(&self.tokens[head]) else {
            return false;
        };
        let of = event == "onChange" && head + 1 < brace && ident(&self.tokens[head + 2]) == Some("of");
        crate::codegen::event_names(event, of).contains(&name)
    }

    fn library_reference(&self, i: usize, name: &str) -> bool {
        if !self.ast.imports.contains(name) {
            return false;
        }
        if ident(&self.tokens[i - 1]) == Some("import") {
            return true;
        }
        let mut j = i;
        while matches!(self.tokens[j + 1].kind, Kind::Symbol(".")) && ident(&self.tokens[j + 2]).is_some() {
            j += 2;
        }
        j > i && matches!(self.tokens[j + 1].kind, Kind::Symbol("("))
    }

    pub(super) fn rename(&self, old: &str, new: &str) -> Result<String> {
        identifier(old)?;
        identifier(new)?;
        let file = &self.ast;
        let conflict = "1:1: Unknown state, shadowing or name conflict";
        let declaration = file.state.iter().find(|(name, _, _)| name == old).ok_or(conflict)?.2.offset;
        let mut parameters = file
            .components
            .values()
            .flat_map(|c| c.params.iter().map(|(name, _)| name))
            .chain(file.handlers.iter().flat_map(|h| &h.params))
            .chain(file.action_functions.values().flat_map(|f| &f.params));
        if file.components.contains_key(old)
            || file.function_types.values().any(|t| t.parameters.contains_key(old))
            || parameters.any(|p| p == old || p == new)
            || self.tokens.iter().any(|t| ident(t) == Some(new))
        {
            return Err(conflict.into());
        }
        interpolations(&self.tokens, |name| {
            if name == old { Err("1:1: Rename would leave an interpolation unresolved".into()) } else { Ok(()) }
        })?;
        let declared: BTreeSet<_> =
            file.handlers.iter().map(|h| h.loc.offset).chain(file.meta.iter().map(|m| m.loc.offset)).collect();
        let types: BTreeSet<_> = file.types.values().map(|t| t.loc.offset).collect();
        let mut in_type = false;
        let mut events = vec![(false, false)];
        let mut result = String::new();
        let mut start = 0;
        for (i, token) in self.tokens.iter().enumerate() {
            let (local, shadow) = events.last().copied().unwrap_or_default();
            if types.contains(&token.loc.offset) {
                in_type = true;
            }
            match token.kind {
                Kind::Symbol("{") => {
                    events.push((local || self.event_bindings(i, old), shadow || self.event_bindings(i, new)))
                }
                Kind::Symbol("}") => {
                    events.pop();
                    in_type = false;
                }
                _ => {}
            }
            if i == 0
                || self.identifiers[i] == IdentifierUse::Other
                || declared.contains(&token.loc.offset)
                || reference(&self.tokens, i) != Some(old)
            {
                continue;
            }
            let previous = &self.tokens[i - 1];
            if (in_type && matches!(previous.kind, Kind::Symbol("{" | ",")))
                || (matches!(ident(previous), Some("slot" | "shader"))
                    && self.identifiers[i - 1] == IdentifierUse::Other)
                || self.library_reference(i, old)
            {
                continue;
            }
            let value = self.identifiers[i] == IdentifierUse::Value;
            if local && value {
                continue;
            }
            let next = &self.tokens[i + 1].kind;
            let read = value || matches!(next, Kind::Symbol("+=" | "-=" | "*=" | "["));
            if matches!(next, Kind::Symbol("=>"))
                || (ident(previous) == Some("let") && token.loc.offset != declaration)
                || (read && (local || shadow))
            {
                return Err("1:1: Shadowed binding".into());
            }
            result.push_str(&self.src[start..self.at(i)]);
            result.push_str(new);
            if result.len() > 2 << 20 {
                return Err("1:1: Result too large".into());
            }
            start = self.end(i);
        }
        result.push_str(&self.src[start..]);
        Ok(result)
    }

    fn surroundings<'a>(&'a self, target: &Node<'_>, component: &str) -> Result<Vec<&'a str>> {
        let mut found = Vec::new();
        let mut work = vec![(self.ast.roots.as_slice(), Vec::new())];
        work.extend(
            self.ast
                .components
                .values()
                .map(|c| (c.body.as_slice(), c.params.iter().map(|(n, _)| n.as_str()).collect())),
        );
        while let Some((views, mut names)) = work.pop() {
            for view in views {
                match view {
                    View::Call { name, loc, children, modifiers, .. } => {
                        if name == component {
                            return Err(format!("1:1: The document already uses a view named {component}"));
                        }
                        if self.byte(loc.offset) == target.range.start {
                            found = names.clone();
                        }
                        if let Some(body) = children {
                            work.push((body, names.clone()));
                        }
                        for views in modifiers.iter().filter_map(|m| m.views.as_deref()) {
                            work.push((views, names.clone()));
                        }
                    }
                    View::Conditional(_, yes, no) => {
                        work.push((yes, names.clone()));
                        if let Some(no) = no {
                            work.push((no, names.clone()));
                        }
                    }
                    View::ForEach { item, index, body, .. } => {
                        let mut inner = names.clone();
                        inner.push(item);
                        inner.extend(index.as_deref());
                        work.push((body, inner));
                    }
                    View::Slot(_, args, Some(body), _) => {
                        let mut inner = names.clone();
                        inner.extend(args.iter().filter_map(|arg| match arg {
                            Expr::Ident(name, _) => Some(name.as_str()),
                            _ => None,
                        }));
                        work.push((body, inner));
                    }
                    View::Local(name, ..) => names.push(name),
                    _ => {}
                }
            }
        }
        Ok(found)
    }

    pub(super) fn extract(&self, target: &Node<'_>, name: &str, nl: &str) -> Result<String> {
        identifier(name)?;
        if self.ast.components.contains_key(name) {
            return Err("1:1: Duplicate component".into());
        }
        let range = target.range.clone();
        let root = self
            .ast
            .roots
            .iter()
            .find_map(|view| match view {
                View::Call { loc, .. } => Some(self.byte(loc.offset)),
                _ => None,
            })
            .filter(|start| *start <= range.start)
            .ok_or("1:1: Extract from a root call or its children")?;
        let mut names = self.surroundings(target, name)?;
        let mut reads = BTreeSet::new();
        let mut content = false;
        let first = self.tokens.partition_point(|t| self.byte(t.loc.offset) < range.start);
        let end = self.tokens.partition_point(|t| self.byte(t.loc.offset) < range.end);
        for i in first..end {
            if self.identifiers[i] == IdentifierUse::Other {
                content |= ident(&self.tokens[i]) == Some("content");
            } else if let Some(name) = reference(&self.tokens, i) {
                reads.insert(name.to_owned());
            }
        }
        interpolations(&self.tokens[first..end], |name| {
            reads.insert(name.to_owned());
            Ok(())
        })?;
        names.retain(|name| reads.remove(*name));
        let params = names.join(", ");
        let args = names.iter().map(|s| format!("{s}: {s}")).collect::<Vec<_>>().join(", ");
        let body = self.reindent(range.clone(), self.indent(range.start), "    ");
        let component = format!("component {name}({params}) {{{nl}    {body}{nl}}}{nl}{nl}");
        let tail = if content { " { content }" } else { "" };
        let mut result = self.replace(range, &format!("{name}({args}){tail}"));
        result.insert_str(root, &component);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::Tree;

    #[test]
    fn event_values_and_members_keep_their_names() {
        let src = "state hovering = false\nText(item?.hovering).onHover { hovering = hovering }";
        assert_eq!(
            Tree::parse(src).unwrap().rename("hovering", "over").unwrap(),
            "state over = false\nText(item?.hovering).onHover { over = hovering }"
        );
        let src = "state x = 0\nText(\"a\").onDrag { x += dx }";
        assert!(Tree::parse(src).unwrap().rename("x", "last").is_err());
    }

    #[test]
    fn a_retried_parse_keeps_keywords_and_marks_catch_names() {
        let src = "state animate = 0\nfunc bump() { let n = 2 animate { animate += n } }";
        let text = Tree::parse(src).unwrap().rename("animate", "count").unwrap();
        assert!(text.contains("animate { count += n }"));
        let src = "state error = 0\non load() { try { await fetch() } catch error { emit(\"fail\",error) } }";
        let text = Tree::parse(src).unwrap().rename("error", "failure").unwrap();
        assert!(text.contains("catch failure"));
    }

    #[test]
    fn extracted_views_capture_only_the_referenced_names() {
        let src = r#"VStack { for item, i in ["💬"] key item { let gap = 2 Text("\(item)").padding(gap).id("t") } }"#;
        let tree = Tree::parse(src).unwrap();
        let target = tree.node("t").unwrap();
        let result = tree.extract(&target, "Part", "\n").unwrap();
        assert!(result.contains("Part(item: item, gap: gap)"));
        assert!(Tree::parse(&result).is_ok());
        assert!(tree.extract(&target, "Text", "\n").is_err());
    }
}
