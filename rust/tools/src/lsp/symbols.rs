use super::{
    entries::{Entry, Parameter},
    units::{self, Tokens, Units, end, length, name_range, start, trim},
};
use crate::{Parser, Token, TokenKind};
use loom_strings::equal;
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    TopLevel,
    View,
    Action,
    Scene3D,
    TextSpans,
    Source,
    TypeAnnotation,
    TypeBody,
}

pub struct State {
    pub range: Range<usize>,
    pub name: String,
    pub ty: Option<String>,
    pub call: Option<String>,
}

pub struct Function {
    pub range: Range<usize>,
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub returns: Option<String>,
    pub is_async: bool,
}

pub struct Component {
    pub range: Range<usize>,
    pub name: String,
    pub parameters: Vec<Parameter>,
}

pub struct Handler {
    pub range: Range<usize>,
    pub name: String,
    pub parameters: Vec<String>,
}

#[derive(Clone)]
pub struct Local {
    pub name: String,
    pub ty: Option<String>,
    pub range: Range<usize>,
    pub scope: Range<usize>,
    declaration: Option<(usize, bool)>,
}

#[derive(Clone)]
struct Frame {
    scope: Scope,
    range: Range<usize>,
}

#[derive(Default)]
pub struct Symbols {
    pub tokens: Vec<Token>,
    pub libraries: BTreeSet<String>,
    pub aliases: BTreeMap<String, String>,
    pub states: Vec<State>,
    pub functions: Vec<Function>,
    pub components: Vec<Component>,
    pub handlers: Vec<Handler>,
    pub type_ranges: BTreeMap<String, Range<usize>>,
    pub enum_ranges: BTreeMap<String, Range<usize>>,
    pub types: BTreeMap<String, Vec<(String, String)>>,
    pub enums: BTreeMap<String, Vec<String>>,
    pub locals: Vec<Local>,
    bodies: Vec<(usize, Vec<Local>)>,
    frames: Vec<Frame>,
    probe: RefCell<Option<Probe>>,
}

fn named<'a, T>(map: &'a BTreeMap<String, T>, name: &str) -> Option<&'a T> {
    map.get(name).or_else(|| {
        map.iter()
            .find(|(key, _)| equal(key, name))
            .map(|(_, value)| value)
    })
}

struct Probe {
    parser: Parser,
    places: Vec<(usize, usize)>,
}

const ACTION_MODIFIERS: &[&str] = &[
    "onTap",
    "onChange",
    "onMenu",
    "onLongPress",
    "onDoubleTap",
    "onMagnify",
    "onRotate",
    "onPress",
    "onScroll",
    "onLook",
    "onHover",
    "onDrag",
    "onSwipe",
    "onSwipeDrag",
    "onFocus",
    "onLink",
    "onTextAction",
    "onRemove",
    "onScrub",
    "onPage",
    "onDrop",
    "onDropHover",
    "onZoom",
    "onZoomOut",
    "reveal",
    "onReveal",
    "accessibilityAction",
    "onAccessibilityAction",
    "onAccessibilityPress",
    "onAppear",
    "onDisappear",
    "onFlight",
    "onMove",
    "action",
];

fn slice(source: &Units, range: Range<usize>) -> Option<String> {
    if range.end <= range.start || range.end > source.len() {
        return None;
    }
    let text = source.text(range);
    let text = trim(&text);
    (!text.is_empty()).then(|| text.to_owned())
}

fn read_type(tokens: &[Token], from: usize, source: &Units) -> (Option<String>, usize) {
    let mut at = from;
    let Some(first) = tokens.get(at).map(start) else {
        return (None, at);
    };
    let mut depth = 0;
    let mut last = first;
    while at < tokens.len() {
        match &tokens[at].kind {
            TokenKind::Symbol("[") => {
                depth += 1;
                last = end(&tokens[at]);
                at += 1;
            }
            TokenKind::Symbol("]") if depth > 0 => {
                depth -= 1;
                last = end(&tokens[at]);
                at += 1;
                if depth == 0 {
                    if tokens.is_symbol(at, "?") {
                        last = end(&tokens[at]);
                        at += 1;
                    }
                    break;
                }
            }
            TokenKind::Symbol("?" | ":") if depth > 0 => {
                last = end(&tokens[at]);
                at += 1;
            }
            TokenKind::Ident(_) => {
                last = end(&tokens[at]);
                at += 1;
                if tokens.is_symbol(at, ".") && tokens.ident(at + 1).is_some() {
                    last = end(&tokens[at + 1]);
                    at += 2;
                }
                if depth == 0 {
                    if tokens.is_symbol(at, "?") {
                        last = end(&tokens[at]);
                        at += 1;
                    }
                    break;
                }
            }
            _ => break,
        }
    }
    (slice(source, first..last), at)
}

fn read_default(tokens: &[Token], from: usize, source: &Units) -> (Option<String>, usize) {
    let mut at = from;
    let first = tokens.get(at).map_or(0, start);
    let mut last = first;
    let mut depth = 0;
    while let Some(token) = tokens.get(at) {
        match token.kind {
            TokenKind::Symbol("(" | "[" | "{") => depth += 1,
            TokenKind::Symbol(")" | "]" | "}") => {
                if depth == 0 {
                    break;
                }
                depth -= 1
            }
            TokenKind::Symbol(",") if depth == 0 => break,
            _ => {}
        }
        last = end(token);
        at += 1;
    }
    (slice(source, first..last), at)
}

pub fn read_parameters(
    tokens: &[Token],
    from: usize,
    source: &Units,
    has_defaults: bool,
) -> (Vec<(Parameter, Range<usize>)>, usize) {
    let mut out = Vec::new();
    if !tokens.is_symbol(from, "(") {
        return (out, from);
    }
    let mut at = from + 1;
    while at < tokens.len() && !tokens.is_symbol(at, ")") {
        let Some(name) = tokens.ident(at).map(str::to_owned) else {
            at += 1;
            continue;
        };
        let range = name_range(&tokens[at]);
        at += 1;
        let (mut ty, mut default) = (None, None);
        if tokens.is_symbol(at, ":") {
            (ty, at) = read_type(tokens, at + 1, source);
        }
        if has_defaults && tokens.is_symbol(at, "=") {
            (default, at) = read_default(tokens, at + 1, source);
        }
        let parameter = Parameter {
            name,
            ty,
            is_optional: default.is_some(),
            default,
            summary: None,
        };
        out.push((parameter, range));
        if tokens.is_symbol(at, ",") {
            at += 1
        }
    }
    if tokens.is_symbol(at, ")") {
        at += 1
    }
    (out, at)
}

type Bound = (String, Option<String>, Range<usize>);

struct Scan<'a> {
    tokens: &'a [Token],
    source: &'a Units,
    open: Vec<Frame>,
    bodies: HashSet<usize>,
}

impl Scan<'_> {
    fn brace(&self, brace: usize) -> (Scope, Vec<Bound>) {
        let tokens = self.tokens;
        let parent = self.open.last().map_or(Scope::TopLevel, |f| f.scope);
        if parent == Scope::Action || self.bodies.contains(&brace) {
            return (Scope::Action, vec![]);
        }
        let Some(before) = brace.checked_sub(1) else {
            return (Scope::View, vec![]);
        };
        if matches!(tokens.symbol(before), Some("(" | "," | ":")) {
            let is_record = tokens.is_symbol(brace + 1, "...");
            return (if is_record { parent } else { Scope::Action }, vec![]);
        }
        if tokens.is_symbol(before, ")") {
            let mut depth = 1;
            let mut open = before;
            while open > 0 && depth > 0 {
                open -= 1;
                match tokens.symbol(open) {
                    Some(")") => depth += 1,
                    Some("(") => depth -= 1,
                    _ => {}
                }
            }
            let Some((at, head)) = open
                .checked_sub(1)
                .filter(|_| depth == 0)
                .and_then(|at| Some((at, tokens.ident(at)?)))
            else {
                return (Scope::View, vec![]);
            };
            let previous = at.checked_sub(1);
            if ACTION_MODIFIERS.contains(&head)
                && previous.is_some_and(|p| tokens.is_symbol(p, "."))
            {
                return (Scope::Action, vec![]);
            }
            match head {
                "withAnimation" | "animate" | "after" | "every" | "debounce" | "throttle" => {
                    return (Scope::Action, vec![]);
                }
                "Button" => {
                    let is_view = open + 1 >= before
                        || tokens.ident(open + 1).is_some()
                            && open + 2 < before
                            && tokens.is_symbol(open + 2, ":");
                    return (if is_view { Scope::View } else { Scope::Action }, vec![]);
                }
                "Scene3D" => return (Scope::Scene3D, vec![]),
                "Text" => return (Scope::TextSpans, vec![]),
                _ => {}
            }
            return match previous.and_then(|p| tokens.ident(p)) {
                Some("on") => {
                    let names = (open + 1..before).filter_map(|i| {
                        Some((tokens.ident(i)?.to_owned(), None, name_range(&tokens[i])))
                    });
                    (Scope::Action, names.collect())
                }
                Some(word @ ("component" | "func")) => {
                    let is_view = word == "component";
                    let (found, _) = read_parameters(tokens, open, self.source, is_view);
                    let names = found.into_iter().map(|(p, range)| (p.name, p.ty, range));
                    let scope = if is_view { Scope::View } else { Scope::Action };
                    (scope, names.collect())
                }
                _ => (Scope::View, vec![]),
            };
        }
        let scope = tokens.ident(before).and_then(|head| {
            let previous = before.checked_sub(1);
            let after_dot = previous.is_some_and(|p| tokens.is_symbol(p, "."));
            if after_dot && ACTION_MODIFIERS.contains(&head)
                || matches!(head, "withAnimation" | "animate")
            {
                return Some(Scope::Action);
            }
            match previous.and_then(|p| tokens.ident(p)) {
                Some("on") => return Some(Scope::Action),
                Some("type" | "enum") => return Some(Scope::TypeBody),
                _ => {}
            }
            match head {
                "Text" => Some(Scope::TextSpans),
                "Scene3D" => Some(Scope::Scene3D),
                _ => None,
            }
        });
        (scope.unwrap_or(Scope::View), vec![])
    }

    fn starts_key(&self, at: usize) -> bool {
        matches!(self.tokens.ident(at), Some("key" | "id"))
            && matches!(
                self.tokens[at - 1].kind,
                TokenKind::Ident(_)
                    | TokenKind::Number(..)
                    | TokenKind::Pixels(_)
                    | TokenKind::String(_)
                    | TokenKind::Symbol(")" | "]")
            )
    }

    fn lambda_parameters(&self, arrow: usize) -> Vec<usize> {
        let tokens = self.tokens;
        let Some(before) = arrow.checked_sub(1) else {
            return vec![];
        };
        if tokens.ident(before).is_some() {
            return vec![before];
        }
        if !tokens.is_symbol(before, ")") {
            return vec![];
        }
        let mut out = Vec::new();
        for at in (0..before).rev() {
            if tokens.is_symbol(at, "(") {
                out.reverse();
                return out;
            }
            if tokens.ident(at).is_some() {
                out.push(at)
            } else if !tokens.is_symbol(at, ",") {
                break;
            }
        }
        vec![]
    }

    fn lambda_end(&self, arrow: usize) -> usize {
        let tokens = self.tokens;
        let mut depth = 0;
        for at in arrow + 1..tokens.len() {
            match &tokens[at].kind {
                TokenKind::Symbol("(" | "[" | "{") => depth += 1,
                TokenKind::Symbol(")" | "]" | "}") => {
                    if depth == 0 {
                        return start(&tokens[at]);
                    }
                    depth -= 1
                }
                TokenKind::Symbol(",") if depth == 0 => return start(&tokens[at]),
                TokenKind::Ident(_)
                    if depth == 0
                        && at > arrow + 1
                        && tokens[at].loc.line > tokens[at - 1].loc.line
                        && tokens
                            .symbol(at - 1)
                            .is_none_or(|s| matches!(s, ")" | "]" | "}")) =>
                {
                    return start(&tokens[at]);
                }
                _ => {}
            }
        }
        self.source.len()
    }
}

impl Symbols {
    pub fn new(text: &str, source: &Units) -> Self {
        Self::from_tokens(units::tokens(text), source)
    }

    pub fn from_tokens(tokens: Vec<Token>, source: &Units) -> Self {
        let mut out = Self::default();
        out.scan(&tokens, source);
        out.tokens = tokens;
        out
    }

    fn scan(&mut self, tokens: &[Token], source: &Units) {
        let mut scan = Scan {
            tokens,
            source,
            open: Vec::new(),
            bodies: HashSet::new(),
        };
        let whole = source.len();
        let mut i = 0;
        while i < tokens.len() {
            let word = tokens.ident(i);
            match &tokens[i].kind {
                TokenKind::Symbol("=>") => {
                    let scope = end(&tokens[i])..scan.lambda_end(i);
                    for at in scan.lambda_parameters(i) {
                        self.bind(tokens, at, None, scope.clone())
                    }
                }
                TokenKind::Symbol("{") => {
                    let (scope, names) = scan.brace(i);
                    let range = start(&tokens[i])..whole;
                    for (name, ty, place) in names {
                        self.locals.push(Local {
                            name,
                            ty,
                            range: place,
                            scope: range.clone(),
                            declaration: None,
                        })
                    }
                    scan.open.push(Frame { scope, range });
                    i += 1;
                    continue;
                }
                TokenKind::Symbol("}") => {
                    if let Some(mut frame) = scan.open.pop() {
                        frame.range.end = end(&tokens[i]);
                        self.frames.push(frame)
                    }
                    i += 1;
                    continue;
                }
                TokenKind::Ident(_) => {}
                _ => {
                    i += 1;
                    continue;
                }
            }
            if word == Some("catch")
                && tokens.ident(i + 1).is_some()
                && tokens.is_symbol(i + 2, "{")
            {
                self.bind(tokens, i + 1, None, start(&tokens[i + 2])..whole)
            }
            let next = tokens.ident(i + 1).map(str::to_owned);
            let is_top = scan.open.is_empty();
            if is_top && let Some(after) = self.declaration(&mut scan, i, word, next.as_deref()) {
                i = after;
                continue;
            }
            match (word, next) {
                (Some("let" | "var"), Some(_)) if !is_top => {
                    let frame = scan.open.last();
                    let from = frame.map_or(0, |f| f.range.start);
                    self.bind(tokens, i + 1, None, from..whole);
                    if let Some(local) = self.locals.last_mut() {
                        local.declaration =
                            Some((i, frame.is_some_and(|f| f.scope == Scope::Action)))
                    }
                    i += 2;
                    continue;
                }
                (Some("for" | "ForEach"), Some(_)) => self.repeat(&scan, i),
                _ => {}
            }
            i += 1;
        }
        let ends: HashMap<usize, usize> = self
            .frames
            .iter()
            .map(|f| (f.range.start, f.range.end))
            .collect();
        for local in &mut self.locals {
            if let Some(&end) = ends.get(&local.scope.start) {
                local.scope.end = end
            }
        }
        self.frames.append(&mut scan.open);
    }

    fn bind(&mut self, tokens: &[Token], at: usize, ty: Option<String>, scope: Range<usize>) {
        self.locals.push(Local {
            name: tokens.ident(at).unwrap_or_default().to_owned(),
            ty,
            range: name_range(&tokens[at]),
            scope,
            declaration: None,
        })
    }

    fn declaration(
        &mut self,
        scan: &mut Scan<'_>,
        i: usize,
        word: Option<&str>,
        next: Option<&str>,
    ) -> Option<usize> {
        let (tokens, source) = (scan.tokens, scan.source);
        let word = word?;
        if word == "import" {
            if let Some(name) = next {
                if tokens.is_ident(i + 2, "from")
                    && let Some(path) = tokens.string(i + 3)
                {
                    self.aliases.insert(name.into(), path.into());
                    return Some(i + 4);
                }
                self.libraries.insert(name.into());
                return Some(i + 2);
            }
            return tokens.string(i + 1).map(|_| i + 2);
        }
        let name = next?.to_owned();
        let range = name_range(&tokens[i + 1]);
        match word {
            "type" if tokens.is_symbol(i + 2, "{") => {
                let mut fields = Vec::new();
                let mut at = i + 3;
                while at < tokens.len() && !tokens.is_symbol(at, "}") {
                    let field = tokens.ident(at).filter(|_| tokens.is_symbol(at + 1, ":"));
                    let Some(field) = field.map(str::to_owned) else {
                        at += 1;
                        continue;
                    };
                    let (ty, after) = read_type(tokens, at + 2, source);
                    fields.push((field, ty.unwrap_or_else(|| "any".into())));
                    at = after;
                    if tokens.is_symbol(at, ",") {
                        at += 1
                    }
                }
                self.type_ranges.insert(name.clone(), range);
                self.types.insert(name, fields);
                Some((at + 1).min(tokens.len()))
            }
            "enum" if tokens.is_symbol(i + 2, "{") => {
                let mut cases = Vec::new();
                let mut in_payload = false;
                let mut at = i + 3;
                while at < tokens.len() && !tokens.is_symbol(at, "}") {
                    match &tokens[at].kind {
                        TokenKind::Symbol("(") => in_payload = true,
                        TokenKind::Symbol(")" | ",") => in_payload = false,
                        TokenKind::Ident(case) if !in_payload => cases.push(case.clone()),
                        _ => {}
                    }
                    at += 1
                }
                self.enum_ranges.insert(name.clone(), range);
                self.enums.insert(name, cases);
                Some((at + 1).min(tokens.len()))
            }
            "state" | "let" | "var" => {
                let mut at = i + 2;
                let mut ty = None;
                if tokens.is_symbol(at, ":") {
                    (ty, at) = read_type(tokens, at + 1, source);
                }
                let line = tokens[i].loc.line;
                let from = (at..tokens.len())
                    .take_while(|&j| tokens[j].loc.line == line)
                    .find(|&j| tokens.is_ident(j, "from") && j + 1 < tokens.len());
                let call = from.and_then(|from| {
                    let mut parts = Vec::new();
                    let mut k = from + 1;
                    while let Some(part) = tokens.ident(k) {
                        parts.push(part);
                        k += 1;
                        if !tokens.is_symbol(k, ".") {
                            break;
                        }
                        k += 1
                    }
                    (!parts.is_empty()).then(|| parts.join("."))
                });
                self.states.push(State { name, ty, call, range });
                Some(at)
            }
            "func" => {
                let mut list = i + 2;
                if tokens.is_symbol(list, "<") {
                    let mut close = list + 1;
                    while tokens.ident(close).is_some() && tokens.is_symbol(close + 1, ",") {
                        close += 2
                    }
                    if tokens.ident(close).is_some()
                        && tokens.is_symbol(close + 1, ">")
                        && close + 2 < tokens.len()
                    {
                        list = close + 2
                    }
                }
                if !tokens.is_symbol(list, "(") {
                    return None;
                }
                let is_async = i > 0 && tokens.is_ident(i - 1, "async");
                let (found, mut at) = read_parameters(tokens, list, source, false);
                let mut returns = None;
                if tokens.is_symbol(at, "->") {
                    (returns, at) = read_type(tokens, at + 1, source);
                }
                let locals = |from: usize| {
                    found.iter().map(move |(parameter, range)| Local {
                        name: parameter.name.clone(),
                        ty: parameter.ty.clone(),
                        range: range.clone(),
                        scope: from..source.len(),
                        declaration: None,
                    })
                };
                match tokens.symbol(at) {
                    Some("{") => {
                        scan.bodies.insert(at);
                        self.locals.extend(locals(start(&tokens[at])))
                    }
                    Some("=") => self.bodies.push((at, locals(start(&tokens[at])).collect())),
                    _ => {}
                }
                self.functions.push(Function {
                    name,
                    range,
                    parameters: found.into_iter().map(|(p, _)| p).collect(),
                    returns,
                    is_async,
                });
                Some(at)
            }
            "component" => {
                let (found, after) = read_parameters(tokens, i + 2, source, true);
                self.components.push(Component {
                    name,
                    range,
                    parameters: found.into_iter().map(|(p, _)| p).collect(),
                });
                Some(after)
            }
            "on" => {
                let mut parameters = Vec::new();
                if tokens.is_symbol(i + 2, "(") {
                    parameters = (i + 3..tokens.len())
                        .take_while(|&j| !tokens.is_symbol(j, ")"))
                        .filter_map(|j| tokens.ident(j).map(str::to_owned))
                        .collect()
                }
                self.handlers.push(Handler { name, parameters, range });
                Some(i + 2)
            }
            _ => None,
        }
    }

    fn repeat(&mut self, scan: &Scan<'_>, i: usize) {
        let (tokens, whole) = (scan.tokens, scan.source.len());
        let mut at = i + 2;
        let has_index = tokens.is_symbol(at, ",") && tokens.ident(at + 1).is_some();
        if has_index {
            at += 2
        }
        let element = tokens
            .ident(at + 1)
            .filter(|_| tokens.is_ident(at, "in"))
            .and_then(|name| self.states.iter().find(|s| s.name == name)?.ty.as_deref())
            .and_then(|ty| ty.strip_prefix('[')?.strip_suffix(']'))
            .filter(|ty| !ty.contains(':'))
            .map(str::to_owned);
        let mut brace = at;
        let mut key = None;
        while brace < tokens.len() && !tokens.is_symbol(brace, "{") {
            if key.is_none() && brace > at + 1 && scan.starts_key(brace) {
                key = Some(end(&tokens[brace]))
            }
            brace += 1
        }
        let body = tokens.get(brace).map(start);
        for (from, to) in [(key, body.unwrap_or(whole)), (body, whole)] {
            let Some(from) = from else {
                continue;
            };
            self.bind(tokens, i + 1, element.clone(), from..to);
            if has_index {
                self.bind(tokens, i + 3, Some("int".into()), from..to)
            }
        }
    }

    pub fn scope(&self, offset: usize, source: &Units) -> Scope {
        let line = source.line_before(offset);
        let trimmed = trim(&line);
        if ["state ", "let ", "var "]
            .iter()
            .any(|s| trimmed.starts_with(s))
        {
            if line
                .split_once(" from ")
                .is_some_and(|(_, s)| !s.contains('('))
            {
                return Scope::Source;
            }
            let is_type =
                |c: char| c.is_alphanumeric() || matches!(c, '_' | ':' | ' ' | '[' | ']' | '?');
            if !line.contains('=')
                && line
                    .rfind(':')
                    .is_some_and(|at| line[at..].chars().all(is_type))
            {
                return Scope::TypeAnnotation;
            }
        }
        if ["func ", "async func ", "component "]
            .iter()
            .any(|s| trimmed.starts_with(s))
        {
            let tokens = units::partial(&line);
            let binding = binding_start(&tokens);
            let has = |symbols: &[&str]| {
                (binding..tokens.len())
                    .any(|i| tokens.symbol(i).is_some_and(|s| symbols.contains(&s)))
            };
            if has(&[":", "->"]) && !has(&["=", "{"]) {
                return Scope::TypeAnnotation;
            }
        }
        let mut deepest: Option<&Frame> = None;
        for frame in &self.frames {
            if frame.range.start < offset
                && offset <= frame.range.end
                && deepest.is_none_or(|d| frame.range.len() <= d.range.len())
            {
                deepest = Some(frame)
            }
        }
        let Some(frame) = deepest else {
            return Scope::TopLevel;
        };
        if frame.scope == Scope::TypeBody
            && line.rfind(':').is_some_and(|at| !line[at..].contains(','))
        {
            return Scope::TypeAnnotation;
        }
        frame.scope
    }

    pub fn is_after_await(&self, location: usize, dotted: bool, source: &Units) -> bool {
        let mut anchor = location;
        if dotted {
            let dot = location - 1;
            let chain = source.chain_before(dot);
            if !chain.is_empty() {
                anchor = dot - length(&chain.join("."))
            }
        }
        let tokens = &self.tokens[..];
        let Some(mut i) = tokens.iter().rposition(|t| end(t) <= anchor) else {
            return false;
        };
        if tokens.is_symbol(i, ")") {
            let mut depth = 1;
            while i > 0 && depth > 0 {
                i -= 1;
                match tokens.symbol(i) {
                    Some(")") => depth += 1,
                    Some("(") => depth -= 1,
                    _ => {}
                }
            }
            if depth != 0 || i == 0 {
                return false;
            }
            i -= 1
        }
        tokens.is_ident(i, "await")
    }

    pub fn locals_at(&self, offset: usize) -> Vec<&Local> {
        let mut out: Vec<&Local> = self.parameters_at(offset).iter().collect();
        out.extend(self.locals.iter().filter(|l| {
            l.scope.start <= offset && offset <= l.scope.end && l.range.start <= offset
        }));
        out
    }

    fn parameters_at(&self, offset: usize) -> &[Local] {
        let body = self
            .bodies
            .iter()
            .rfind(|(at, _)| start(&self.tokens[*at]) <= offset);
        let Some((at, parameters)) = body.filter(|(_, p)| !p.is_empty()) else {
            return &[];
        };
        let mut probe = self.probe.borrow_mut();
        let Probe { parser, places } = probe.get_or_insert_with(|| self.new_probe());
        parser.seek(*at + 1);
        let is_inside = if parser.expr().is_ok() {
            offset <= places[parser.place() - 1].1
        } else {
            let place = parser.place();
            place + 1 == places.len() || offset <= places[place].0
        };
        if is_inside { parameters } else { &[] }
    }

    fn new_probe(&self) -> Probe {
        let mut tokens = self.tokens.clone();
        if let Some(last) = tokens.last().filter(|t| t.kind != TokenKind::Eof) {
            let mut eof = last.clone();
            eof.kind = TokenKind::Eof;
            eof.loc.offset = last.end;
            tokens.push(eof)
        }
        Probe {
            places: tokens.iter().map(|t| (start(t), end(t))).collect(),
            parser: Parser::new(tokens, false).knowing(
                self.libraries.clone(),
                self.aliases.keys().cloned().collect(),
                self.enums.keys().cloned().collect(),
            ),
        }
    }

    pub(super) fn token_at(tokens: &mut Cow<'_, [Token]>, offset: usize) -> Option<usize> {
        let mut at = tokens.partition_point(|t| end(t) <= offset);
        if let Some(text) = tokens.string(at)
            && let Some(i) = tokens[at]
                .interpolations
                .iter()
                .rposition(|l| l.offset as usize <= offset)
        {
            let part = text.split('\u{1}').nth(i + 1)?;
            let expression = part.split('\u{2}').next().unwrap_or_default();
            let base = tokens[at].interpolations[i].offset;
            let inner = crate::Lexer::new(expression, base, 1).tokens_before_error();
            at = inner.partition_point(|t| end(t) <= offset);
            *tokens = inner.into()
        }
        Some(at)
    }

    fn called_function(&self, offset: usize) -> Option<&str> {
        let mut tokens = Cow::Borrowed(self.tokens.as_slice());
        let at = Self::token_at(&mut tokens, offset)?;
        if !tokens.is_symbol(at + 1, "(") {
            return None;
        }
        let name = tokens.ident(at)?;
        self.functions
            .iter()
            .find(|f| equal(&f.name, name))
            .map(|f| f.name.as_str())
    }

    fn visible(&self, local: &Local, offset: usize, call: bool) -> bool {
        use crate::syntax::{Expr, Stmt, View};
        let Some((at, is_action)) = local.declaration.filter(|_| offset >= local.range.end) else {
            return !call || local.ty.as_deref() == Some("fn");
        };
        let mut probe = self.probe.borrow_mut();
        let Probe { parser, places } = probe.get_or_insert_with(|| self.new_probe());
        parser.seek(at);
        let closure = if is_action {
            match parser.statement() {
                Ok(Stmt::Timer { .. })
                    if self.frames.iter().any(|f| {
                        local.range.start < f.range.start
                            && f.range.start < offset
                            && offset < f.range.end
                    }) =>
                {
                    return !call;
                }
                Ok(Stmt::Local { value, .. }) => matches!(value, Expr::Lambda(..)),
                _ => false,
            }
        } else {
            matches!(parser.view(), Ok(View::Local(_, Expr::Lambda(..), ..)))
        };
        offset >= places[parser.place()].0 && (!call || closure)
    }

    pub fn documented_local(&self, name: &str, offset: usize) -> Option<&Local> {
        let call = self.called_function(offset).is_some_and(|f| equal(f, name));
        self.locals_at(offset)
            .into_iter()
            .rfind(|local| equal(&local.name, name) && self.visible(local, offset, call))
    }

    pub(super) fn completion_locals(&self, offset: usize) -> Vec<&Local> {
        let mut locals = self.locals_at(offset);
        if locals.is_empty() {
            return locals;
        }
        let latest = locals.iter().rev().find_map(|local| local.declaration);
        let call = self.called_function(offset);
        locals.retain(|local| {
            let initializer = latest.is_some() && local.declaration == latest;
            let called = call.is_some_and(|name| equal(name, &local.name));
            !initializer && !called || self.visible(local, offset, called)
        });
        locals
    }

    pub fn has_value(&self, name: &str, offset: usize) -> bool {
        self.states.iter().any(|s| s.name == name)
            || self.locals_at(offset).iter().any(|l| l.name == name)
    }

    pub fn variable_type(&self, name: &str, offset: usize) -> Option<&str> {
        if let Some(local) = self.locals_at(offset).iter().rfind(|l| l.name == name) {
            return local.ty.as_deref();
        }
        self.states.iter().find(|s| s.name == name)?.ty.as_deref()
    }

    pub fn record_fields(&self, ty: &str) -> Option<&[(String, String)]> {
        let name = ty.strip_suffix('?').unwrap_or(ty);
        self.types.get(name).map(Vec::as_slice)
    }

    pub fn expected_enum(&self, dot: usize, source: &Units) -> Option<&str> {
        let line = source.line_before(dot);
        let trimmed = trim(&line);
        let known = |name: &str| self.enums.get_key_value(name).map(|(k, _)| k.as_str());
        if !is_comparison(dot, source)
            && ["state ", "let ", "var "]
                .iter()
                .any(|s| trimmed.starts_with(s))
            && let (Some(colon), Some(equal)) = (trimmed.find(':'), trimmed.find('='))
            && colon < equal
            && let Some(found) = known(trim(&trimmed[colon + 1..equal]).trim_matches('?'))
        {
            return Some(found);
        }
        let left = |target: &str| {
            let left = trim(target);
            let head = left.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
            if head.ends_with('.') {
                return None;
            }
            let ty = self.variable_type(&left[head.len()..], dot)?;
            known(ty.strip_suffix('?').unwrap_or(ty))
        };
        if let Some(target) = trimmed.strip_suffix('=')
            && target
                .chars()
                .last()
                .is_some_and(|c| !"=!<>+-*/".contains(c))
            && let Some(found) = left(target)
        {
            return Some(found);
        }
        ["==", "!="]
            .iter()
            .filter_map(|op| trimmed.strip_suffix(op))
            .find_map(left)
    }

    pub fn state_entry(state: &State) -> Entry {
        let mut signature = format!("state {}", state.name);
        if let Some(ty) = &state.ty {
            signature.push_str(&format!(": {ty}"))
        }
        if let Some(call) = &state.call {
            signature.push_str(&format!(" from {call}(...)"))
        }
        let summary = match (&state.call, &state.ty) {
            (Some(call), _) => format!("State slot fed by {call}."),
            (None, Some(ty)) => format!("State slot of type {ty}."),
            _ => "Document state slot.".into(),
        };
        Entry {
            returns: state.ty.clone(),
            insert: Some(state.name.clone()),
            ..Entry::own(&state.name, "state", signature, summary)
        }
    }

    pub fn local_entry(local: &Local) -> Entry {
        let (signature, summary) = match &local.ty {
            Some(ty) => (
                format!("let {}: {ty}", local.name),
                format!("Local value of type {ty}."),
            ),
            None => (
                format!("let {}", local.name),
                "Local variable or parameter in scope.".into(),
            ),
        };
        Entry {
            declaration: Some(local.range.clone()),
            returns: local.ty.clone(),
            insert: Some(local.name.clone()),
            ..Entry::own(&local.name, "state", signature, summary)
        }
    }

    pub fn function_entry(function: &Function) -> Entry {
        let name = &function.name;
        let mut signature = format!(
            "{}func {name}({})",
            if function.is_async { "async " } else { "" },
            Parameter::labels(&function.parameters)
        );
        if let Some(ty) = &function.returns {
            signature.push_str(&format!(" -> {ty}"))
        }
        let kind = if function.is_async { "async" } else { "pure" };
        Entry {
            declaration: Some(function.range.clone()),
            parameters: function.parameters.clone(),
            returns: function.returns.clone(),
            insert: Some(Parameter::call(name, &function.parameters)),
            ..Entry::own(name, kind, signature, "Document helper function.".into())
        }
    }

    pub fn component_entry(component: &Component) -> Entry {
        let name = &component.name;
        let signature = format!("{name}({})", Parameter::labels(&component.parameters));
        Entry {
            declaration: Some(component.range.clone()),
            parameters: component.parameters.clone(),
            insert: Some(Parameter::call(name, &component.parameters)),
            ..Entry::own(name, "component", signature, "Document component.".into())
        }
    }

    pub fn handler_entry(handler: &Handler) -> Entry {
        let signature = format!("on {}({})", handler.name, handler.parameters.join(", "));
        Entry {
            parameters: handler
                .parameters
                .iter()
                .map(|p| Parameter::new(p))
                .collect(),
            ..Entry::own(
                &handler.name,
                "action",
                signature,
                "Document event handler.".into(),
            )
        }
    }

    pub fn type_entry(&self, name: &str) -> Option<Entry> {
        self.type_doc(name).map(|(entry, _)| entry)
    }

    fn type_doc(&self, name: &str) -> Option<(Entry, String)> {
        let fields = named(&self.types, name)?;
        let list = fields
            .iter()
            .map(|(name, ty)| format!("{name}: {ty}"))
            .collect::<Vec<_>>()
            .join(", ");
        let count = fields.len();
        let summary = format!(
            "Document record type with {count} field{}.",
            if count == 1 { "" } else { "s" }
        );
        let shape = format!("{{ {list} }}");
        Some((Entry {
            insert: Some(name.into()),
            ..Entry::own(name, "type", format!("type {name} {shape}"), summary)
        }, shape))
    }

    pub fn enum_entry(&self, name: &str) -> Option<Entry> {
        self.enum_doc(name).map(|(entry, _)| entry)
    }

    fn enum_doc(&self, name: &str) -> Option<(Entry, String)> {
        let cases = named(&self.enums, name)?.join(", ");
        let signature = format!("enum {name} {{ {cases} }}");
        let summary = format!("Document enum with cases: {cases}.");
        Some((Entry {
            insert: Some(name.into()),
            ..Entry::own(name, "type", signature, summary)
        }, cases))
    }

    pub fn document_entries(&self) -> impl Iterator<Item = (Entry, Option<String>)> {
        let components = self.components.iter().map(|c| (Self::component_entry(c), None));
        let functions = self.functions.iter().map(|f| (Self::function_entry(f), None));
        let states = self.states.iter().map(|s| {
            (Entry { declaration: Some(s.range.clone()), ..Self::state_entry(s) }, None)
        });
        let types = self.type_ranges.iter().filter_map(|(name, range)| {
            let (entry, shape) = self.type_doc(name)?;
            Some((Entry { declaration: Some(range.clone()), ..entry }, Some(shape)))
        });
        let enums = self.enum_ranges.iter().filter_map(|(name, range)| {
            let (entry, shape) = self.enum_doc(name)?;
            Some((Entry { declaration: Some(range.clone()), ..entry }, Some(shape)))
        });
        let handlers = self.handlers.iter().map(|h| {
            (Entry { declaration: Some(h.range.clone()), ..Self::handler_entry(h) }, None)
        });
        components.chain(functions).chain(states).chain(types).chain(enums).chain(handlers)
    }
}

pub fn is_comparison(dot: usize, source: &Units) -> bool {
    let line = source.line_before(dot);
    let line = trim(&line);
    line.ends_with("==") || line.ends_with("!=")
}

fn binding_start(tokens: &[Token]) -> usize {
    if let Some(at) = (0..tokens.len())
        .rev()
        .find(|&i| matches!(tokens.ident(i), Some("let" | "var")))
    {
        return at;
    }
    let mut parameter = 0;
    let mut depth = 0;
    for i in 0..tokens.len() {
        match tokens.symbol(i) {
            Some("{") if depth == 0 => return i,
            Some("(" | "[" | "{") => depth += 1,
            Some(")" | "]" | "}") => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            Some(",") if depth == 1 => parameter = i,
            _ => {}
        }
    }
    parameter
}
