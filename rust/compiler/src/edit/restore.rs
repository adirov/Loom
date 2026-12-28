//! Port of `Sources/LoomCompiler/ElementSource.swift` (`restoring`) and of the modifier helpers of
//! `StructuralEditing.swift` that it uses: the text of an element, or of one of its modifiers, as it was in an
//! earlier version of the screen, put back into the current source.

use super::{Kind, Node, Result, Tree};
use crate::SyntaxScan;
use std::ops::Range;

fn problem(message: &str) -> String {
    format!("1:1: {message}")
}

/// The byte of `text` at a UTF-16 offset.
fn byte_at(text: &str, utf16: u64) -> usize {
    let mut seen = 0;
    for (index, c) in text.char_indices() {
        if seen >= utf16 {
            return index;
        }
        seen += c.len_utf16() as u64;
    }
    text.len()
}

fn newline(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// The code with a line comment at its end gets a line break before `next` when `next` has code on its line.
pub(super) fn separating(code: &str, next: &str, indent: &str, ending: &str) -> String {
    let scan = SyntaxScan::new(code, false);
    let Some(&(start, end)) = scan.comments.last() else {
        return code.to_owned();
    };
    let units = code.encode_utf16().count() as u64;
    let begin = byte_at(code, start);
    let line = next.split(newline).next().unwrap_or("");
    if end != units || !code[begin..].starts_with("//") || line.chars().all(char::is_whitespace) {
        return code.to_owned();
    }
    format!("{code}{ending}{indent}")
}

impl Tree<'_> {
    pub(super) fn line_range(&self, position: usize) -> Range<usize> {
        let start = self.src[..position]
            .rfind(['\n', '\r'])
            .map_or(0, |i| i + 1);
        let rest = &self.src[position..];
        let end = match rest.find(['\n', '\r']) {
            None => self.src.len(),
            Some(i) => {
                let terminator = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                position + i + terminator
            }
        };
        start..end
    }

    pub(super) fn line_ending(&self) -> &'static str {
        match self.src.find('\n') {
            Some(i) if self.src[..i].ends_with('\r') => "\r\n",
            _ => "\n",
        }
    }

    fn node_indent(&self, node: &Node) -> String {
        self.indent(node.range.start).to_owned()
    }

    fn reindented(&self, node: &Node, range: Range<usize>, prefix: &str) -> String {
        let original = self.node_indent(node);
        if prefix == original {
            return self.src[range].to_owned();
        }
        self.reindent(range, &original, prefix)
    }

    pub(super) fn modifier_ranges(&self, node: &Node) -> Result<Vec<Range<usize>>> {
        let mut starts = Vec::new();
        for modifier in node.modifiers {
            let index = self
                .tokens
                .iter()
                .position(|t| t.loc.offset == modifier.loc.offset)
                .filter(|&i| i > 0 && self.tokens[i - 1].kind == Kind::Symbol("."))
                .ok_or_else(|| problem("Unknown modifier position"))?;
            starts.push(self.at(index - 1));
        }
        let ends = starts.iter().skip(1).copied().chain([node.range.end]);
        Ok(starts
            .iter()
            .copied()
            .zip(ends)
            .map(|(a, b)| a..b)
            .collect())
    }

    /// The text of an element, of its modifier `property`, or (`content`) of what comes before its modifiers.
    fn property_range(&self, node: &Node, property: Option<&str>) -> Result<Range<usize>> {
        let Some(property) = property else {
            return Ok(node.range.clone());
        };
        let ranges = self.modifier_ranges(node)?;
        if property == "content" {
            return Ok(node.range.start..ranges.first().map_or(node.range.end, |r| r.start));
        }
        let found: Vec<usize> = (0..node.modifiers.len())
            .filter(|&i| node.modifiers[i].name == property)
            .collect();
        if found.len() >= 2 {
            return Err(problem(&format!("Ambiguous .{property}")));
        }
        Ok(found
            .first()
            .map_or(node.range.end..node.range.end, |&i| ranges[i].clone()))
    }

    pub(super) fn modifier_bounds(&self, node: &Node) -> Result<Vec<usize>> {
        let dots: Vec<usize> = self
            .modifier_ranges(node)?
            .iter()
            .map(|r| r.start)
            .collect();
        let comments: Vec<(usize, usize)> = SyntaxScan::new(self.src, false)
            .comments
            .iter()
            .map(|&(a, b)| (self.byte(a), self.byte(b)))
            .collect();
        let line_end = |start: usize| {
            let mut position = start;
            while let Some(comment) = comments.iter().find(|c| c.0 >= position) {
                if !self.src[position..comment.0]
                    .chars()
                    .all(|c| c == ' ' || c == '\t')
                {
                    break;
                }
                position = comment.1;
            }
            position
        };
        let mut bounds: Vec<usize> = dots
            .iter()
            .map(|&dot| {
                let before = self.tokens.iter().rev().find(|t| self.byte(t.end) <= dot);
                line_end(before.map_or(dot, |t| self.byte(t.end)))
            })
            .collect();
        let (Some(&last), Some(&dot)) = (bounds.last(), dots.last()) else {
            return Ok(vec![node.range.end]);
        };
        let own_line = last <= dot && self.src[last..dot].contains(newline);
        bounds.push(if own_line {
            line_end(node.range.end)
        } else {
            node.range.end
        });
        Ok(bounds)
    }

    fn modifier_texts(&self, node: &Node, prefix: &str) -> Result<Vec<String>> {
        let bounds = self.modifier_bounds(node)?;
        Ok(bounds
            .windows(2)
            .map(|pair| self.reindented(node, pair[0]..pair[1], prefix))
            .collect())
    }

    fn replacing_modifier(&self, index: usize, target: &Node, item: &str) -> Result<String> {
        let mut modifiers = self.modifier_texts(target, &self.node_indent(target))?;
        modifiers[index] = item.to_owned();
        self.joining(&modifiers, target, &self.modifier_bounds(target)?)
    }

    pub(super) fn joining(&self, modifiers: &[String], target: &Node, bounds: &[usize]) -> Result<String> {
        let range = target.range.clone();
        let padding = self.indent(range.start).to_owned();
        let ending = self.line_ending();
        let head = range.start..bounds.first().copied().unwrap_or(range.end);
        let tail = bounds.last().copied().unwrap_or(range.end);
        let deeper = format!("{padding}    ");
        let view = modifiers
            .iter()
            .fold(self.src[head].to_owned(), |code, item| {
                separating(&code, item, &deeper, ending) + item
            });
        let line = self.line_range(tail);
        let closed = separating(&view, &self.src[tail..line.end], &padding, ending);
        let result = self.replace(range.start..tail, &closed);
        let scan = SyntaxScan::new(&view, false);
        let end = scan
            .tokens
            .iter()
            .rev()
            .find(|t| t.kind != Kind::Eof)
            .map_or(0, |t| t.end);
        let expected = range.start + byte_at(&view, end);
        let start = self.src[..range.start].encode_utf16().count() as u64;
        let after = Tree::parse(&result)?;
        if after.ast.spans.get(&start).map(|&e| after.byte(e)) != Some(expected) {
            return Err(problem("Expected a modifier"));
        }
        Ok(result)
    }

    fn inserting_modifier(
        &self,
        index: usize,
        prior: &Node,
        old: &Tree,
        target: &Node,
    ) -> Result<String> {
        let mut following = std::collections::HashMap::<&str, usize>::new();
        for modifier in prior.modifiers.iter().skip(index + 1) {
            *following.entry(&modifier.name).or_default() += 1;
        }
        let mut position = target.modifiers.len();
        for i in (0..target.modifiers.len()).rev() {
            let count = following
                .get(target.modifiers[i].name.as_str())
                .copied()
                .unwrap_or(0);
            if count == 0 {
                continue;
            }
            following.insert(&target.modifiers[i].name, count - 1);
            position = i;
        }
        let item = old
            .modifier_texts(prior, &self.node_indent(target))?
            .swap_remove(index);
        let point = self.modifier_bounds(target)?[position];
        let prefix = target.range.start..point;
        let line = self.line_range(point);
        let padding = self.indent(prefix.start).to_owned();
        let ending = self.line_ending();
        let deeper = format!("{padding}    ");
        let view = separating(&self.src[prefix.clone()], &item, &deeper, ending) + &item;
        let next = &self.src[point..line.end];
        let inner = if position < target.modifiers.len() {
            &deeper
        } else {
            &padding
        };
        let closed = separating(&view, next, inner, ending);
        Ok(self.replace(prefix, &closed))
    }

    /// `restoring(_:property:from:)`: the element `id` (or one modifier of it) as it was in `prior`.
    pub(super) fn restoring(
        &self,
        id: &str,
        property: Option<&str>,
        prior: &str,
    ) -> Result<String> {
        let old = Tree::parse(prior)?;
        let (a, b) = (old.node(id)?, self.node(id)?);
        if a.name != b.name {
            return Err(problem("Element kind changed"));
        }
        let previous = old.property_range(&a, property)?;
        let current = self.property_range(&b, property)?;
        let position =
            |node: &Node| property.and_then(|p| node.modifiers.iter().position(|m| m.name == p));
        let (before, after) = (position(&a), position(&b));
        if after.is_none()
            && let Some(before) = before
        {
            return self.inserting_modifier(before, &a, &old, &b);
        }
        let result = if let Some(after) = after {
            let item = match before {
                Some(before) => old
                    .modifier_texts(&a, &self.node_indent(&b))?
                    .swap_remove(before),
                None => String::new(),
            };
            self.replacing_modifier(after, &b, &item)?
        } else {
            self.replace(
                current,
                &old.reindented(&a, previous, &self.node_indent(&b)),
            )
        };
        if result == self.src {
            return Err(problem("Nothing to restore"));
        }
        Ok(result)
    }
}

/// `LoomElementSource.edit` for the `restore` operation.
pub fn restore(source: &str, element: &str, property: Option<&str>, prior: &str) -> Result<String> {
    let result = Tree::parse(source)?.restoring(element, property, prior)?;
    if result == source || result.len() > 2 << 20 {
        return Err(problem("No change or result too large"));
    }
    Tree::parse(&result)?;
    Ok(result)
}
