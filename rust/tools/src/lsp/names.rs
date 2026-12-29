use loom_compiler::{Lexer, Token, TokenKind, features};
use loom_strings::canonical;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Component,
    Function,
    State,
    Constant,
    Type,
    TypeParameter,
    Enum,
    Resource,
    Handler,
    Parameter,
    Local,
    Import,
}

impl Kind {
    pub fn symbol(self) -> i64 {
        match self {
            Self::Component => 5,
            Self::Function => 12,
            Self::State | Self::Parameter | Self::Local => 13,
            Self::Constant => 14,
            Self::Type => 23,
            Self::TypeParameter => 26,
            Self::Enum => 10,
            Self::Resource => 19,
            Self::Handler => 24,
            Self::Import => 2,
        }
    }
    fn keyword(word: &str) -> Option<Self> {
        Some(match word {
            "component" => Self::Component,
            "func" => Self::Function,
            "state" | "var" => Self::State,
            "let" => Self::Constant,
            "type" => Self::Type,
            "enum" => Self::Enum,
            "shader" | "voxels" | "pixels" | "tilemap" | "spritesheet" => Self::Resource,
            "on" => Self::Handler,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub kind: Kind,
    pub range: Range<usize>,
    pub extent: Range<usize>,
    pub depth: usize,
    scope: Range<usize>,
    is_closure: bool,
}
pub struct Import {
    pub path: String,
    pub alias: Option<String>,
    pub range: Range<usize>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Qualification {
    Bare,
    Event,
    Field,
    Call,
    ViewOrType,
}
pub struct Reference {
    pub name: String,
    pub range: Range<usize>,
    pub owner: Option<String>,
    pub(super) qualification: Qualification,
    next: Option<&'static str>,
    type_annotation: bool,
}
#[derive(Default)]
pub struct Names {
    pub declarations: Vec<Declaration>,
    pub imports: Vec<Import>,
    pub references: Vec<Reference>,
    indices: HashMap<String, Vec<usize>>,
}
struct Piece {
    kind: TokenKind,
    range: Range<usize>,
    line: u32,
    raw: bool,
}
impl Piece {
    fn bracket(symbol: &'static str, offset: usize, line: u32) -> Self {
        Self {
            kind: TokenKind::Symbol(symbol),
            range: offset..offset,
            line,
            raw: false,
        }
    }
}

fn append(pieces: &mut Vec<Piece>, tokens: Vec<Token>, depth: usize) {
    for token in tokens {
        if matches!(token.kind, TokenKind::Eof) {
            continue;
        }
        let range = token.loc.offset as usize..token.end.max(token.loc.offset) as usize;
        if let TokenKind::String(s) = &token.kind
            && !token.interpolations.is_empty()
            && depth < 8
        {
            for (part, start) in s.split('\u{1}').skip(1).zip(token.interpolations) {
                let part = part.split('\u{2}').next().unwrap_or("");
                let tokens = Lexer::new(part, start.offset, start.line).tokens_before_error();
                pieces.push(Piece::bracket("(", start.offset as usize, start.line));
                append(pieces, tokens, depth + 1);
                pieces.push(Piece::bracket(")", range.end, start.line));
            }
        } else {
            pieces.push(Piece {
                kind: token.kind,
                range,
                line: token.loc.line,
                raw: token.content_line != 0,
            })
        }
    }
}
struct Scan {
    pieces: Vec<Piece>,
    partners: Vec<Option<usize>>,
    depth: Vec<usize>,
    ends: Vec<usize>,
    blocks: Vec<(usize, usize)>,
    declared: HashSet<usize>,
    grammar: HashSet<usize>,
    type_annotations: HashSet<usize>,
    components: HashSet<String>,
    libraries: HashSet<String>,
    fields: Vec<Range<usize>>,
    names: Names,
}

impl Scan {
    fn new(source: &str) -> Self {
        let mut pieces = Vec::new();
        append(&mut pieces, super::units::valid(source), 0);
        let end = source.encode_utf16().count();
        pieces.push(Piece {
            kind: TokenKind::Eof,
            range: end..end,
            line: u32::MAX,
            raw: false,
        });
        let n = pieces.len();
        Self {
            pieces,
            partners: vec![None; n],
            depth: vec![0; n],
            ends: vec![n - 1; n],
            blocks: vec![],
            declared: HashSet::new(),
            grammar: HashSet::new(),
            type_annotations: HashSet::new(),
            components: HashSet::new(),
            libraries: HashSet::new(),
            fields: vec![],
            names: Names::default(),
        }
    }
    fn word(&self, i: usize) -> Option<&str> {
        match &self.pieces.get(i)?.kind {
            TokenKind::Ident(w) => Some(w),
            _ => None,
        }
    }
    fn symbol(&self, i: usize) -> Option<&'static str> {
        match self.pieces.get(i)?.kind {
            TokenKind::Symbol(s) => Some(s),
            _ => None,
        }
    }
    fn string(&self, i: usize) -> Option<&str> {
        match &self.pieces.get(i)?.kind {
            TokenKind::String(s) => Some(s),
            _ => None,
        }
    }
    fn pair(&mut self) {
        let mut stack = Vec::new();
        for i in 0..self.pieces.len() {
            let sym = self.symbol(i);
            let opener = match sym {
                Some(")") => Some("("),
                Some("]") => Some("["),
                Some("}") => Some("{"),
                _ => None,
            };
            while opener.is_some()
                && let Some(&j) = stack.last()
            {
                let is_opener = self.symbol(j) == opener;
                if !is_opener && self.symbol(j) == Some("{") {
                    break;
                }
                stack.pop();
                if is_opener {
                    self.partners[j] = Some(i);
                    self.partners[i] = Some(j);
                    break;
                }
            }
            self.depth[i] = stack.len();
            if matches!(sym, Some("(" | "[" | "{")) {
                stack.push(i)
            }
        }
        let last = self.pieces.len() - 1;
        let mut stops = vec![(last, last)];
        for i in (0..=last).rev() {
            let d = self.depth[i];
            let close = (i + 1).min(last);
            stops.resize(d + 1, (close, close));
            let (statement, expression) = &mut stops[d];
            let symbol = self.symbol(i);
            self.ends[i] = match symbol {
                Some("=>" | "=") => *expression,
                _ => *statement,
            };
            let next_word = i > 0
                && self.word(i).is_some()
                && matches!(self.symbol(i - 1), None | Some(")" | "]" | "}"));
            if matches!(symbol, Some("," | ";"))
                || next_word && self.pieces[i].line > self.pieces[i - 1].line
            {
                *statement = i;
                *expression = i
            } else if next_word && !self.is_awaited(i) {
                *expression = i
            }
        }
    }
    fn close(&self, i: usize) -> usize {
        self.partners[i].unwrap_or(self.pieces.len() - 1)
    }
    fn scope(&self, first: usize, last: usize) -> Range<usize> {
        let start = self.pieces[first].range.start;
        start
            ..start.max(
                self.pieces[last.max(first).min(self.pieces.len() - 1)]
                    .range
                    .end,
            )
    }
    fn declare(&mut self, i: usize, kind: Kind, extent: Range<usize>, scope: Option<Range<usize>>) {
        let Some(word) = self.word(i) else { return };
        let name = word.to_owned();
        let range = self.pieces[i].range.clone();
        if self.names.declarations.len() >= 20000 || !self.declared.insert(range.start) {
            return;
        }
        let depth = if scope.is_some() {
            self.depth[i].max(1)
        } else {
            self.depth[i]
        };
        let scope = scope.unwrap_or_else(|| {
            if depth > 0
                && let Some(&(a, b)) = self.blocks.last()
            {
                self.scope(a, b)
            } else {
                0..self.pieces.last().unwrap().range.end + 1
            }
        });
        let is_closure = matches!(kind, Kind::Local | Kind::Parameter) && self.is_closure(i);
        self.names.declarations.push(Declaration {
            name,
            kind,
            range,
            extent,
            depth,
            scope,
            is_closure,
        });
    }
    fn is_closure(&self, i: usize) -> bool {
        match self.symbol(i + 1) {
            Some(":") => self.word(i + 2) == Some("fn"),
            Some("=") => {
                let last = match self.symbol(i + 2) {
                    Some("(") => self.close(i + 2),
                    _ => i + 2,
                };
                self.symbol(last + 1) == Some("=>")
            }
            _ => false,
        }
    }
    fn after(&self, first: usize, limit: usize) -> usize {
        (first..limit)
            .find(|&i| {
                let is_behind = i > first
                    && matches!(self.symbol(i - 1), None | Some(")" | "]" | "}"))
                    && !self.is_awaited(i);
                self.depth[i] == self.depth[first]
                    && match self.symbol(i) {
                        Some("{") => is_behind || self.symbol(i + 1) != Some("..."),
                        Some("(") => is_behind && !self.goes_on(i),
                        None | Some("!") => is_behind,
                        _ => false,
                    }
            })
            .unwrap_or(limit)
    }
    fn goes_on(&self, open: usize) -> bool {
        let (last, open) = (&self.pieces[open - 1], &self.pieces[open]);
        if open.range.is_empty() {
            matches!(last.kind, TokenKind::Symbol(")")) && open.range.start < last.range.end
        } else {
            matches!(last.kind, TokenKind::Ident(_))
        }
    }
    fn is_awaited(&self, i: usize) -> bool {
        self.word(self.partners[i - 1].unwrap_or(i).wrapping_sub(1)) == Some("await")
    }
    fn loop_end(&self, close: usize) -> usize {
        let mut last = close;
        let mut at = close + 1;
        while self.symbol(at) == Some(".")
            && let Some(name) = self.word(at + 1)
        {
            at += 2;
            for open in ["(", "{"] {
                if self.symbol(at) == Some(open) {
                    at = self.close(at) + 1
                }
            }
            if name == "rowHeight" {
                last = at - 1
            }
        }
        last
    }
    fn block_head(&self, open: usize) -> Option<usize> {
        let head = open.checked_sub(1)?;
        match self.symbol(head) {
            Some(")") => self.partners[head]?.checked_sub(1),
            _ => Some(head),
        }
    }
    fn fills_slot(&self) -> bool {
        let head = self
            .blocks
            .last()
            .and_then(|&(open, _)| self.block_head(open));
        head.is_some_and(|i| {
            self.word(i).is_some_and(|name| {
                self.components.contains(name)
                    || name.starts_with(char::is_uppercase)
                        && features::find(features::Kind::View, name).is_none()
            }) && !matches!(self.word(i.wrapping_sub(1)), Some("component" | "slot"))
        })
    }
    fn calls_library(&self, i: usize, word: &str) -> bool {
        if !self.libraries.contains(word) {
            return false;
        }
        let mut last = i;
        while self.symbol(last + 1) == Some(".") && self.word(last + 2).is_some() {
            last += 2
        }
        last > i && self.symbol(last + 1) == Some("(")
    }
    fn action_block(&self, open: usize, aliases: &HashSet<String>) -> bool {
        let Some(head) = self.block_head(open) else {
            return false;
        };
        if matches!(self.symbol(head), Some("(" | "," | ":")) {
            return self.symbol(open + 1) != Some("...");
        }
        if self.symbol(head.wrapping_sub(1)) == Some(".") {
            return self.word(head) != Some("mask")
                && self
                    .word(head.wrapping_sub(2))
                    .is_none_or(|owner| !aliases.contains(canonical(owner).as_ref()));
        }
        if self.word(head) != Some("Button") || self.symbol(head + 1) != Some("(") {
            return false;
        }
        let mut arg = head + 2;
        while arg < open - 1 {
            if self.word(arg).is_none() || self.symbol(arg + 1) != Some(":") {
                return true;
            }
            arg += 2;
            while arg < open - 1 && self.symbol(arg) != Some(",") {
                arg = arg.max(self.partners[arg].unwrap_or(arg)) + 1;
            }
            arg += 1;
        }
        false
    }
    fn event_statement(&self, i: usize) -> bool {
        let Some(&(open, _)) = self.blocks.last() else {
            return false;
        };
        self.depth[i] == self.depth[open] + 1
            && self.symbol(i + 1) == Some("(")
            && matches!(self.symbol(i + 3), Some("," | ")"))
            && matches!(self.symbol(i - 1), None | Some("{" | "}" | ")" | "]"))
            && !matches!(self.word(i - 1), Some("if" | "in" | "await"))
            && (self.word(i - 1) != Some("return")
                || self.pieces[i - 1].line != self.pieces[i].line)
    }
    fn event(&self, i: usize) -> Option<Reference> {
        let name = self.string(i).filter(|name| !name.is_empty())?;
        let literal = &self.pieces[i];
        let range = if literal.raw {
            let end = literal.range.end - 3;
            end - name.encode_utf16().count()..end
        } else {
            literal.range.start + 1..literal.range.end - 1
        };
        Some(Reference {
            name: name.into(),
            range,
            owner: None,
            qualification: Qualification::Event,
            type_annotation: false,
            next: None,
        })
    }
    fn row(&self, mut i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        while self.word(i).is_some_and(|w| w != "in") && out.len() < 64 {
            out.push(i);
            if self.symbol(i + 1) != Some(",") {
                break;
            }
            i += 2;
        }
        out
    }
    fn arguments(&self, open: usize) -> Vec<usize> {
        let end = self.close(open);
        let mut out = Vec::new();
        let mut i = open + 1;
        while i < end && out.len() < 64 {
            if self.word(i).is_some() && (i == open + 1 || self.symbol(i - 1) == Some(",")) {
                out.push(i)
            }
            i = i.max(self.partners[i].unwrap_or(i)) + 1;
        }
        out
    }
    fn type_annotation(&mut self, first: usize) -> usize {
        let last = if self.symbol(first) == Some("[") {
            let Some(close) = self.partners[first] else {
                return first;
            };
            close
        } else if self.word(first).is_some() {
            if self.symbol(first + 1) == Some(".") && self.word(first + 2).is_some() {
                first + 2
            } else {
                first
            }
        } else {
            return first;
        };
        if self.symbol(last + 1) == Some("(") {
            return first;
        }
        for i in first..=last {
            if self.word(i).is_some() {
                self.type_annotations.insert(i);
            }
        }
        last + 1 + usize::from(self.symbol(last + 1) == Some("?"))
    }
    fn scoped(&mut self, indices: Vec<usize>, kind: Kind, start: usize, last: usize) {
        let scope = self.scope(start, last);
        for i in indices {
            self.declare(i, kind, self.pieces[i].range.clone(), Some(scope.clone()))
        }
    }
    fn qualification(&self, i: usize) -> Qualification {
        match self.symbol(i + 1) {
            Some(".") if self.word(i + 2).is_some() => {}
            Some("?.") if self.word(i + 2).is_some() => return Qualification::Field,
            _ => return Qualification::Bare,
        }
        if self.symbol(i + 3) == Some("(") {
            return Qualification::Call;
        }
        let first = if self.symbol(i + 3) == Some("]") {
            self.partners[i + 3].unwrap_or(i)
        } else {
            i
        };
        let annotation = match self.symbol(first.wrapping_sub(1)) {
            Some("->") => true,
            Some(":") if first >= 2 => self.declared.contains(&self.pieces[first - 2].range.start),
            _ => false,
        };
        let view = match self.symbol(i.wrapping_sub(1)) {
            Some("{" | "}" | ")" | "]") => true,
            None if i > 0 => {
                self.word(i - 1).is_none() || self.symbol(i.wrapping_sub(2)) == Some(".")
            }
            _ => false,
        };
        if annotation || view {
            Qualification::ViewOrType
        } else {
            Qualification::Field
        }
    }
    fn pure_calls(&self, source: &str) -> HashSet<usize> {
        let mut calls = HashSet::new();
        if (1..self.pieces.len()).any(|i| {
            matches!(self.word(i), Some("emit" | "send")) && self.word(i - 1) == Some("func")
        }) && let Ok(file) = loom_compiler::parse(source)
        {
            let functions: HashSet<_> = file.functions.iter().map(|f| &f.name).collect();
            for f in &file.functions {
                if let loom_compiler::syntax::Expr::Call(name, _, loc) = f.body.as_ref()
                    && functions.contains(name)
                {
                    calls.insert(loc.offset as usize);
                }
            }
        }
        calls
    }
    fn run(mut self, source: &str) -> Names {
        self.pair();
        let pure_calls = self.pure_calls(source);
        let mut bodies = HashSet::new();
        let mut aliases = HashSet::new();
        let mut action_end = 0;
        self.components = (1..self.pieces.len())
            .filter(|&i| self.word(i - 1) == Some("component"))
            .filter_map(|i| self.word(i).map(str::to_owned))
            .collect();
        for i in 0..self.pieces.len() {
            while self.blocks.last().is_some_and(|b| b.1 < i) {
                self.blocks.pop();
            }
            if self.symbol(i) == Some("{") {
                let close = self.close(i);
                if i >= action_end && (bodies.contains(&i) || self.action_block(i, &aliases)) {
                    action_end = close;
                }
                self.blocks.push((i, close));
                let found = self.row(i + 1);
                let at = found.last().unwrap_or(&i) + 1;
                if self.word(at) == Some("in") && self.depth[at] == self.depth[i] + 1 {
                    self.scoped(found, Kind::Parameter, i, close)
                }
                continue;
            }
            if i > 0 && self.symbol(i) == Some("=>") {
                let open = self.partners[i - 1].filter(|_| self.symbol(i - 1) == Some(")"));
                let found = open.map_or_else(|| vec![i - 1], |j| self.arguments(j));
                self.scoped(
                    found,
                    Kind::Parameter,
                    open.unwrap_or(i - 1),
                    self.ends[i].saturating_sub(1),
                );
                continue;
            }
            if let Some(s) = self.symbol(i.wrapping_sub(1))
                && !matches!(s, "{" | "}" | ")" | "]")
                && (matches!(s, "." | "?.") || self.pieces[i - 1].line == self.pieces[i].line)
            {
                continue;
            }
            if self.word(i.wrapping_sub(1)) == Some("in") && self.grammar.contains(&(i - 1)) {
                continue;
            }
            match self.word(i) {
                Some("import") if self.symbol(i.wrapping_sub(1)) != Some("(") => {
                    let j = if self.string(i + 1).is_some() {
                        i + 1
                    } else if self.word(i + 1).is_some()
                        && self.word(i + 2) == Some("from")
                        && self.string(i + 3).is_some()
                    {
                        i + 3
                    } else {
                        self.grammar.insert(i + 1);
                        self.libraries.extend(self.word(i + 1).map(str::to_owned));
                        continue;
                    };
                    self.grammar.extend(i..j);
                    self.names.imports.push(Import {
                        path: self.string(j).unwrap().into(),
                        alias: (j != i + 1).then(|| self.word(i + 1).unwrap().into()),
                        range: self.pieces[j].range.clone(),
                    });
                    if j != i + 1 {
                        aliases.insert(canonical(self.word(i + 1).unwrap()).into_owned());
                        self.declare(
                            i + 1,
                            Kind::Import,
                            self.pieces[i].range.start..self.pieces[j].range.end,
                            None,
                        )
                    }
                }
                Some("emit" | "send")
                    if i < action_end
                        && self.event_statement(i)
                        && !pure_calls.contains(&self.pieces[i].range.start) =>
                {
                    self.grammar.insert(i);
                }
                Some("title") if self.depth[i] == 0 && self.string(i + 1).is_some() => {
                    self.grammar.insert(i);
                }
                Some("meta" | "from") if self.depth[i] == 0 && self.word(i + 1).is_some() => {
                    self.grammar.extend([i, i + 1]);
                }
                Some("for" | "ForEach") => {
                    let found = self.row(i + 1);
                    let at = found.last().unwrap_or(&i) + 1;
                    if self.word(at) == Some("in")
                        && let [item, index @ ..] = found.as_slice()
                    {
                        self.grammar.extend([i, at]);
                        let last = self.pieces.len() - 1;
                        let start = self.after(at + 1, last);
                        let mut open = start;
                        if matches!(self.word(start), Some("key" | "id")) {
                            open = self.after(start + 1, last)
                        }
                        if self.symbol(open) != Some("{") {
                            continue;
                        }
                        self.grammar.insert(start);
                        let close = self.close(open);
                        self.scoped(vec![*item], Kind::Local, start, self.loop_end(close));
                        self.scoped(index.to_vec(), Kind::Local, start, close)
                    }
                }
                Some("catch") if self.word(i + 1).is_some() && self.symbol(i + 2) == Some("{") => {
                    self.scoped(vec![i + 1], Kind::Local, i, self.close(i + 2))
                }
                Some("slot") if self.word(i + 1).is_some() => {
                    self.grammar.extend([i, i + 1]);
                    if self.symbol(i + 2) != Some("(") || !self.fills_slot() {
                        continue;
                    }
                    let next = self.close(i + 2) + 1;
                    if self.symbol(next) == Some("{") {
                        self.scoped(self.arguments(i + 2), Kind::Parameter, i, self.close(next))
                    }
                }
                Some(w) if self.word(i + 1).is_some() => {
                    let Some(kind) = Kind::keyword(w) else {
                        continue;
                    };
                    let nests = matches!(
                        kind,
                        Kind::State | Kind::Constant | Kind::Component | Kind::Function
                    );
                    if self.depth[i] > 0 && !nests {
                        continue;
                    }
                    let mut parameters = Vec::new();
                    let mut generics = Vec::new();
                    let last = match kind {
                        Kind::Component | Kind::Function | Kind::Handler => {
                            let mut at = i + 2;
                            let limit = (self.pieces.len() - 1).min(i + 1024);
                            if self.symbol(at) == Some("<") {
                                if kind == Kind::Function {
                                    let found = self.row(at + 1);
                                    if let Some(&end) = found.last()
                                        && self.symbol(end + 1) == Some(">")
                                        && self.symbol(end + 2) == Some("(")
                                    {
                                        generics = found;
                                    }
                                }
                                while at < limit && self.symbol(at) != Some("(") {
                                    at += 1
                                }
                            }
                            if self.symbol(at) == Some("(") {
                                parameters = self.arguments(at);
                                at = self.close(at) + 1
                            }
                            if kind == Kind::Function && self.symbol(at) == Some("->") {
                                at = self.type_annotation(at + 1);
                            }
                            if kind == Kind::Handler && self.symbol(at) != Some("{") {
                                continue;
                            }
                            while at < limit
                                && !matches!(self.symbol(at), Some("{" | "="))
                                && self.pieces[at].line == self.pieces[at - 1].line
                            {
                                at += 1
                            }
                            match self.symbol(at) {
                                Some("{") => {
                                    if kind != Kind::Component {
                                        bodies.insert(at);
                                    }
                                    self.close(at)
                                }
                                Some("=") => self.ends[at].saturating_sub(1),
                                _ => at.saturating_sub(1).max(i + 1),
                            }
                        }
                        Kind::Type | Kind::Enum => {
                            if self.symbol(i + 2) != Some("{") {
                                continue;
                            }
                            let last = self.close(i + 2);
                            self.fields.push(i + 2..last + 1);
                            last
                        }
                        _ => self.ends[i + 1].saturating_sub(1).max(i + 1),
                    };
                    self.grammar.insert(i);
                    let start = self.pieces[i].range.start;
                    let nested =
                        self.depth[i] > 0 && !matches!(kind, Kind::Component | Kind::Function);
                    let scope = nested.then(|| {
                        let end = self.blocks.last().map_or(self.pieces.len() - 1, |b| b.1);
                        let next = self.after(i + 3, last + 1);
                        let is_unfinished = (i + 3..next).any(|j| {
                            self.partners[j].is_none()
                                && matches!(self.symbol(j), Some("(" | "[" | "{"))
                        });
                        self.scope(if is_unfinished { i } else { next }, end)
                    });
                    self.declare(
                        i + 1,
                        if nested { Kind::Local } else { kind },
                        start..start.max(self.pieces[last].range.end),
                        scope,
                    );
                    if !generics.is_empty() {
                        self.scoped(generics, Kind::TypeParameter, i + 2, last);
                    }
                    if matches!(kind, Kind::State | Kind::Constant)
                        && self.symbol(i + 2) == Some(":")
                    {
                        self.type_annotation(i + 3);
                    }
                    for i in parameters {
                        if self.symbol(i + 1) == Some(":") {
                            self.type_annotation(i + 2);
                        }
                        self.scoped(vec![i], Kind::Parameter, self.ends[i], last)
                    }
                }
                _ => {}
            }
        }
        let mut field = 0;
        for i in 0..self.pieces.len() {
            while self.fields.get(field).is_some_and(|f| f.end <= i) {
                field += 1
            }
            let Some(word) = self.word(i) else { continue };
            let range = self.pieces[i].range.clone();
            let prev = self.symbol(i.wrapping_sub(1));
            let in_fields = self.fields.get(field).is_some_and(|r| r.contains(&i));
            let type_annotation = in_fields || self.type_annotations.contains(&i);
            let mut owner = None;
            if !self.declared.contains(&range.start) {
                if self.grammar.contains(&i) {
                    if matches!(word, "emit" | "send")
                        && let Some(event) = self.event(i + 2)
                    {
                        self.names.references.push(event);
                    }
                    continue;
                }
                if self.calls_library(i, word) {
                    continue;
                }
                if in_fields && !matches!(prev, Some(":" | "[" | "(" | ".")) {
                    continue;
                }
                if !type_annotation
                    && self.symbol(i + 1) == Some(":")
                    && (matches!(prev, Some("(" | "," | "{"))
                        || prev == Some("[") && !word.starts_with(char::is_uppercase))
                {
                    continue;
                }
                if matches!(prev, Some("." | "?.")) {
                    if prev != Some(".")
                        || matches!(self.symbol(i.wrapping_sub(3)), Some("." | "?."))
                    {
                        continue;
                    }
                    let Some(w) = self.word(i.wrapping_sub(2)) else {
                        continue;
                    };
                    owner = Some(w.into())
                }
            }
            self.names.references.push(Reference {
                name: word.into(),
                range,
                owner,
                qualification: self.qualification(i),
                next: self.symbol(i + 1),
                type_annotation,
            });
        }
        self.names.declarations.sort_by_key(|d| d.range.start);
        for (i, d) in self.names.declarations.iter().enumerate() {
            self.names
                .indices
                .entry(canonical(&d.name).into_owned())
                .or_default()
                .push(i)
        }
        self.names
    }
}

impl Names {
    pub fn new(source: &str) -> Self {
        Scan::new(source).run(source)
    }
    pub fn at(&self, offset: usize) -> Option<&Reference> {
        self.references
            .iter()
            .find(|r| r.range.start <= offset && offset <= r.range.end)
    }
    pub(super) fn named(&self, name: &str) -> impl Iterator<Item = &Declaration> {
        self.indices
            .get(canonical(name).as_ref())
            .into_iter()
            .flatten()
            .map(|&i| &self.declarations[i])
    }
    pub fn exported(&self, name: &str) -> Option<&Declaration> {
        self.named(name)
            .find(|d| d.depth == 0 && !matches!(d.kind, Kind::Handler | Kind::Import))
    }
    pub(super) fn exported_for(&self, r: &Reference) -> Option<&Declaration> {
        let mut declarations = self.named(&r.name).filter(|d| d.depth == 0);
        if r.type_annotation {
            return declarations.find(|d| matches!(d.kind, Kind::Type | Kind::Enum));
        }
        let is_call = r.next == Some("(");
        declarations
            .find(|d| {
                if is_call {
                    matches!(d.kind, Kind::Function | Kind::Component)
                } else {
                    matches!(d.kind, Kind::State | Kind::Constant)
                }
            })
            .or_else(|| self.exported(&r.name))
    }
    pub fn resolve(&self, r: &Reference) -> Option<&Declaration> {
        if r.qualification == Qualification::Event {
            return self.named(&r.name).find(|d| d.kind == Kind::Handler);
        }
        if r.owner.is_some() {
            return None;
        }
        let is_call = r.next == Some("(");
        let is_built_in = || features::find(features::Kind::Function, &r.name).is_some();
        let fits = |d: &Declaration| match d.kind {
            Kind::Handler => false,
            Kind::TypeParameter => r.type_annotation,
            Kind::Import => r.next == Some("."),
            Kind::Type | Kind::Enum => true,
            _ if r.type_annotation => false,
            Kind::State | Kind::Constant => !is_call,
            Kind::Parameter | Kind::Local => !is_call || d.is_closure || !is_built_in(),
            _ => true,
        };
        let rank = |d: &Declaration| {
            let is_function = matches!(d.kind, Kind::Function | Kind::Component);
            let is_behind = if is_call {
                !is_function && !d.is_closure
            } else {
                is_function || !r.type_annotation && matches!(d.kind, Kind::Type | Kind::Enum)
            };
            (
                r.type_annotation && d.kind != Kind::TypeParameter,
                is_behind,
                d.scope.len(),
            )
        };
        let mut best: Option<&Declaration> = None;
        for d in self
            .indices
            .get(canonical(&r.name).as_ref())?
            .iter()
            .map(|&i| &self.declarations[i])
        {
            if d.range == r.range {
                return Some(d);
            }
            if !fits(d)
                || !d.scope.contains(&r.range.start)
                || d.depth != 0 && d.range.start > r.range.start
            {
                continue;
            }
            if best.is_none_or(|b| {
                rank(d) < rank(b)
                    || rank(d) == rank(b) && d.depth > 0 && d.range.start > b.range.start
            }) {
                best = Some(d)
            }
        }
        best
    }
}
