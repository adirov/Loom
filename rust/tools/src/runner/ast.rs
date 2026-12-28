use crate::{
    Value,
    arguments::{Arguments, OPTIONS},
    docs::quote,
    files, json,
    protocol::Fields,
    repair::Change,
};
use loom_compiler::{
    Lexer, Options, Parser, Token, TokenKind as Kind,
    syntax::{ArgValue, Expr, FileAst, Modifier, View},
};
use std::{fs, io::Write, ops::Range, path::Path};

mod restore;
pub use restore::restore;

type Result<T> = std::result::Result<T, String>;

pub fn command(args: &[String]) -> Result<String> {
    let mut allowed = OPTIONS.to_vec();
    allowed.push("--output");
    let args = Arguments::parse("ast", args, &allowed, &[])?;
    args.require("ast", 2..=2)?;
    let config = args.environment()?;
    let file = files::screen(config.root.as_deref(), args.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", args.words[0]))?;
    let base = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let input = json::parse(args.words[1]).ok_or("Invalid JSON")?;
    let edits = input.as_list().ok_or("Expected structural operations")?;
    if edits.is_empty() || edits.iter().any(|op| op.string("op").is_none()) {
        return Err("Expected structural operations".into());
    }
    let source = apply(&base, edits)?;
    let env = &config.env;
    let libraries = super::registry(&file, env)?;
    let root = files::module_root(&file);
    let resolve = |name: &str, from: Option<&str>| env.resolve(root, name, from);
    let options = Options {
        libraries: &libraries,
        trust: env.trust,
        prelude: env.prelude.as_ref(),
        resolver: Some(&resolve),
        source_id: file.to_str(),
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(&source, &options).map_err(|e| e.to_string())?;
    let change = Change::new(&file, base, source);
    if let Some(output) = args.values.get("--output") {
        let target = Path::new(output);
        let in_place = target.canonicalize().is_ok_and(|p| p == file) && !target.is_symlink();
        if target.extension().is_none_or(|s| s != "loom")
            || (!in_place && target.symlink_metadata().is_ok())
        {
            return Err("Choose a new .loom file or the original screen".into());
        }
        if !fs::read(&file).is_ok_and(|v| v == change.before.as_bytes()) {
            return Err("The screen changed".into());
        }
        if in_place {
            change.write(file.parent().unwrap())?;
        } else {
            let mut f = fs::File::create_new(target).map_err(|e| e.to_string())?;
            if let Err(error) = f.write_all(change.after.as_bytes()) {
                drop(f);
                let _ = fs::remove_file(target);
                return Err(error.to_string());
            }
        }
    }
    Ok(if args.json {
        format!(
            r#"{{"diff":{},"ok":true,"source":{}}}"#,
            quote(&change.diff),
            quote(&change.after)
        )
    } else {
        let mut text = change.diff;
        if text.ends_with('\n') {
            text.pop();
        }
        text
    })
}

fn required<'a>(op: &'a Value, key: &str) -> Result<&'a str> {
    op.string(key)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("1:1: Missing {key}"))
}

pub fn apply(base: &str, edits: &[Value]) -> Result<String> {
    if edits.len() > 64 {
        return Err(
            "at most 64 edits at a time; send the whole source with loom_write_screen instead"
                .into(),
        );
    }
    let mut source = base.to_owned();
    for (i, op) in edits.iter().enumerate() {
        if let Some(action) = op.string("op") {
            if action == "restore"
                || op
                    .as_record()
                    .unwrap()
                    .values()
                    .iter()
                    .any(|v| v.as_str().is_none())
            {
                return Err("Invalid structural edit".into());
            }
            let result = Tree::parse(&source)?.edit(op, action)?;
            if result == source || result.len() > 2 << 20 {
                return Err("1:1: No change or result too large".into());
            }
            source = result;
        } else {
            let n = i + 1;
            let old = op
                .string("old")
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("edit {n} has no old text"))?;
            let pos=source.find(old).ok_or_else(||format!("edit {n}: old text is not in the screen; copy it exactly from loom_read_screen, including spaces"))?;
            if source[pos + old.chars().next().unwrap().len_utf8()..].contains(old) {
                return Err(format!(
                    "edit {n}: old text occurs more than once; include more of the surrounding lines"
                ));
            }
            source.replace_range(pos..pos + old.len(), op.string("new").unwrap_or(""));
        }
    }
    if base == source {
        return Err("the edits change nothing".into());
    }
    if edits.last().is_some_and(|op| op.contains("op")) {
        Tree::parse(&source)?;
    }
    Ok(source)
}

struct Tree<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    ast: FileAst,
    bytes: Vec<usize>,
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
        let ast = Parser::new(tokens.clone(), true)
            .file(false)
            .map_err(|e| e.to_string())?;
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
        let dynamic;
        let id = if action == "replace"
            && let Some(offset) = op.string("offset").and_then(|n| n.parse::<u64>().ok())
        {
            let error = "1:1: Expected one complete view at this position";
            let &end = self.ast.spans.get(&offset).ok_or(error)?;
            if Some(&self.src[self.byte(offset)..self.byte(end)]) != op.string("old") {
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
        let nl = if self
            .src
            .split_once('\n')
            .is_some_and(|(l, _)| l.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        match action {
            "set" | "remove" => self.parameter(
                &target,
                field("parameter")?,
                if action == "set" {
                    Some(field("value")?)
                } else {
                    None
                },
                op.string("modifier"),
            ),
            "addModifier" | "removeModifier" | "reorderModifier" => {
                let mut bounds = Vec::new();
                for m in target.modifiers {
                    let i = self.find(m.loc.offset)?;
                    if i < 2 || self.tokens[i - 1].kind != Kind::Symbol(".") {
                        return Err("1:1: Unknown modifier position".into());
                    }
                    bounds.push(if action == "addModifier" {
                        self.at(i - 1)
                    } else {
                        self.end(i - 2)
                    });
                }
                bounds.push(range.end);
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
                    let index = match op.string("index") {
                        None => items.len(),
                        Some(s) => s
                            .parse::<usize>()
                            .ok()
                            .filter(|&i| i <= items.len())
                            .ok_or("1:1: Invalid modifier index")?,
                    };
                    items.insert(index, item);
                }
                let result = self.replace(bounds[0]..range.end, &items.concat());
                let after = Tree::parse(&result)?;
                let start = self.src[..range.start].encode_utf16().count() as u64;
                let expected = range.end + result.len() - self.src.len();
                if after
                    .ast
                    .spans
                    .get(&start)
                    .is_none_or(|&end| after.byte(end) != expected)
                {
                    return Err("1:1: Expected a modifier".into());
                }
                Ok(result)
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
                Ok(self.replace(range, content.trim()))
            }
            "move" => {
                let (pos, text) = if let Some(before) = op.string("before") {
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
            if !matches!(Lexer::new(label,0,1).tokens().as_deref(),Ok([Token{kind:Kind::Ident(name),..},_]) if name==label)
            {
                return Err("1:1: Expected an identifier".into());
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_compiles_before_writing_and_protects_other_files() {
        let root = std::env::temp_dir().join(format!("loom-ast-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("card.loom");
        let base = "VStack {\n    Text(\"Hello\").id(\"title\")\n}\n";
        fs::write(&path, base).unwrap();
        fs::write(root.join("other.loom"), "Text(\"Other\")\n").unwrap();
        let run = |edits: &str, out: &str| {
            let mut args = vec![path.display().to_string(), edits.to_owned()];
            if out.is_empty() {
                args.push("--json".into())
            } else {
                args.extend(["--output".into(), root.join(out).display().to_string()])
            }
            command(&args)
        };
        let add = r#"[{"op":"addModifier","element":"title","value":"padding(8)"}]"#;
        let dry = json::parse(&run(add, "").unwrap()).unwrap();
        assert_eq!(dry.field("ok"), &Value::Bool(true));
        assert!(dry.string("source").unwrap().contains(".padding(8)"));
        assert!(dry.string("diff").unwrap().contains("padding(8)"));
        assert_eq!(fs::read_to_string(&path).unwrap(), base);
        let diff = run(&add.replace('8', "12"), "edited.loom").unwrap();
        assert!(diff.contains("padding(12)"));
        assert!(
            fs::read_to_string(root.join("edited.loom"))
                .unwrap()
                .contains(".padding(12)")
        );
        for out in ["other.loom", "out.txt"] {
            assert_eq!(
                run(add, out).unwrap_err(),
                "Choose a new .loom file or the original screen"
            )
        }
        assert!(
            run(
                r#"[{"op":"replace","element":"title","value":"MissingView()"}]"#,
                "never.loom"
            )
            .is_err()
        );
        assert!(!root.join("never.loom").exists());
        assert_eq!(
            run(
                r#"[{"op":"restore","element":"title","prior":"Text(\"Hi\")"}]"#,
                ""
            )
            .unwrap_err(),
            "Invalid structural edit"
        );
        assert_eq!(run("[]", "").unwrap_err(), "Expected structural operations");
        run(&add.replace('8', "6"), "card.loom").unwrap();
        assert!(fs::read_to_string(path).unwrap().contains(".padding(6)"));
        fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn long_windows_diff_stops_at_line_limit() {
        let old: String = (1..=200).map(|n| format!("Text(\"{n}\")\r\n")).collect();
        let new = old.replace("Text", "Label");
        let diff = crate::diff::short(&old, &new, "screen.loom");
        assert!(diff.ends_with("more diff lines"));
        assert_eq!(diff.split('\n').count(), 81)
    }

    #[test]
    fn unicode_and_sequential_edits_recompute_spans() {
        let source = "VStack {\n    Text(\"🐝\")\n    Text(\"Hi\").id(\"title\")\n}\n";
        let edits=json::parse(r#"[{"op":"set","element":"title","parameter":"0","value":"\"Changed\""},{"op":"wrap","element":"title","container":"HStack"},{"op":"addModifier","element":"title","value":"padding(3)"}]"#).unwrap();
        let after = apply(source, edits.as_list().unwrap()).unwrap();
        assert_eq!(
            after,
            "VStack {\n    Text(\"🐝\")\n    HStack {\n        Text(\"Changed\").id(\"title\").padding(3)\n    }\n}\n"
        )
    }
}
