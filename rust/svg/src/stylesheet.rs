use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::attributes::{Attributes, Name, Text};
use crate::color::color;
use crate::numbers;
use crate::xml::Element;
use crate::{Error, WORK_LIMIT, error, text};

const PROPERTIES: [&str; 37] = [
    "color",
    "fill",
    "fill-opacity",
    "fill-rule",
    "clip-rule",
    "clip-path",
    "stroke",
    "stroke-opacity",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "paint-order",
    "opacity",
    "display",
    "visibility",
    "stop-color",
    "stop-opacity",
    "filter",
    "mask",
    "mask-type",
    "mix-blend-mode",
    "background-color",
    "color-interpolation",
    "color-interpolation-filters",
    "flood-color",
    "flood-opacity",
    "transform-origin",
    "transform-box",
    "font-size",
    "overflow",
    "marker",
    "marker-start",
    "marker-mid",
    "marker-end",
];
const MAXIMUM_COMPOUNDS: usize = 16;
const MAXIMUM_NESTING: usize = 8;

fn is_property(name: &str) -> bool {
    PROPERTIES.contains(&name)
}

fn is_paint_property(name: &str) -> bool {
    matches!(name, "color" | "fill" | "stroke" | "stop-color")
}

fn expanded(name: &str) -> impl Iterator<Item = Option<&'static str>> {
    let marker = name == "marker";
    let names = if marker {
        [Some("marker-start"), Some("marker-mid"), Some("marker-end")]
    } else {
        [None, None, None]
    };
    names.into_iter().take(if marker { 3 } else { 1 })
}

fn is_paint(value: &str) -> bool {
    let lower = text::lowercased(value);
    matches!(
        lower.as_str(),
        "none" | "inherit" | "initial" | "context-fill" | "context-stroke"
    ) || ["url(", "var("].iter().any(|p| text::starts_with(&lower, p))
        || color(value, Some(0)).is_some()
}

fn valid_filter_value(name: &str, value: &str) -> bool {
    let valid = match name {
        "flood-color" => color(value, Some(0)).is_some(),
        "flood-opacity" => crate::style::fraction(value).is_some(),
        "color-interpolation-filters" => crate::filters::linear_interpolation(value).is_some(),
        _ => return true,
    };
    valid || value.eq_ignore_ascii_case("inherit") || value.eq_ignore_ascii_case("initial")
}

fn is_stroke_linejoin(value: &str) -> bool {
    matches!(
        value.trim_matches([' ', '\t', '\n', '\r', '\u{c}']).to_ascii_lowercase().as_str(),
        "miter" | "miter-clip" | "arcs" | "round" | "bevel" | "inherit" | "initial"
    )
}

fn is_space(byte: u8) -> bool {
    numbers::is_space(byte) || byte == 0x0c
}

fn is_quote(byte: u8) -> bool {
    byte == b'"' || byte == b'\''
}

fn past_string(css: &[u8], i: usize, limit: usize) -> usize {
    let mut k = i + 1;
    while k < limit && css[k] != css[i] {
        k += if css[k] == b'\\' { 2 } else { 1 };
    }
    limit.min(k + 1)
}

fn end_of(css: &[u8], from: usize, to: usize, stops: impl Fn(u8) -> bool) -> usize {
    let mut i = from;
    let mut brackets = 0usize;
    while i < to {
        let byte = css[i];
        if is_quote(byte) {
            i = past_string(css, i, to);
            continue;
        }
        match byte {
            b'(' | b'[' => brackets += 1,
            b')' | b']' => brackets = brackets.saturating_sub(1),
            _ => {}
        }
        if brackets == 0 && stops(byte) {
            return i;
        }
        i += 1;
    }
    to
}

fn closing_brace(css: &[u8], from: usize, to: usize) -> usize {
    let mut i = from;
    let mut depth = 0;
    while i < to {
        let byte = css[i];
        if is_quote(byte) {
            i = past_string(css, i, to);
            continue;
        }
        if byte == b'{' {
            depth += 1;
        }
        if byte == b'}' {
            if depth == 0 {
                return i;
            }
            depth -= 1;
        }
        i += 1;
    }
    to
}

fn part(css: &str, from: usize, to: usize) -> Cow<'_, str> {
    match css.get(from..to) {
        Some(part) => Cow::Borrowed(text::trimmed_lines(part)),
        None => Cow::Owned(
            text::trimmed_lines(&String::from_utf8_lossy(&css.as_bytes()[from..to])).to_string(),
        ),
    }
}

fn without_comments(css: &str) -> Cow<'_, str> {
    let bytes = css.as_bytes();
    let needs_work = bytes.iter().enumerate().any(|(at, &byte)| {
        matches!(byte, b'/' | b'<' | b'-') && {
            let rest = &bytes[at..];
            rest.starts_with(b"/*") || rest.starts_with(b"<!--") || rest.starts_with(b"-->")
        }
    });
    if !needs_work {
        return Cow::Borrowed(css);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if is_quote(bytes[i]) {
            let end = past_string(bytes, i, bytes.len());
            out.extend_from_slice(&bytes[i..end]);
            i = end;
        } else if rest.starts_with(b"/*") {
            i += 2;
            while i < bytes.len() && !bytes[i..].starts_with(b"*/") {
                i += 1;
            }
            i = bytes.len().min(i + 2);
            if !matches!(bytes.get(i), Some(b'.' | b'#' | b'[' | b':')) {
                out.push(b' ');
            }
        } else if rest.starts_with(b"<!--") {
            i += 4;
        } else if rest.starts_with(b"-->") {
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}

fn strip_important(value: &str) -> (&str, bool) {
    if !value.contains('!') {
        return (value, false);
    }
    match text::rfind_char(value, '!') {
        Some(mark) if text::lowercased(text::trimmed_lines(&value[mark + 1..])) == "important" => {
            (text::trimmed_lines(&value[..mark]), true)
        }
        _ => (value, false),
    }
}

fn inline_declarations(css: &str) -> impl Iterator<Item = Cow<'_, str>> {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start >= css.len() {
            return None;
        }
        let stop = end_of(css.as_bytes(), start, css.len(), |b| b == b';');
        let declaration = part(css, start, stop);
        start = stop + 1;
        Some(declaration)
    })
}

fn apply_cleaned<'s>(
    cleaned: &'s str,
    keep: impl Fn(&'s str) -> Text<'s>,
    out: &mut Attributes<'s>,
    warnings: &mut Vec<String>,
) {
    let bytes = cleaned.as_bytes();
    let mut important: HashSet<Text<'s>> = HashSet::new();
    let mut start = 0;
    while start < bytes.len() {
        let stop = end_of(bytes, start, bytes.len(), |b| b == b';');
        let colon = bytes[start..stop]
            .iter()
            .position(|&b| b == b':')
            .map(|at| start + at);
        let from = start;
        start = stop + 1;
        let Some(colon) = colon else { continue };
        let key = part(cleaned, from, colon);
        if key.is_empty() {
            continue;
        }
        let lower = if key.bytes().any(|b| b.is_ascii_uppercase() || !b.is_ascii()) {
            Cow::Owned(text::lowercased(&key))
        } else {
            key
        };
        let raw = text::trimmed_lines(&cleaned[colon + 1..stop]);
        let (value, is_important) = strip_important(raw);
        if is_paint_property(&lower) && !is_paint(value) {
            warnings.push(format!("unknown paint {}", text::prefix(value, 32)));
            continue;
        }
        if !valid_filter_value(&lower, value) {
            continue;
        }
        if lower == "stroke-linejoin" && !is_stroke_linejoin(value) {
            continue;
        }
        let lower: Text<'s> = match lower {
            Cow::Borrowed(name) => keep(name),
            Cow::Owned(name) => Text::from(name),
        };
        for name in expanded(&lower) {
            let name = name.map_or_else(|| lower.clone(), Text::Borrowed);
            if is_important {
                important.insert(name.clone());
            } else if important.contains(&name) {
                continue;
            }
            out.set_named(name, keep(value));
        }
    }
}

pub(crate) fn apply_inline_style<'a>(
    style: &Text<'a>,
    out: &mut Attributes<'a>,
    warnings: &mut Vec<String>,
) {
    match style {
        Text::Borrowed(style) => match without_comments(style) {
            Cow::Borrowed(cleaned) => apply_cleaned(cleaned, Text::Borrowed, out, warnings),
            Cow::Owned(cleaned) => apply_owned(&cleaned, out, warnings),
        },
        Text::Shared(style) => apply_owned(&without_comments(style), out, warnings),
    }
}

fn apply_owned(cleaned: &str, out: &mut Attributes, warnings: &mut Vec<String>) {
    let mut own = Attributes::default();
    apply_cleaned(cleaned, Text::Borrowed, &mut own, warnings);
    own.for_each(|name, value| out.set_named(name.to_string().into(), value.to_string().into()));
}

#[derive(Clone, Copy)]
enum Combinator {
    Descendant,
    Child,
}

#[derive(PartialEq, Clone, Copy)]
enum Outcome {
    Matched,
    Failed,
    Exhausted,
}

#[derive(Default)]
struct Compound {
    kind: Option<String>,
    root: usize,
    ids: Vec<String>,
    classes: Vec<String>,
    attributes: Vec<(String, Option<String>)>,
}

impl Compound {
    fn specificity(&self) -> usize {
        let middle = self.classes.len() + self.attributes.len() + self.root;
        (self.ids.len().min(1023) << 20)
            | (middle.min(1023) << 10)
            | usize::from(self.kind.is_some())
    }

    fn work(&self, node: &Node) -> usize {
        let compared =
            self.ids.len() + self.attributes.len() + self.classes.len() * node.classes.len();
        1 + compared / 8
    }

    fn matches(&self, node: &Node, elements: &[Element], root: bool, source: &str) -> bool {
        let element = &elements[node.element];
        if self.kind.as_ref().is_some_and(|kind| *kind != element.name) || (self.root > 0 && !root) {
            return false;
        }
        let attrs = &element.attrs;
        if !self.ids.is_empty()
            && !attrs
                .get(Name::Id)
                .is_some_and(|id| self.ids.iter().all(|wanted| wanted == id))
        {
            return false;
        }
        if !self
            .classes
            .iter()
            .all(|wanted| node.classes.contains(&wanted.as_str()))
        {
            return false;
        }
        self.attributes.iter().all(|(name, value)| {
            let actual = match Name::known(name) {
                Some(known) => attrs.get(known).or_else(|| match element.raw_d {
                    Some((from, to)) if known == Name::D => source.get(from..to),
                    _ => None,
                }),
                None => attrs.others.get(name.as_str()).map(AsRef::as_ref),
            };
            actual.is_some_and(|actual| value.as_ref().is_none_or(|value| value == actual))
        })
    }
}

struct Declaration {
    name: Rc<str>,
    value: Rc<str>,
    important: bool,
}

struct Rule {
    compounds: Vec<Compound>,
    combinators: Vec<Combinator>,
    specificity: usize,
    declarations: Rc<[Declaration]>,
    duplicates: bool,
}

impl Rule {
    fn matches(
        &self,
        walk: &Walk,
        steps: &mut usize,
        maximum_steps: usize,
        position: usize,
        depth: usize,
    ) -> Result<Outcome, Error> {
        *steps += self.compounds[position].work(&walk.path[depth]);
        if *steps > maximum_steps {
            return error(format!(
                "style sheets need more than {} matching steps",
                maximum_steps
            ));
        }
        if !self.compounds[position].matches(
            &walk.path[depth],
            walk.elements,
            depth == 0,
            walk.source,
        ) {
            return Ok(Outcome::Failed);
        }
        let Some(&combinator) = self.combinators.get(position) else {
            return Ok(Outcome::Matched);
        };
        match combinator {
            Combinator::Child if depth > 0 => {
                self.matches(walk, steps, maximum_steps, position + 1, depth - 1)
            }
            Combinator::Child => Ok(Outcome::Exhausted),
            Combinator::Descendant => {
                for ancestor in (0..depth).rev() {
                    let outcome =
                        self.matches(walk, steps, maximum_steps, position + 1, ancestor)?;
                    if outcome != Outcome::Failed {
                        return Ok(outcome);
                    }
                }
                Ok(Outcome::Exhausted)
            }
        }
    }
}

struct Node<'e> {
    element: usize,
    classes: Vec<&'e str>,
}

pub(crate) struct Sheet {
    pub warnings: Vec<String>,
    rules: Vec<Rule>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_kind: HashMap<String, Vec<usize>>,
    universal: Vec<usize>,
    maximum_steps: usize,
    pub steps: usize,
    pub copied: usize,
}

type Winners = Vec<(Rc<[Declaration]>, usize)>;

struct Walk<'e, 'a> {
    elements: &'e [Element<'a>],
    source: &'e str,
    split: bool,
    path: Vec<Node<'e>>,
    matched: Vec<usize>,
    styled: Vec<(usize, Winners)>,
}

impl Sheet {
    pub fn new(maximum_steps: usize) -> Self {
        Self {
            warnings: Vec::new(),
            rules: Vec::new(),
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_kind: HashMap::new(),
            universal: Vec::new(),
            maximum_steps,
            steps: 0,
            copied: 0,
        }
    }

    fn note(&mut self, message: String) {
        if self.warnings.len() < 32 && !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    pub fn add(&mut self, element: &Element) {
        let kind = text::lowercased(text::trimmed_lines(
            element.attrs.named("type").unwrap_or(""),
        ));
        if !kind.is_empty() && kind != "text/css" {
            self.note(format!(
                "style sheets of type {} are ignored",
                text::prefix(&kind, 32)
            ));
            return;
        }
        if !self.applies(element.attrs.named("media").unwrap_or("")) {
            return;
        }
        let css = without_comments(&element.text);
        self.parse_blocks(&css, 0, css.len(), 0);
    }

    fn applies(&mut self, media: &str) -> bool {
        let lower = text::lowercased(media);
        let queries: Vec<&str> = text::split_on(&lower, ',')
            .into_iter()
            .map(text::trimmed_lines)
            .collect();
        fn simple(q: &str) -> &str {
            q.strip_prefix("only")
                .filter(|rest| rest.starts_with(char::is_whitespace))
                .map_or(q, str::trim_start)
        }
        if queries.is_empty()
            || queries
                .iter()
                .any(|q| matches!(simple(q), "" | "all" | "screen"))
        {
            return true;
        }
        if queries.iter().any(|q| simple(q) != "print") {
            self.note("media conditions in style sheets are ignored with their rules".into());
        }
        false
    }

    fn parse_blocks(&mut self, css: &str, from: usize, to: usize, nesting: usize) {
        let bytes = css.as_bytes();
        let mut start = from;
        while start < to {
            while start < to && is_space(bytes[start]) {
                start += 1;
            }
            let at_rule = start < to && bytes[start] == b'@';
            let end = end_of(bytes, start, to, |b| b == b'{' || (at_rule && b == b';'));
            let prelude = part(css, start, end);
            if !(end < to && bytes[end] == b'{') {
                if text::starts_with(&text::lowercased(&prelude), "@import") {
                    self.note("external references are ignored".into());
                }
                start = end + 1;
                continue;
            }
            let close = closing_brace(bytes, end + 1, to);
            if at_rule {
                self.parse_at_rule(&prelude, css, end + 1, close, nesting);
            } else {
                self.parse_rule(&prelude, css, end + 1, close);
            }
            start = close + 1;
        }
    }

    fn parse_at_rule(&mut self, prelude: &str, css: &str, from: usize, to: usize, nesting: usize) {
        let length: usize = text::clusters(prelude)
            .take_while(|(_, c)| !text::is_space_character(c) && *c != "(")
            .map(|(length, _)| length)
            .sum();
        let name = text::lowercased(&prelude[..length]);
        match name.as_str() {
            "@media" => {
                if nesting < MAXIMUM_NESTING
                    && self.applies(text::drop_first(prelude, text::count(&name)))
                {
                    self.parse_blocks(css, from, to, nesting + 1);
                }
            }
            "@font-face" | "@page" => {}
            "@keyframes" | "@-webkit-keyframes" => {
                self.note("SVG animations are ignored; animate with Loom modifiers".into())
            }
            _ => self.note(format!(
                "{} rules in style sheets are ignored",
                text::prefix(&name, 32)
            )),
        }
    }

    fn parse_rule(&mut self, prelude: &str, css: &str, from: usize, to: usize) {
        let declarations: Rc<[Declaration]> = self.parse_declarations(css, from, to).into();
        if declarations.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        let duplicates = !declarations.iter().all(|d| seen.insert(&*d.name));
        let source = prelude.as_bytes();
        let mut start = 0;
        while start <= source.len() {
            let end = end_of(source, start, source.len(), |b| b == b',');
            match selector(prelude, start, end) {
                Some((compounds, combinators)) => {
                    let specificity = compounds.iter().map(Compound::specificity).sum();
                    self.insert(Rule {
                        compounds,
                        combinators,
                        specificity,
                        declarations: declarations.clone(),
                        duplicates,
                    });
                }
                None => {
                    let shown = part(prelude, start, end);
                    self.note(format!(
                        "the style selector {} is not supported and is ignored",
                        text::prefix(&shown, 48)
                    ));
                }
            }
            start = end + 1;
        }
    }

    fn insert(&mut self, rule: Rule) {
        let index = self.rules.len();
        let subject = &rule.compounds[0];
        let list = if let Some(id) = subject.ids.first() {
            self.by_id.entry(id.clone()).or_default()
        } else if let Some(name) = subject.classes.first() {
            self.by_class.entry(name.clone()).or_default()
        } else if let Some(kind) = &subject.kind {
            self.by_kind.entry(kind.clone()).or_default()
        } else {
            &mut self.universal
        };
        list.push(index);
        self.rules.push(rule);
    }

    fn parse_declarations(&mut self, css: &str, from: usize, to: usize) -> Vec<Declaration> {
        let mut out = Vec::new();
        let mut start = from;
        while start < to {
            let end = end_of(css.as_bytes(), start, to, |b| b == b';');
            let declaration = part(css, start, end);
            start = end + 1;
            let Some(colon) = text::find_char(&declaration, ':') else {
                continue;
            };
            if text::contains_char(&declaration, '{') || text::contains_char(&declaration, ';') {
                continue;
            }
            let name = declaration[..colon]
                .trim_matches([' ', '\t', '\n', '\r', '\u{c}'])
                .to_ascii_lowercase();
            let (value, important) =
                strip_important(text::trimmed_lines(&declaration[colon + 1..]));
            if name == "transform" {
                self.note(
                    "transform in style sheets is ignored; use the transform attribute".into(),
                );
            }
            if !is_property(&name) || value.is_empty() || !valid_filter_value(&name, value) {
                continue;
            }
            if is_paint_property(&name) && !is_paint(value) {
                self.note(format!("unknown paint {}", text::prefix(value, 32)));
                continue;
            }
            if name == "stroke-linejoin" && !is_stroke_linejoin(value) {
                continue;
            }
            let name: Rc<str> = name.into();
            let value: Rc<str> = value.into();
            for property in expanded(&name) {
                out.push(Declaration {
                    name: property.map_or_else(|| name.clone(), Rc::from),
                    value: value.clone(),
                    important,
                });
            }
        }
        out
    }

    pub fn apply(
        &mut self,
        elements: &mut [Element],
        root: usize,
        source: &str,
    ) -> Result<(), Error> {
        if self.rules.is_empty() {
            return Ok(());
        }
        let split = !self.by_class.is_empty()
            || self
                .rules
                .iter()
                .any(|r| r.compounds.iter().any(|c| !c.classes.is_empty()));
        let mut walk = Walk {
            elements,
            source,
            split,
            path: Vec::new(),
            matched: Vec::new(),
            styled: Vec::new(),
        };
        self.collect(&mut walk, root)?;
        let styled = walk.styled;
        for (element, winners) in styled {
            write(&winners, &mut elements[element]);
        }
        Ok(())
    }

    fn check(&mut self, walk: &mut Walk, key: Lookup) -> Result<(), Error> {
        let candidates = match key {
            Lookup::Universal => Some(&self.universal),
            Lookup::Kind(name) => self.by_kind.get(name),
            Lookup::Id(name) => self.by_id.get(name),
            Lookup::Class(name) => self.by_class.get(name),
        };
        let depth = walk.path.len() - 1;
        for &rule in candidates.into_iter().flatten() {
            if self.rules[rule].matches(walk, &mut self.steps, self.maximum_steps, 0, depth)?
                == Outcome::Matched
            {
                walk.matched.push(rule);
            }
        }
        Ok(())
    }

    fn copy(&mut self, rule: usize) {
        for declaration in self.rules[rule].declarations.iter() {
            self.copied += 1 + if declaration.important {
                declaration.value.len()
            } else {
                0
            };
        }
    }

    fn collect<'e>(&mut self, walk: &mut Walk<'e, '_>, index: usize) -> Result<(), Error> {
        let elements: &'e [Element] = walk.elements;
        let element = &elements[index];
        let mut classes = Vec::new();
        if walk.split
            && let Some(raw) = element.attrs.get(Name::Class).filter(|raw| !raw.is_empty())
        {
            if raw.bytes().any(|b| b.is_ascii_whitespace()) {
                classes = raw.split_ascii_whitespace().collect();
            } else {
                classes.push(raw);
            }
        }
        walk.path.push(Node {
            element: index,
            classes,
        });
        walk.matched.clear();
        self.check(walk, Lookup::Universal)?;
        self.check(walk, Lookup::Kind(&element.name))?;
        if !self.by_id.is_empty()
            && let Some(id) = element.attrs.get(Name::Id)
        {
            self.check(walk, Lookup::Id(id))?;
        }
        if !self.by_class.is_empty() {
            let mut seen = HashSet::new();
            let count = walk.path.last().map_or(0, |n| n.classes.len());
            for at in 0..count {
                let Some(&name) = walk.path.last().and_then(|n| n.classes.get(at)) else {
                    break;
                };
                if count == 1 || seen.insert(name) {
                    self.check(walk, Lookup::Class(name))?;
                }
            }
        }
        if !walk.matched.is_empty() {
            let mut matched = std::mem::take(&mut walk.matched);
            matched.sort_by_key(|&rule| (self.rules[rule].specificity, rule));
            let too_much = || error(format!("more than {WORK_LIMIT} steps to apply the styles"));
            for &rule in &matched {
                self.copy(rule);
                if self.copied >> 2 > WORK_LIMIT {
                    return too_much();
                }
            }
            let winners = if matched.len() == 1 && !self.rules[matched[0]].duplicates {
                let declarations = &self.rules[matched[0]].declarations;
                (0..declarations.len())
                    .map(|at| (declarations.clone(), at))
                    .collect()
            } else {
                self.merge(&matched)
            };
            walk.styled.push((index, winners));
            walk.matched = matched;
        }
        for &child in &element.children {
            self.collect(walk, child)?;
        }
        walk.path.pop();
        Ok(())
    }

    fn merge(&self, matched: &[usize]) -> Winners {
        let mut winners: Winners = Vec::new();
        for &rule in matched {
            let declarations = &self.rules[rule].declarations;
            for (at, declaration) in declarations.iter().enumerate() {
                match winners
                    .iter_mut()
                    .find(|(list, i)| list[*i].name == declaration.name)
                {
                    Some(slot) => {
                        if !slot.0[slot.1].important || declaration.important {
                            *slot = (declarations.clone(), at);
                        }
                    }
                    None => winners.push((declarations.clone(), at)),
                }
            }
        }
        winners
    }
}

#[derive(Clone, Copy)]
enum Lookup<'k> {
    Universal,
    Kind(&'k str),
    Id(&'k str),
    Class(&'k str),
}

fn write(winners: &[(Rc<[Declaration]>, usize)], element: &mut Element) {
    let has_important = winners.iter().any(|(list, at)| list[*at].important);
    let attrs = Rc::make_mut(&mut element.attrs);
    let inline = if has_important {
        without_comments(attrs.get(Name::Style).unwrap_or("")).into_owned()
    } else {
        String::new()
    };
    let fixed: HashSet<String> = inline_declarations(&inline)
        .filter_map(|declaration| {
            let colon = text::find_char(&declaration, ':')?;
            let (value, is_important) =
                strip_important(text::trimmed_lines(&declaration[colon + 1..]));
            if !is_important {
                return None;
            }
            let name = declaration[..colon]
                .trim_matches([' ', '\t', '\n', '\r', '\u{c}'])
                .to_ascii_lowercase();
            if (is_paint_property(&name) && !is_paint(value))
                || !valid_filter_value(&name, value)
                || (name == "stroke-linejoin" && !is_stroke_linejoin(value))
            {
                return None;
            }
            Some(name)
        })
        .collect();
    let mut important = String::new();
    for (list, at) in winners {
        let declaration = &list[*at];
        if !declaration.important {
            attrs.set_named(
                Text::Shared(declaration.name.clone()),
                Text::Shared(declaration.value.clone()),
            );
        } else if !fixed.contains(&*declaration.name) {
            important.extend([&declaration.name, ":", &declaration.value, "!important;"]);
        }
    }
    if !important.is_empty() {
        important.push_str(&inline);
        attrs.set(Name::Style, important);
    }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte >= 0x80
}

fn is_name(text: &str) -> bool {
    let mut at = 0;
    identifier(text.as_bytes(), &mut at).is_some() && at == text.len()
}

fn identifier(source: &[u8], i: &mut usize) -> Option<String> {
    let start = *i;
    if source.get(*i).is_none_or(u8::is_ascii_digit) {
        return None;
    }
    if source.get(*i) == Some(&b'-')
        && !source.get(*i + 1).is_some_and(|&b| {
            b.is_ascii_alphabetic() || matches!(b, b'_' | b'-') || b >= 0x80
        })
    {
        return None;
    }
    while source.get(*i).is_some_and(|&b| is_name_byte(b)) {
        *i += 1;
    }
    (*i > start).then(|| String::from_utf8_lossy(&source[start..*i]).into_owned())
}

fn selector(prelude: &str, from: usize, to: usize) -> Option<(Vec<Compound>, Vec<Combinator>)> {
    let source = &prelude.as_bytes()[..to];
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    let mut pending = None;
    let mut i = from;
    loop {
        let start = i;
        while i < to && is_space(source[i]) {
            i += 1;
        }
        if i >= to {
            break;
        }
        if source[i] == b'>' {
            if compounds.is_empty() || pending.is_some() {
                return None;
            }
            pending = Some(Combinator::Child);
            i += 1;
            continue;
        }
        if !compounds.is_empty() {
            if pending.is_none() && i <= start {
                return None;
            }
            combinators.push(pending.take().unwrap_or(Combinator::Descendant));
        }
        if compounds.len() >= MAXIMUM_COMPOUNDS {
            return None;
        }
        compounds.push(compound(prelude, source, &mut i)?);
    }
    if compounds.is_empty() || pending.is_some() {
        return None;
    }
    compounds.reverse();
    combinators.reverse();
    Some((compounds, combinators))
}

fn compound(prelude: &str, source: &[u8], i: &mut usize) -> Option<Compound> {
    let mut out = Compound::default();
    let start = *i;
    if source[*i] == b'*' {
        *i += 1;
    } else {
        out.kind = identifier(source, i);
    }
    while let Some(&mark) = source.get(*i) {
        match mark {
            b'.' | b'#' => {
                *i += 1;
                let name = identifier(source, i)?;
                if mark == b'.' {
                    out.classes.push(name)
                } else {
                    out.ids.push(name)
                }
            }
            b':' => {
                *i += 1;
                if !identifier(source, i)?.eq_ignore_ascii_case("root") {
                    return None;
                }
                out.root += 1;
            }
            b'[' => out.attributes.push(attribute(prelude, source, i)?),
            _ => break,
        }
    }
    (*i > start).then_some(out)
}

fn attribute(prelude: &str, source: &[u8], i: &mut usize) -> Option<(String, Option<String>)> {
    let mut close = *i + 1;
    while close < source.len() && source[close] != b']' {
        if is_quote(source[close]) {
            let quote = source[close];
            close += 1;
            while close < source.len() && source[close] != quote {
                close += if source[close] == b'\\' { 2 } else { 1 };
            }
            close = source.len().min(close + 1);
        } else {
            close += 1;
        }
    }
    if close >= source.len() {
        return None;
    }
    let inner = part(prelude, *i + 1, close);
    *i = close + 1;
    let Some(equals) = text::find_char(&inner, '=') else {
        return is_name(&inner).then(|| (inner.into_owned(), None));
    };
    let name = text::trimmed_lines(&inner[..equals]);
    let mut value = text::trimmed_lines(&inner[equals + 1..]);
    match text::clusters(value).next() {
        Some((_, quote @ ("\"" | "'"))) => {
            if text::count(value) < 2 || !text::ends_with(value, quote) {
                return None;
            }
            value = text::drop_ends(value);
        }
        _ => {
            let mut at = 0;
            identifier(value.as_bytes(), &mut at)?;
            if at != value.len() {
                return None;
            }
        }
    }
    (is_name(name) && !text::contains_char(value, '\\'))
        .then(|| (name.to_string(), Some(value.to_string())))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::xml;

    #[test]
    fn a_value_of_a_style_sheet_is_shared_by_the_elements_it_matches() {
        let value = "x".repeat(100_000);
        let source = format!(
            r#"<svg><style>*{{filter:{value}}}</style>{}</svg>"#,
            "<rect/>".repeat(2000)
        );
        let mut document = xml::parse(&source, 4096, 8, 1 << 20).unwrap();
        let mut sheet = Sheet::new(1 << 20);
        for element in &document.elements {
            if element.name == "style" {
                sheet.add(element);
            }
        }
        sheet
            .apply(&mut document.elements, document.root, &source)
            .unwrap();
        let values: Vec<&str> = document
            .elements
            .iter()
            .filter_map(|element| element.attrs.get(Name::Filter))
            .collect();
        let copies: HashSet<*const u8> = values.iter().map(|value| value.as_ptr()).collect();
        assert_eq!((values.len(), copies.len()), (2002, 1));
    }

    #[test]
    fn nbsp_is_part_of_class_name() {
        let svg = "<svg viewBox='0 0 100 100'><style>.a{fill:red}</style><rect width='5' height='5' class='a\u{a0}b'/></svg>";
        let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
        let node = compiled.vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0x0000_00ff));
    }

    #[test]
    fn repeated_root_increases_specificity() {
        let svg = "<svg viewBox='0 0 100 100'><style>:root:root rect{fill:red} :root rect{fill:blue}</style><rect width='5' height='5'/></svg>";
        let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
        let node = compiled.vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0xff00_00ff));
    }

    #[test]
    fn invalid_important_does_not_hide_valid_paint() {
        let svg = "<svg viewBox='0 0 100 100'><style>rect{fill:blue!important}</style><rect width='5' height='5' style='fill:bogus!important'/></svg>";
        let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
        let node = compiled.vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0x0000_ffff));
    }

    #[test]
    fn comment_does_not_create_descendant_selector() {
        let svg = "<svg viewBox='0 0 100 100'><style>rect/**/.a{fill:red}</style><rect width='5' height='5' class='a'/></svg>";
        let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
        let node = compiled.vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0xff00_00ff));
    }

    #[test]
    fn root_pseudo_class_is_ascii_case_insensitive() {
        let svg = "<svg viewBox='0 0 10 10'><style>:ROOT rect{fill:red}</style><rect width='4' height='4'/></svg>";
        let compiled = crate::compile(svg, &crate::Limits::APP).unwrap();
        let node = compiled.vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0xff00_00ff));
    }

    #[test]
    fn invalid_identifier_and_unquoted_numeric_attribute_are_rejected() {
        let dash = "<svg viewBox='0 0 10 10'><style>.-1{fill:red}</style><rect width='4' height='4' class='-1'/></svg>";
        let node = crate::compile(dash, &crate::Limits::APP).unwrap().vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0x0000_00ff));

        let num = "<svg viewBox='0 0 10 10'><style>[width=4]{fill:red}</style><rect width='4' height='4'/></svg>";
        let node = crate::compile(num, &crate::Limits::APP).unwrap().vector.nodes.into_iter().find(|n| !n.group).unwrap();
        assert_eq!(node.fill, crate::vector::Paint::Color(0x0000_00ff));
    }
}
