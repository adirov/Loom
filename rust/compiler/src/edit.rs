use crate::{
    Lexer, Parser, Token, TokenKind as Kind, Value,
    syntax::{ArgValue, Expr, FileAst, Modifier, View},
};
use std::ops::Range;

mod names;
mod restore;
pub use restore::restore;

type Result<T> = std::result::Result<T, String>;

fn string_field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.as_record()?.get(name)?.as_str()
}

fn required<'a>(op: &'a Value, key: &str) -> Result<&'a str> {
    string_field(op, key)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("1:1: Missing {key}"))
}

fn text_range(source: &str, old: &str, n: usize) -> Result<Range<usize>> {
    let absent =
        || format!("edit {n}: old text is not in the screen; copy it exactly from loom_read_screen, including spaces");
    let ambiguous = || format!("edit {n}: old text occurs more than once; include more of the surrounding lines");
    if source.is_ascii() && old.is_ascii() && !source.contains('\r') {
        let start = source.find(old).ok_or_else(absent)?;
        if source[start + 1..].contains(old) {
            return Err(ambiguous());
        }
        return Ok(start..start + old.len());
    }

    let pattern = loom_strings::characters(old).collect::<Vec<_>>();
    let advance = |mut matched: usize, next: &str, prefix: &[usize]| {
        loop {
            if loom_strings::equal(pattern[matched], next) {
                return matched + 1;
            }
            if matched == 0 {
                return 0;
            }
            matched = prefix[matched - 1];
        }
    };
    let mut prefix = vec![0; pattern.len()];
    for i in 1..pattern.len() {
        prefix[i] = advance(prefix[i - 1], pattern[i], &prefix);
    }

    let mut found = None;
    let mut matched = 0;
    let mut start = 0;
    let mut end = 0;
    let mut left = loom_strings::characters(source);
    for (i, next) in loom_strings::characters(source).enumerate() {
        if i >= pattern.len() {
            start += left.next().unwrap().len();
        }
        end += next.len();
        matched = advance(matched, next, &prefix);
        if matched == pattern.len() {
            if found.is_some() {
                return Err(ambiguous());
            }
            found = Some(start..end);
            matched = prefix[matched - 1];
        }
    }
    found.ok_or_else(absent)
}

pub enum Change<'a> {
    Structural(&'a str),
    Text(Range<usize>, &'a str),
}

pub fn plan<'a>(source: &str, op: &'a Value, number: usize) -> Result<Change<'a>> {
    if let Some(action) = string_field(op, "op") {
        if action == "restore"
            || op.as_record().unwrap().values().iter().any(|v| v.as_str().is_none())
        {
            return Err("Invalid structural edit".into());
        }
        return Ok(Change::Structural(action));
    }
    let old = string_field(op, "old")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("edit {number} has no old text"))?;
    let range = text_range(source, old, number)?;
    Ok(Change::Text(range, string_field(op, "new").unwrap_or("")))
}

pub fn validate_count(count: usize) -> Result<()> {
    if count > 64 {
        return Err(
            "at most 64 edits at a time; send the whole source with loom_write_screen instead"
                .into(),
        );
    }
    Ok(())
}

pub fn apply(base: &str, edits: &[Value]) -> Result<String> {
    validate_count(edits.len())?;
    let mut source = base.to_owned();
    for (i, op) in edits.iter().enumerate() {
        match plan(&source, op, i + 1)? {
            Change::Structural(action) => {
                let result = Tree::parse(&source)?.edit(op, action)?;
                if result == source || result.len() > 2 << 20 {
                    return Err("1:1: No change or result too large".into());
                }
                source = result;
            }
            Change::Text(range, new) => source.replace_range(range, new),
        }
    }
    if loom_strings::equal(base, &source) {
        return Err("the edits change nothing".into());
    }
    if edits.last().is_some_and(|op| op.as_record().is_some_and(|r| r.get("op").is_some())) {
        Tree::parse(&source)?;
    }
    Ok(source)
}

struct Tree<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    ast: FileAst,
    bytes: Vec<usize>,
    identifiers: Vec<crate::parser::IdentifierUse>,
}

struct Node<'a> {
    name: &'a str,
    range: Range<usize>,
    modifiers: &'a [Modifier],
    children: &'a [View],
}

impl<'a> Tree<'a> {
    fn parse(src: &'a str) -> Result<Self> {
        let tokens = Lexer::new(src, 0, 1).tokens().map_err(|e| e.to_string())?;
        let mut parser = Parser::new(tokens.clone(), true);
        parser.identifiers = Some(vec![crate::parser::IdentifierUse::Other; tokens.len()]);
        let ast = parser.file(false).map_err(|e| e.to_string())?;
        let identifiers = parser.identifiers.take().unwrap_or_default();
        let mut bytes = Vec::new();
        if !src.is_ascii() {
            bytes.reserve(src.len() + 1);
            for (i, c) in src.char_indices() {
                bytes.extend(std::iter::repeat_n(i, c.len_utf16()))
            }
            bytes.push(src.len());
        }
        Ok(Self {
            src,
            tokens,
            ast,
            bytes,
            identifiers,
        })
    }
    fn byte(&self, offset: u64) -> usize {
        if self.bytes.is_empty() {
            offset as usize
        } else {
            self.bytes[offset as usize]
        }
    }
    fn at(&self, i: usize) -> usize {
        self.byte(self.tokens[i].loc.offset)
    }
    fn end(&self, i: usize) -> usize {
        self.byte(self.tokens[i].end)
    }
    fn find(&self, offset: u64) -> Result<usize> {
        self.tokens
            .binary_search_by_key(&offset, |t| t.loc.offset)
            .map_err(|_| "1:1: No call".into())
    }
    fn node(&self, id: &str) -> Result<Node<'_>> {
        let mut work = vec![self.ast.roots.as_slice()];
        work.extend(self.ast.components.values().map(|c| c.body.as_slice()));
        let mut count = 0;
        let mut result = None;
        while let Some(views) = work.pop() {
            for view in views {
                match view {
                    View::Call {
                        name,
                        args,
                        children,
                        modifiers,
                        loc,
                        ..
                    } => {
                        let children = children.as_deref().unwrap_or_default();
                        work.push(children);
                        work.extend(modifiers.iter().filter_map(|m| m.views.as_deref()));
                        let ids = args
                            .iter()
                            .filter(|a| a.label.as_deref() == Some("id"))
                            .chain(
                                modifiers
                                    .iter()
                                    .filter(|m| m.name == "id")
                                    .flat_map(|m| &m.args),
                            );
                        if (id.strip_prefix('@').is_some_and(|s|s==name||s==format!("{}:{}",loc.line,loc.column)) ||
                            ids.into_iter().any(|a|matches!(&a.value,ArgValue::Expr(Expr::Literal(v)) if v.as_str()==Some(id))))
                            && let Some(&end)=self.ast.spans.get(&loc.offset){
                            result=Some(Node{name,range:self.byte(loc.offset)..self.byte(end),modifiers,children});
                            count+=1;
                        }
                    }
                    View::Conditional(_, yes, no) => {
                        work.push(yes);
                        if let Some(no) = no {
                            work.push(no)
                        }
                    }
                    View::ForEach { body, .. } | View::Slot(_, _, Some(body), _) => work.push(body),
                    _ => {}
                }
            }
        }
        result
            .filter(|_| count == 1)
            .ok_or_else(|| format!("1:1: Expected one literal id {id}, found {count}"))
    }
    fn replace(&self, range: Range<usize>, text: &str) -> String {
        let mut result = self.src.to_owned();
        result.replace_range(range, text);
        result
    }
    fn indent(&self, pos: usize) -> &str {
        let prefix = self.src[..pos].rsplit('\n').next().unwrap();
        &prefix[..prefix.len() - prefix.trim_start_matches([' ', '\t']).len()]
    }
    fn reindent(&self, range: Range<usize>, old: &str, new: &str) -> String {
        let mut cursor = range.start;
        let mut result = String::new();
        for s in self.src[range.clone()].split_inclusive('\n') {
            let i = self.tokens.partition_point(|t| self.byte(t.end) <= cursor);
            let literal = self
                .tokens
                .get(i)
                .is_some_and(|t| matches!(t.kind, Kind::String(_)) && self.at(i) < cursor);
            if cursor == range.start || literal || matches!(s, "\n" | "\r\n") {
                result.push_str(s)
            } else {
                result.push_str(new);
                result.push_str(s.strip_prefix(old).unwrap_or(s))
            }
            cursor += s.len();
        }
        result
    }
    fn edit(&self, op: &Value, action: &str) -> Result<String> {
        let field = |name| required(op, name);
        if action == "rename" {
            return self.rename(field("from")?, field("toName")?);
        }
        let dynamic;
        let id = if action == "replace"
            && let Some(offset) = string_field(op, "offset").and_then(|n| n.parse::<u64>().ok())
        {
            let error = "1:1: Expected one complete view at this position";
            let &end = self.ast.spans.get(&offset).ok_or(error)?;
            if Some(&self.src[self.byte(offset)..self.byte(end)]) != string_field(op, "old") {
                return Err(error.into());
            }
            let loc = &self.tokens[self.find(offset)?].loc;
            dynamic = format!("@{}:{}", loc.line, loc.column);
            dynamic.as_str()
        } else {
            field("element")?
        };
        let target = self.node(id)?;
        let range = target.range.clone();
        let indent = self.indent(range.start);
        let nl = self.line_ending();
        match action {
            "extract" => self.extract(&target, field("component")?, nl),
            "set" | "remove" => self.parameter(
                &target,
                field("parameter")?,
                if action == "set" {
                    Some(field("value")?)
                } else {
                    None
                },
                string_field(op, "modifier"),
            ),
            "addModifier" | "removeModifier" | "reorderModifier" => {
                let bounds = if action == "addModifier" {
                    self.modifier_ranges(&target)?.iter().map(|r| r.start)
                        .chain(std::iter::once(range.end)).collect()
                } else {
                    self.modifier_bounds(&target)?
                };
                let mut items: Vec<String> = bounds
                    .windows(2)
                    .map(|pair| self.src[pair[0]..pair[1]].to_owned())
                    .collect();
                let item = if action == "addModifier" {
                    let value = field("value")?;
                    if value.starts_with('.') {
                        value.to_owned()
                    } else {
                        format!(".{value}")
                    }
                } else {
                    items.remove(unique(&target, field("modifier")?)?)
                };
                if action != "removeModifier" {
                    let index = match string_field(op, "index") {
                        None => items.len(),
                        Some(s) => s
                            .parse::<usize>()
                            .ok()
                            .filter(|&i| i <= items.len())
                            .ok_or("1:1: Invalid modifier index")?,
                    };
                    items.insert(index, item);
                }
                self.joining(&items, &target, &bounds)
            }
            "replace" => {
                let value = field("value")?;
                let fragment = Tree::parse(value)?;
                if fragment.ast.roots.len() != 1
                    || fragment.ast.spans.get(&0).copied()
                        != Some(value.encode_utf16().count() as u64)
                {
                    return Err("1:1: Expected a single view call".into());
                }
                Ok(self.replace(range, value))
            }
            "wrap" => {
                let prefix = format!("{indent}    ");
                let view = self.reindent(range.clone(), indent, &prefix);
                Ok(self.replace(
                    range,
                    &format!("{} {{{nl}{prefix}{view}{nl}{indent}}}", field("container")?),
                ))
            }
            "unwrap" => {
                let error = "1:1: Unwrap needs exactly one child call";
                let [View::Call { loc, .. }] = target.children else {
                    return Err(error.into());
                };
                let end = self.ast.spans.get(&loc.offset).ok_or(error)?;
                let start = self.find(loc.offset)?;
                let close = self.tokens.partition_point(|t| t.loc.offset < *end);
                let content = self.reindent(
                    self.end(start - 1)..self.at(close),
                    self.indent(self.at(start)),
                    indent,
                );
                let next = &self.src[range.end..self.line_range(range.end).end];
                let inner = restore::separating(content.trim(), next, indent, nl);
                Ok(self.replace(range, &inner))
            }
            "move" => {
                let (pos, text) = if let Some(before) = string_field(op, "before") {
                    let pos = self.node(before)?.range.start;
                    let to = self.indent(pos);
                    (
                        pos,
                        format!("{}{nl}{to}", self.reindent(range.clone(), indent, to)),
                    )
                } else {
                    let parent = self.node(field("destination")?)?;
                    let end = if let Some(m) = parent.modifiers.first() {
                        self.find(m.loc.offset)? - 1
                    } else {
                        self.tokens
                            .partition_point(|t| self.byte(t.loc.offset) < parent.range.end)
                    };
                    if end == 0 || self.tokens[end - 1].kind != Kind::Symbol("}") {
                        return Err("1:1: Destination needs a child block".into());
                    }
                    let to = self.indent(parent.range.start);
                    (
                        self.at(end - 1),
                        format!(
                            "    {}{nl}{to}",
                            self.reindent(range.clone(), indent, &format!("{to}    "))
                        ),
                    )
                };
                if range.contains(&pos) {
                    return Err("1:1: Cannot move a node into itself".into());
                }
                let start = self.src[..range.start].rfind('\n').map_or(0, |i| i + 1);
                let end = self.src[range.end..]
                    .find('\n')
                    .map_or(self.src.len(), |i| range.end + i + 1);
                let remove = if self.src[start..end].trim() == &self.src[range.clone()] {
                    start..end
                } else {
                    range
                };
                let mut result = self.replace(remove.clone(), "");
                let pos = if pos >= remove.end {
                    pos - remove.len()
                } else {
                    pos.min(remove.start)
                };
                result.insert_str(pos, &text);
                Ok(result)
            }
            _ => Err(format!("1:1: Unknown edit operation {action}")),
        }
    }

    fn parameter(
        &self,
        target: &Node,
        label: &str,
        value: Option<&str>,
        modifier: Option<&str>,
    ) -> Result<String> {
        let index = if let Some(name) = modifier {
            self.find(target.modifiers[unique(target, name)?].loc.offset)?
        } else {
            self.tokens
                .partition_point(|t| self.byte(t.loc.offset) < target.range.start)
                + if target.name.contains('.') { 2 } else { 0 }
        };
        let open = index + 1;
        let positional = label.parse::<i64>().ok();
        let addition = if positional.is_none() {
            names::identifier(label)?;
            format!("{label}: {}", value.unwrap_or_default())
        } else {
            value.unwrap_or_default().to_string()
        };
        let action = value.is_some_and(|s| s.trim_start().starts_with('{'));
        let block = |start: usize| -> Option<String> {
            if !action || self.tokens.get(start)?.kind != Kind::Symbol("{") {
                return None;
            }
            let mut depth = 0;
            for i in start..self.tokens.len() {
                match self.tokens[i].kind {
                    Kind::Symbol("{") => depth += 1,
                    Kind::Symbol("}") => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    return Some(self.replace(self.at(start)..self.end(i), &addition));
                }
            }
            None
        };
        if self.tokens.get(open).ok_or("1:1: No call")?.kind != Kind::Symbol("(") {
            if value.is_none() || positional.is_some_and(|n| n != 0) {
                return Err("1:1: No arguments".into());
            }
            if positional == Some(0)
                && modifier.is_some()
                && let Some(s) = block(open)
            {
                return Ok(s);
            }
            let pos = self.end(index);
            return Ok(self.replace(pos..pos, &format!("({addition})")));
        }
        let mut args = Vec::new();
        let mut first = open + 1;
        let mut depth = 0;
        for i in first..self.tokens.len() {
            match self.tokens[i].kind {
                Kind::Symbol("," | ")") if depth == 0 => {
                    if first < i {
                        args.push(first..i)
                    }
                    first = i + 1;
                    if self.tokens[i].kind == Kind::Symbol(",") {
                        continue;
                    }
                    let mut has_title = false;
                    for (position, span) in args.iter().enumerate() {
                        let key = span.start;
                        let named =
                            span.len() > 1 && self.tokens[key + 1].kind == Kind::Symbol(":");
                        has_title |= !named;
                        if positional != Some(position as i64)
                            && !(named
                                && matches!(&self.tokens[key].kind,Kind::Ident(name) if name==label))
                        {
                            continue;
                        }
                        if let Some(v) = value {
                            return Ok(self.replace(
                                self.at(key + if named { 2 } else { 0 })..self.end(span.end - 1),
                                v,
                            ));
                        }
                        if let Some(next) = args.get(position + 1) {
                            return Ok(self.replace(self.at(key)..self.at(next.start), ""));
                        }
                        let start = if position == 0 {
                            self.at(key)
                        } else {
                            self.end(args[position - 1].end - 1)
                        };
                        return Ok(self.replace(start..self.at(i), ""));
                    }
                    if value.is_none() || positional.is_some_and(|n| n != args.len() as i64) {
                        return Err("1:1: Parameter is absent".into());
                    }
                    if positional.is_some()
                        && (modifier.is_some() || target.name == "Button" && has_title)
                        && let Some(s) = block(i + 1)
                    {
                        return Ok(s);
                    }
                    let pos = self.end(args.last().map_or(open, |span| span.end - 1));
                    let divider = if args.is_empty() { "" } else { ", " };
                    return Ok(self.replace(pos..pos, &format!("{divider}{addition}")));
                }
                Kind::Symbol("(" | "[" | "{") => depth += 1,
                Kind::Symbol(")" | "]" | "}") => depth -= 1,
                _ => {}
            }
        }
        Err("1:1: Unclosed argument list".into())
    }
}

fn unique(target: &Node, name: &str) -> Result<usize> {
    let mut found = target
        .modifiers
        .iter()
        .enumerate()
        .filter(|(_, m)| m.name == name);
    found
        .next()
        .map(|(i, _)| i)
        .filter(|_| found.next().is_none())
        .ok_or_else(|| format!("1:1: Expected a unique modifier {name}"))
}

