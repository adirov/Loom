mod braces;
use std::collections::{BTreeMap, BTreeSet};

use crate::{BinaryOp, Builtin, EachOp, TimerKind, UnaryOp, Value};

use crate::CompileError;
use crate::lexer::{CLOSE, Lexer, OPEN, Token, TokenKind};
use crate::syntax::*;
use crate::text::is_mark;

type Result<T> = std::result::Result<T, CompileError>;

const MAX_DEPTH: usize = 128;
const GAME_ASSETS: &[&str] = &["pixels", "tilemap", "spritesheet"];
const PRECEDENCE: &[(&str, BinaryOp, u8)] = &[
    ("??", BinaryOp::Coalesce, 1),
    ("||", BinaryOp::Or, 2),
    ("&&", BinaryOp::And, 3),
    ("==", BinaryOp::Eq, 4),
    ("!=", BinaryOp::Ne, 4),
    ("<", BinaryOp::Lt, 5),
    ("<=", BinaryOp::Le, 5),
    (">", BinaryOp::Gt, 5),
    (">=", BinaryOp::Ge, 5),
    ("+", BinaryOp::Add, 6),
    ("-", BinaryOp::Sub, 6),
    ("*", BinaryOp::Mul, 7),
    ("/", BinaryOp::Div, 7),
    ("%", BinaryOp::Mod, 7),
];

pub fn parse(source: &str) -> Result<FileAst> {
    let tokens = Lexer::new(source, 0, 1).tokens()?;
    Parser::new(tokens, false).file(false)
}

pub(crate) fn document(source: &str, lints: bool, record_spans: bool) -> Result<(FileAst, Vec<CompileError>, usize)> {
    let mut lexer = Lexer::new(source, 0, 1);
    lexer.collect_warnings = lints;
    let tokens = lexer.read_tokens(true)?;
    let comment = lexer.unclosed_comment;
    let mut warnings = lexer.warnings;
    let mut parser = Parser::new(tokens, record_spans);
    parser.collect_warnings = lints;
    let result = parser.file(false);
    if let Some(at) = comment {
        let hidden = match &result {
            Ok(file) => file.roots.is_empty() && !crate::codegen::is_module(file),
            Err(e) => parser.found_unclosed_brace || (e.line, e.column) >= (at.line, at.column),
        };
        if hidden {
            return Err(Parser::error_at("unterminated comment", at));
        }
        if lints {
            let mut warning = Parser::error_at("this /* has no */, so the rest of the document is a comment", at);
            warning.strict = true;
            warnings.push(warning);
        }
    }
    warnings.append(&mut parser.warnings);
    Ok((result?, warnings, parser.tokens.len()))
}

pub fn syntax_errors(source: &str, in_prelude: bool) -> Vec<CompileError> {
    let (tokens, errors) = Lexer::new(source, 0, 1).tokens_and_errors();
    let mut parser = Parser::new(tokens, false);
    parser.errors = Some(errors);
    let failure = parser.file(in_prelude).err();
    let mut errors = parser.errors.unwrap_or_default();
    errors.extend(failure);
    errors.sort_by_key(|e| (e.line, e.column));
    errors.dedup_by_key(|e| (e.line, e.column));
    errors
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentifierUse {
    Other,
    Name,
    Value,
}

pub struct Parser {
    tokens: Vec<Token>,
    p: usize,
    records_view_spans: bool,
    pub(crate) identifiers: Option<Vec<IdentifierUse>>,
    compact_lists: bool,
    spans: BTreeMap<u64, u64>,
    imports: BTreeSet<String>,
    module_aliases: BTreeSet<String>,
    enum_names: BTreeSet<String>,
    depth: usize,
    conditional_chain: usize,
    errors: Option<Vec<CompileError>>,
    environment_slots: Vec<(String, Location)>,
    return_chain_too_long: bool,
    rereads: bool,
    pub(crate) found_unclosed_brace: bool,
    collect_warnings: bool,
    warnings: Vec<CompileError>,
}

fn is_named(name: &str) -> bool {
    Builtin::named(name).is_some() || EachOp::named(name).is_some()
}

fn record_key(first: Expr, parser: &Parser) -> Result<String> {
    match first {
        Expr::Literal(v) => Ok(v.text()),
        Expr::Ident(n, _) => Ok(n),
        _ => Err(parser.error("record keys must be names or strings")),
    }
}

impl Parser {
    pub(crate) fn with_compact_lists(mut self, compact: bool) -> Self {
        self.compact_lists = compact;
        self
    }

    pub fn knowing(mut self, imports: BTreeSet<String>, aliases: BTreeSet<String>, enums: BTreeSet<String>) -> Self {
        (self.imports, self.module_aliases, self.enum_names) = (imports, aliases, enums);
        self.rereads = true;
        self
    }

    pub fn seek(&mut self, index: usize) {
        (self.p, self.depth) = (index, 0);
        (self.return_chain_too_long, self.found_unclosed_brace) = (false, false);
    }

    pub fn place(&self) -> usize {
        self.p
    }

    fn finished_list<T>(&self, mut list: Vec<T>) -> Vec<T> {
        if self.compact_lists {
            list.shrink_to_fit();
        }
        list
    }

    pub fn new(tokens: Vec<Token>, records_view_spans: bool) -> Self {
        Parser {
            tokens,
            p: 0,
            records_view_spans,
            identifiers: None,
            compact_lists: false,
            spans: BTreeMap::new(),
            imports: BTreeSet::new(),
            module_aliases: BTreeSet::new(),
            enum_names: BTreeSet::new(),
            depth: 0,
            conditional_chain: 0,
            errors: None,
            environment_slots: Vec::new(),
            return_chain_too_long: false,
            rereads: false,
            found_unclosed_brace: false,
            collect_warnings: false,
            warnings: Vec::new(),
        }
    }

    fn recover(&mut self, mut error: CompileError, start: usize, depth: usize) -> Result<()> {
        let failed = self.p;
        let at_end = self.at_eof();
        let Some(errors) = &mut self.errors else { return Err(error) };
        if at_end && self.found_unclosed_brace {
            error.line = self.tokens[failed].loc.line;
            error.column = self.tokens[failed].loc.column;
        }
        if !at_end || errors.is_empty() {
            errors.push(error);
        }
        self.depth = depth;
        let mut open: Vec<&str> = Vec::new();
        self.p = start;
        while !self.at_eof() {
            if self.p > start && self.p >= failed && !open.contains(&"{") && self.begins_a_line() {
                return Ok(());
            }
            match self.tok().kind {
                TokenKind::Symbol(symbol @ ("(" | "[" | "{")) => open.push(symbol),
                TokenKind::Symbol(")") if open.last() == Some(&"(") => _ = open.pop(),
                TokenKind::Symbol("]") if open.last() == Some(&"[") => _ = open.pop(),
                TokenKind::Symbol("}") => {
                    open.truncate(open.iter().rposition(|s| *s == "{").map_or(0, |i| i + 1));
                    if open.pop().is_none() {
                        return Ok(());
                    }
                }
                _ => {}
            }
            self.next();
        }
        Ok(())
    }

    fn begins_a_line(&self) -> bool {
        let before = &self.tokens[self.p - 1];
        self.current_ident().is_some()
            && !self.is_symbol_at(":", 1)
            && self.loc().line > before.loc.line
            && match before.kind {
                TokenKind::Symbol(symbol) => matches!(symbol, ")" | "]" | "}" | "{" | "("),
                _ => true,
            }
    }

    fn next_declaration(&mut self, start: usize) {
        self.p = start;
        self.next();
        while !self.at_eof() && (self.loc().column > 1 || self.current_ident().is_none()) {
            self.next();
        }
    }

    fn nested<T>(&mut self, body: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error(format!("nesting deeper than {MAX_DEPTH} levels")));
        }
        let result = body(self);
        self.depth -= 1;
        result
    }

    fn tok(&self) -> &Token {
        &self.tokens[self.p]
    }

    fn loc(&self) -> Location {
        self.tok().loc
    }

    fn error(&self, message: impl Into<String>) -> CompileError {
        let loc = self.loc();
        CompileError::new(message, loc.line, loc.column)
    }

    fn error_at(message: impl Into<String>, loc: Location) -> CompileError {
        CompileError::new(message, loc.line, loc.column)
    }

    fn at_eof(&self) -> bool {
        self.tok().kind == TokenKind::Eof
    }

    fn is_symbol_at(&self, s: &str, offset: usize) -> bool {
        matches!(self.tokens.get(self.p + offset), Some(Token { kind: TokenKind::Symbol(x), .. }) if *x == s)
    }

    fn is_symbol(&self, s: &str) -> bool {
        self.is_symbol_at(s, 0)
    }

    fn is_ident(&self, s: &str) -> bool {
        matches!(&self.tok().kind, TokenKind::Ident(x) if x == s)
    }

    fn peek(&self, offset: usize) -> &Token {
        &self.tokens[(self.p + offset).min(self.tokens.len() - 1)]
    }

    fn peek_ident(&self, offset: usize) -> Option<&str> {
        match &self.peek(offset).kind {
            TokenKind::Ident(x) => Some(x),
            _ => None,
        }
    }

    fn current_ident(&self) -> Option<&str> {
        self.peek_ident(0)
    }

    fn next(&mut self) {
        if self.p < self.tokens.len() - 1 {
            self.p += 1;
        }
    }

    fn expect(&mut self, s: &str) -> Result<()> {
        if !self.is_symbol(s) {
            return Err(self.error(format!("expected '{s}'")));
        }
        self.next();
        Ok(())
    }

    fn take_ident(&mut self, offset: usize) -> Option<String> {
        let keeps = self.rereads || self.errors.is_some();
        match &mut self.tokens.get_mut(self.p + offset)?.kind {
            TokenKind::Ident(s) if keeps => Some(s.clone()),
            TokenKind::Ident(s) => Some(std::mem::take(s)),
            _ => None,
        }
    }

    fn ident(&mut self) -> Result<String> {
        let Some(s) = self.take_ident(0) else { return Err(self.error("expected identifier")) };
        if let Some(uses) = self.identifiers.as_mut() {
            uses[self.p] = IdentifierUse::Name;
        }
        self.next();
        Ok(s)
    }

    fn comma_or(&mut self, closing: &str) -> Result<()> {
        if self.is_symbol(",") {
            self.next();
        } else if !self.is_symbol(closing) {
            return Err(self.error(format!("expected ',' or '{closing}'")));
        }
        Ok(())
    }

    fn skip_label(&mut self) {
        if self.current_ident().is_some() && self.is_symbol_at(":", 1) {
            self.next();
            self.next();
        }
    }

    fn take_label(&mut self) -> Option<String> {
        let label = if self.is_symbol_at(":", 1) { self.take_ident(0) } else { None };
        if label.is_some() {
            self.next();
            self.next();
        }
        label
    }

    pub fn file(&mut self, allowing_overrides: bool) -> Result<FileAst> {
        let mut f = FileAst::default();
        let mut handler_names = BTreeSet::new();
        let mut function_names = BTreeSet::new();
        while !self.at_eof() {
            let start = self.p;
            let result =
                self.declaration(&mut f, &mut handler_names, &mut function_names, allowing_overrides);
            if let Err(error) = result {
                self.recover(error, start, 0)?;
                self.next_declaration(start);
            }
        }
        for (slot, l) in &self.environment_slots {
            if !f.state.iter().any(|s| s.0 == *slot) {
                f.state.push((slot.clone(), Expr::Literal(Value::Bool(false)), *l));
            }
        }
        if allowing_overrides && f.functions.len() > function_names.len() {
            f.functions.reverse();
            f.functions.retain(|function| function_names.remove(&function.name));
            f.functions.reverse();
        }
        f.spans = std::mem::take(&mut self.spans);
        Ok(f)
    }

    fn declaration(
        &mut self,
        f: &mut FileAst,
        handler_names: &mut BTreeSet<String>,
        function_names: &mut BTreeSet<String>,
        allowing_overrides: bool,
    ) -> Result<()> {
        if self.is_ident("export")
            && self.peek_ident(1).is_some_and(|k| ["type", "enum", "func", "async", "component", "let"].contains(&k))
        {
            self.next();
            return Ok(());
        }
        if self.is_ident("exclusive")
            && self.peek_ident(1) == Some("on")
            && self.peek_ident(2).is_some()
            && (self.is_symbol_at("(", 3) || self.is_symbol_at("{", 3))
        {
            self.next();
            self.handler(f, handler_names, true)?;
        } else if self.is_ident("on")
            && self.peek_ident(1).is_some()
            && (self.is_symbol_at("(", 2) || self.is_symbol_at("{", 2))
        {
            self.handler(f, handler_names, false)?;
        } else if self.is_ident("meta") && self.peek_ident(1).is_some() && self.is_symbol_at("=", 2) {
            self.next();
            let l = self.loc();
            let key = self.ident()?;
            self.expect("=")?;
            if f.meta.iter().any(|m| m.key == key) {
                return Err(self.error(format!("duplicate meta {key}")));
            }
            if matches!(key.as_str(), "requires" | "libraries") {
                return Err(self.error(format!("meta {key} is written by the compiler from `requires` and `import`")));
            }
            let value = self.expr()?;
            f.meta.push(Meta { key, value, loc: l });
        } else if self.is_ident("requires") && self.peek_ident(1).is_some() {
            loop {
                self.next();
                let loc = self.loc();
                let name = self.ident()?;
                if f.requirements.iter().any(|item| item.0 == name) {
                    return Err(Self::error_at(format!("{name} is required twice"), loc));
                }
                f.requirements.push((name, loc));
                if !self.is_symbol(",") {
                    break;
                }
            }
        } else if (self.is_ident("type") || self.is_ident("enum")) && self.peek_ident(1).is_some() {
            let is_enum = self.is_ident("enum");
            self.next();
            let l = self.loc();
            let name = self.ident()?;
            if f.types.contains_key(&name) || LoomType::is_builtin(&name) {
                return Err(self.error(format!("duplicate type {name}")));
            }
            let declaration = self.type_declaration(is_enum, l)?;
            f.types.insert(name.clone(), std::rc::Rc::new(declaration));
            if is_enum {
                self.enum_names.insert(name);
            }
        } else if self.is_ident("async")
            && self.peek_ident(1) == Some("func")
            && self.peek_ident(2).is_some()
            && self.is_symbol_at("(", 3)
        {
            self.next();
            self.function(f, function_names, true, false)?;
        } else if self.is_ident("func")
            && self.peek_ident(1).is_some()
            && (self.is_symbol_at("(", 2) || self.is_symbol_at("<", 2))
        {
            self.function(f, function_names, false, allowing_overrides)?;
        } else if self.is_ident("voxels") && self.peek_ident(1).is_some() && self.is_symbol_at("(", 2) {
            self.next();
            let l = self.loc();
            let name = self.ident()?;
            let args = self.arg_list()?;
            if f.voxels.iter().any(|v| v.name == name) {
                return Err(Self::error_at(format!("voxels {name} is declared twice"), l));
            }
            f.voxels.push(Asset { keyword: "voxels".into(), name, args, loc: l });
        } else if let Some(keyword) = self.current_ident().filter(|k| GAME_ASSETS.contains(k)).map(str::to_owned)
            && self.peek_ident(1).is_some()
            && self.is_symbol_at("(", 2)
        {
            self.next();
            let l = self.loc();
            let name = self.ident()?;
            let args = self.arg_list()?;
            if f.game_assets.iter().any(|a| a.keyword == keyword && a.name == name) {
                return Err(Self::error_at(format!("{keyword} {name} is declared twice"), l));
            }
            f.game_assets.push(Asset { keyword, name, args, loc: l });
        } else if self.is_ident("import") {
            self.next();
            let l = self.loc();
            let mut alias = None;
            if self.current_ident().is_some() {
                let name = self.ident()?;
                if !name.chars().all(|c| c.is_alphabetic() || c.is_numeric() || c == '_' || is_mark(c)) {
                    return Err(self.error(format!("bad import name {name}")));
                }
                if !self.is_ident("from") {
                    if self.module_aliases.contains(&name) {
                        return Err(Self::error_at(format!("duplicate import name {name}"), l));
                    }
                    f.imports.insert(name.clone());
                    self.imports.insert(name);
                    return Ok(());
                }
                self.next();
                if self.imports.contains(&name) || !self.module_aliases.insert(name.clone()) {
                    return Err(Self::error_at(format!("duplicate import name {name}"), l));
                }
                alias = Some(name);
            }
            let TokenKind::String(path) = &self.tok().kind else {
                return Err(self.error("expected library name or relative module path"));
            };
            let path = path.clone();
            self.next();
            f.module_imports.push(ModuleImport { path, alias, loc: l });
        } else if self.is_ident("title") && !self.is_symbol_at("(", 1) {
            self.next();
            let TokenKind::String(s) = &self.tok().kind else {
                return Err(self.error("expected title string"));
            };
            if !self.tok().interpolations.is_empty() {
                return Err(self.error(r"title is plain text and cannot hold \(…)"));
            }
            f.title = s.clone();
            self.next();
        } else if self.is_ident("state") || self.is_ident("let") || self.is_ident("var") {
            let is_constant = self.is_ident("let");
            self.next();
            let l = self.loc();
            let name = self.ident()?;
            if is_constant {
                f.constant_names.insert(name.clone());
            }
            if self.is_symbol(":") {
                self.next();
                let declared = self.type_name()?;
                f.state_types.insert(name.clone(), declared);
            }
            self.expect("=")?;
            let value = self.expr()?;
            f.state.push((name.clone(), value, l));
            if self.is_ident("from") {
                self.next();
                let cl = self.loc();
                if !self.is_qualified_call(0, false) {
                    return Err(self.error("expected library.source(…) after from"));
                }
                let (call, args) = self.qualified_call()?;
                f.sources.push(Source { slot: name, call, args, loc: cl });
            }
        } else if self.is_ident("shader") && self.peek_ident(1).is_some() {
            let mut l = self.loc();
            self.next();
            let declaration = self.loc();
            let name = self.ident()?;
            let TokenKind::String(source) = &self.tok().kind else {
                return Err(self.error(format!("expected \"\"\" Metal source \"\"\" after shader {name}")));
            };
            let source = source.clone();
            l.line = self.tok().content_line;
            self.next();
            if f.shaders.iter().any(|s| s.name == name) {
                return Err(Self::error_at(format!("shader {name} is declared twice"), declaration));
            }
            f.shaders.push(Shader { name, source, loc: l });
        } else if self.is_ident("component") {
            self.next();
            let declaration = self.loc();
            let name = self.ident()?;
            if !allowing_overrides && f.components.contains_key(&name) {
                return Err(Self::error_at(format!("duplicate component {name}"), declaration));
            }
            let mut params: Vec<(String, Option<Expr>)> = Vec::new();
            let mut annotations = BTreeMap::new();
            if self.is_symbol("(") {
                self.next();
                while !self.is_symbol(")") {
                    let parameter = self.ident()?;
                    if self.is_symbol(":") {
                        self.next();
                        annotations.insert(parameter.clone(), self.type_name()?);
                    }
                    let mut default = None;
                    if self.is_symbol("=") {
                        self.next();
                        default = Some(self.expr()?);
                    }
                    if params.iter().any(|(n, _)| *n == parameter) {
                        return Err(self.error(format!("duplicate parameter {parameter}")));
                    }
                    params.push((parameter, default));
                    self.comma_or(")")?;
                }
                self.expect(")")?;
            }
            let body = self.view_block()?;
            f.components.insert(
                name.clone(),
                std::rc::Rc::new(Component { name, params, body, param_types: annotations, loc: declaration }),
            );
        } else {
            if self.is_symbol("}") {
                return Err(self.surplus_brace());
            }
            let root = self.view()?;
            f.roots.push(root);
        }
        Ok(())
    }

    fn handler(&mut self, f: &mut FileAst, names: &mut BTreeSet<String>, exclusive: bool) -> Result<()> {
        self.next();
        let l = self.loc();
        let name = self.ident()?;
        if name == "openingMeta" {
            return Err(self.error("on openingMeta is written by the compiler for `meta` values that read state"));
        }
        let mut params = Vec::new();
        if self.is_symbol("(") {
            self.next();
            while !self.is_symbol(")") {
                params.push(self.ident()?);
                self.comma_or(")")?;
            }
            self.next();
        }
        if !names.insert(name.clone()) {
            return Err(self.error(format!("duplicate handler {name}")));
        }
        let body = self.action_block()?;
        f.handlers.push(Handler { name, params, body, exclusive, loc: l });
        Ok(())
    }

    fn function(&mut self, f: &mut FileAst, names: &mut BTreeSet<String>, force_async: bool, overrides: bool) -> Result<()> {
        self.next();
        let l = self.loc();
        let name = self.ident()?;
        let mut generics = BTreeSet::new();
        if self.is_symbol("<") {
            self.next();
            loop {
                let parameter = self.ident()?;
                if generics.len() >= 8 || !generics.insert(parameter.clone()) || LoomType::is_builtin(&parameter) {
                    return Err(self.error(format!("invalid type parameter {parameter}")));
                }
                if !self.is_symbol(",") {
                    break;
                }
                self.next();
            }
            self.expect(">")?;
        }
        self.expect("(")?;
        let mut params: Vec<String> = Vec::new();
        let mut annotations = BTreeMap::new();
        while !self.is_symbol(")") {
            let parameter = self.ident()?;
            if params.contains(&parameter) {
                return Err(self.error(format!("duplicate parameter {parameter}")));
            }
            params.push(parameter.clone());
            if self.is_symbol(":") {
                self.next();
                annotations.insert(parameter, self.type_name()?);
            }
            self.comma_or(")")?;
        }
        self.next();
        let result = if self.is_symbol("->") {
            self.next();
            Some(self.type_name()?)
        } else {
            None
        };
        if !names.insert(name.clone()) {
            if !overrides || f.action_functions.contains_key(&name) {
                return Err(self.error(format!("duplicate func {name}")));
            }
            f.function_types.remove(&name);
            f.func_bindings.remove(&name);
        }
        if !annotations.is_empty() || result.is_some() || !generics.is_empty() {
            f.function_types
                .insert(name.clone(), FunctionTypes { parameters: annotations, result, generics: generics.clone() });
        }
        if params.len() > 16 {
            return Err(self.error(format!("func {name} takes at most 16 parameters")));
        }
        if force_async {
            let body = self.action_block()?;
            f.action_functions.insert(name.clone(), ActionFunction { name, params, body, is_async: true, loc: l });
            return Ok(());
        }
        if self.is_symbol("{") {
            let errors = self.errors.take();
            let rereads = std::mem::replace(&mut self.rereads, true);
            let result = self.function_body(f, name, params, generics, l);
            self.rereads = rereads;
            self.errors = errors;
            return result;
        }
        self.expect("=")?;
        let body = self.expr()?;
        f.functions.push(PureFunction { name, params, body: body.into(), loc: l });
        Ok(())
    }

    fn function_body(
        &mut self,
        f: &mut FileAst,
        name: String,
        params: Vec<String>,
        generics: BTreeSet<String>,
        l: Location,
    ) -> Result<()> {
        let (saved_p, saved_depth) = (self.p, self.depth);
        let warnings = self.warnings.len();
        let pure_failure = match self.pure_function_block() {
            Ok((bindings, body)) if crate::syntax::contains_await(&body)
                || bindings.iter().any(|binding| crate::syntax::contains_await(&binding.value)) => {
                Self::error_at("await is only allowed inside actions", l)
            }
            Ok((bindings, body)) => {
                if !bindings.is_empty() {
                    if generics.is_empty()
                        && let Expr::Call(callee, _, _) = &body
                        && Builtin::named(callee).is_none()
                        && EachOp::named(callee).is_none()
                    {
                        let saved = (self.p, self.depth, self.warnings.len(), self.found_unclosed_brace);
                        self.p = saved_p;
                        if let Ok(stmts) = self.action_block() {
                            f.action_readings.insert(
                                name.clone(),
                                ActionFunction {
                                    name: name.clone(),
                                    params: params.clone(),
                                    body: stmts,
                                    is_async: false,
                                    loc: l,
                                },
                            );
                        }
                        (self.p, self.depth, _, self.found_unclosed_brace) = saved;
                        self.warnings.truncate(saved.2);
                    }
                    f.func_bindings.insert(name.clone(), bindings.into());
                }
                f.functions.push(PureFunction { name, params, body: body.into(), loc: l });
                return Ok(());
            }
            Err(failure) if self.return_chain_too_long => return Err(failure),
            Err(failure) => failure,
        };
        if let Some(uses) = self.identifiers.as_mut() {
            uses[saved_p..self.p].fill(IdentifierUse::Other);
        }
        (self.p, self.depth) = (saved_p, saved_depth);
        self.warnings.truncate(warnings);
        let (action_body, action_failure) = match self.action_block() {
            Ok(body) => (Some(body), None),
            Err(failure) if self.found_unclosed_brace => return Err(failure),
            Err(failure) => (None, Some(failure)),
        };
        if let Some(stmts) = action_body {
            let pure_builtin_call =
                matches!(stmts.as_slice(), [Stmt::CallAction { name: called, .. }] if is_named(called));
            if !pure_builtin_call {
                if !generics.is_empty() {
                    return Err(self.error("type parameters need a pure function"));
                }
                f.action_functions
                    .insert(name.clone(), ActionFunction { name, params, body: stmts, is_async: false, loc: l });
                return Ok(());
            }
        }
        if let Some(uses) = self.identifiers.as_mut() {
            uses[saved_p..self.p].fill(IdentifierUse::Other);
        }
        (self.p, self.depth) = (saved_p, saved_depth);
        self.warnings.truncate(warnings);
        self.next();
        let attempt = self.expr().and_then(|body| self.expect("}").map(|_| body));
        match attempt {
            Ok(body) => {
                f.functions.push(PureFunction { name, params, body: body.into(), loc: l });
                Ok(())
            }
            Err(failure) => {
                Err(furthest(action_failure.into_iter().chain(Some(pure_failure)).chain(Some(failure)).collect()))
            }
        }
    }

    fn pure_function_block(&mut self) -> Result<(Vec<PureBinding>, Expr)> {
        self.expect("{")?;
        let mut bindings = Vec::new();
        while self.is_ident("let")
            && self.peek_ident(1).is_some()
            && (self.is_symbol_at("=", 2) || self.is_symbol_at(":", 2))
        {
            self.next();
            let bl = self.loc();
            let name = self.ident()?;
            let mut declared = None;
            if self.is_symbol(":") {
                self.next();
                declared = Some(self.type_name()?);
            }
            self.expect("=")?;
            let value = self.expr()?;
            bindings.push(PureBinding { name, declared, value, loc: bl });
        }
        if self.is_ident("if") {
            let body = self.pure_returns(0)?;
            self.expect("}")?;
            return Ok((bindings, body));
        }
        if self.is_ident("return") {
            self.next();
            let body = self.expr()?;
            self.expect("}")?;
            return Ok((bindings, body));
        }
        if !bindings.is_empty() {
            let body = self.expr()?;
            self.expect("}")?;
            return Ok((bindings, body));
        }
        Err(self.error("not a pure let/return block"))
    }

    fn pure_branch(&mut self, chain: usize) -> Result<Expr> {
        self.expect("{")?;
        let body = self.pure_returns(chain)?;
        self.expect("}")?;
        Ok(body)
    }

    fn pure_returns(&mut self, mut chain: usize) -> Result<Expr> {
        let mut choices = Vec::new();
        let mut ends_block = false;
        let mut last = loop {
            chain += 1;
            if chain > 1024 {
                self.return_chain_too_long = true;
                return Err(self.error("more than 1024 chained returns in one function"));
            }
            if self.is_ident("return") {
                self.next();
                break self.expr()?;
            }
            if !self.is_ident("if") {
                return Err(self.error("not a pure let/return block"));
            }
            self.next();
            choices.push((self.expr()?, self.pure_branch(chain)?));
            if !self.is_ident("else") {
                continue;
            }
            self.next();
            ends_block = true;
            if self.is_ident("if") {
                continue;
            }
            break self.pure_branch(chain)?;
        };
        if ends_block && !self.is_symbol("}") {
            return Err(self.error("not a pure let/return block"));
        }
        for (condition, yes) in choices.into_iter().rev() {
            last = Expr::Ternary(Box::new(condition), Box::new(yes), Box::new(last));
        }
        Ok(last)
    }

    fn is_qualified_call(&self, offset: usize, imported_only: bool) -> bool {
        let count = self.tokens.len();
        if self.p + offset + 3 >= count {
            return false;
        }
        let TokenKind::Ident(lib) = &self.tokens[self.p + offset].kind else { return false };
        if imported_only && !self.imports.contains(lib) {
            return false;
        }
        let mut index = offset;
        while self.p + index + 3 < count
            && self.is_symbol_at(".", index + 1)
            && matches!(self.tokens[self.p + index + 2].kind, TokenKind::Ident(_))
        {
            index += 2;
            if self.is_symbol_at("(", index + 1) {
                return index == offset + 2 || self.imports.contains(lib) || self.module_aliases.contains(lib);
            }
        }
        false
    }

    fn qualified_call(&mut self) -> Result<(String, Vec<Expr>)> {
        let mut name = self.ident()?;
        self.expect(".")?;
        name.push('.');
        name += &self.ident()?;
        while self.is_symbol(".") {
            self.next();
            name.push('.');
            name += &self.ident()?;
        }
        self.expect("(")?;
        let mut args = Vec::new();
        while !self.is_symbol(")") {
            self.skip_label();
            args.push(self.expr()?);
            self.comma_or(")")?;
        }
        self.next();
        Ok((name, args))
    }

    fn view_block(&mut self) -> Result<Vec<View>> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.is_symbol("}") {
            self.check_block_continues()?;
            let (start, depth) = (self.p, self.depth);
            match self.view() {
                Ok(view) => out.push(view),
                Err(error) => self.recover(error, start, depth)?,
            }
        }
        self.next();
        Ok(self.finished_list(out))
    }

    pub fn view(&mut self) -> Result<View> {
        self.nested(Self::view_body)
    }

    fn view_body(&mut self) -> Result<View> {
        if self.is_ident("if") {
            return self.if_view();
        }
        if self.is_ident("for")
            || self.is_ident("ForEach")
            || (self.is_ident("inline") && matches!(self.peek_ident(1), Some("for" | "ForEach")))
        {
            return self.for_view();
        }
        if self.is_ident("slot") && self.peek_ident(1).is_some() {
            return self.slot_view();
        }
        if self.is_ident("content") && !self.is_symbol_at("(", 1) {
            self.next();
            return Ok(View::Content);
        }
        if (self.is_ident("let") || self.is_ident("var"))
            && self.peek_ident(1).is_some()
            && (self.is_symbol_at("=", 2) || self.is_symbol_at(":", 2))
        {
            return self.local_view();
        }
        self.call_view()
    }

    #[inline(never)]
    fn if_view(&mut self) -> Result<View> {
        self.next();
        let condition = self.expr()?;
        let then = self.view_block()?;
        let mut otherwise = None;
        if self.is_ident("else") {
            self.next();
            otherwise = Some(if self.is_ident("if") { vec![self.view()?] } else { self.view_block()? });
        }
        Ok(View::Conditional(condition, then, otherwise))
    }

    #[inline(never)]
    fn for_view(&mut self) -> Result<View> {
        let l = self.loc();
        let inline = self.is_ident("inline");
        if inline {
            self.next();
        }
        self.next();
        let item = self.ident()?;
        let mut index = None;
        if self.is_symbol(",") {
            self.next();
            index = Some(self.ident()?);
        }
        if !self.is_ident("in") {
            return Err(self.error("expected 'in'"));
        }
        self.next();
        let items = self.expr()?;
        let mut key = None;
        if !inline && (self.is_ident("key") || self.is_ident("id")) {
            self.next();
            key = Some(self.expr()?);
        }
        let body = self.view_block()?;
        if inline && self.is_symbol(".") {
            return Err(self.error("an inline for takes no modifiers"));
        }
        let modifiers = self.modifier_list()?;
        Ok(View::ForEach { inline, item, index, items, key, body, modifiers, loc: l })
    }

    #[inline(never)]
    fn slot_view(&mut self) -> Result<View> {
        let l = self.loc();
        self.next();
        let name = self.ident()?;
        let mut arguments = Vec::new();
        if self.is_symbol("(") {
            self.next();
            while !self.is_symbol(")") {
                arguments.push(self.expr()?);
                self.comma_or(")")?;
            }
            self.next();
        }
        let body = if self.is_symbol("{") { Some(self.view_block()?) } else { None };
        Ok(View::Slot(name, arguments, body, l))
    }

    #[inline(never)]
    fn local_view(&mut self) -> Result<View> {
        self.next();
        let l = self.loc();
        let name = self.ident()?;
        let mut declared = None;
        if self.is_symbol(":") {
            self.next();
            declared = Some(self.type_name()?);
        }
        self.expect("=")?;
        Ok(View::Local(name, self.expr()?, l, declared))
    }

    #[inline(never)]
    fn call_view(&mut self) -> Result<View> {
        let l = self.loc();
        let mut name = self.ident()?;
        if self.module_aliases.contains(&name) && self.is_symbol(".") && self.peek_ident(1).is_some() {
            self.next();
            name.push('.');
            name += &self.ident()?;
        }
        let args = if self.is_symbol("(") { self.arg_list()? } else { Vec::new() };
        let mut children = None;
        let mut trailing = None;
        if self.is_symbol("{") {
            let takes_action = name == "Button" && args.iter().any(|a| a.label.is_none());
            if takes_action {
                trailing = Some(self.action_block()?);
            } else {
                children = Some(self.view_block()?);
            }
            if self.is_symbol("{") {
                return Err(self.error(if name == "Button" {
                    "Button takes (\"title\") { actions } or { label views }.onTap { actions }, not two blocks"
                        .to_string()
                } else {
                    format!("{name} takes one {{ … }} block")
                }));
            }
        }
        let modifiers = self.modifier_list()?;
        if self.records_view_spans {
            self.spans.insert(l.offset, self.tokens[self.p - 1].end);
        }
        Ok(View::Call { name, args, children, trailing_action: trailing, modifiers, loc: l })
    }

    fn modifier_list(&mut self) -> Result<Vec<Modifier>> {
        let mut modifiers = Vec::new();
        while self.is_symbol(".") && self.peek_ident(1).is_some() {
            self.next();
            let ml = self.loc();
            let name = self.ident()?;
            let mut args = if self.is_symbol("(") { self.arg_list()? } else { Vec::new() };
            if name == "mask" && args.is_empty() && self.is_symbol("{") {
                let views = self.view_block()?;
                modifiers.push(Modifier { name, args, loc: ml, views: Some(views) });
                continue;
            }
            if self.is_symbol("{") {
                args.push(Arg { loc: None, label: None, value: ArgValue::Action(self.action_block()?) });
            }
            modifiers.push(Modifier { name, args, loc: ml, views: None });
        }
        Ok(self.finished_list(modifiers))
    }

    fn arg_list(&mut self) -> Result<Vec<Arg>> {
        self.expect("(")?;
        let mut args = Vec::new();
        while !self.is_symbol(")") {
            let loc = Some(self.loc());
            let label = self.take_label();
            let value =
                if self.is_symbol("{") && !self.is_symbol_at("...", 1) {
                    ArgValue::Action(self.action_block()?)
                } else {
                    ArgValue::Expr(self.expr()?)
                };
            args.push(Arg { loc, label, value });
            self.comma_or(")")?;
        }
        self.next();
        Ok(self.finished_list(args))
    }

    fn action_block(&mut self) -> Result<Vec<Stmt>> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.is_symbol("}") {
            self.check_block_continues()?;
            let (start, depth) = (self.p, self.depth);
            match self.statement() {
                Ok(statement) => out.push(statement),
                Err(error) => self.recover(error, start, depth)?,
            }
        }
        self.next();
        Ok(self.finished_list(out))
    }

    fn call_args(&mut self) -> Result<Vec<Expr>> {
        self.expect("(")?;
        let mut args = Vec::new();
        while !self.is_symbol(")") {
            self.skip_label();
            args.push(self.expr()?);
            self.comma_or(")")?;
        }
        self.next();
        Ok(args)
    }

    fn await_target(&mut self) -> Result<(String, Vec<Expr>, Option<Expr>)> {
        let mut timeout = None;
        if self.is_symbol("(") {
            self.next();
            if self.is_ident("timeout") && self.is_symbol_at(":", 1) {
                self.next();
                self.next();
            }
            timeout = Some(self.expr()?);
            self.expect(")")?;
        }
        if self.is_qualified_call(0, false) {
            let (name, args) = self.qualified_call()?;
            return Ok((name, args, timeout));
        }
        if let Some(name) = self.current_ident().filter(|_| self.is_symbol_at("(", 1)).map(str::to_owned) {
            self.next();
            let args = self.call_args()?;
            return Ok((name, args, timeout));
        }
        Err(self.error("expected a function call after await"))
    }

    fn timer_kind(&self) -> Option<TimerKind> {
        Some(match self.current_ident()? {
            "after" => TimerKind::After,
            "every" => TimerKind::Every,
            "debounce" => TimerKind::Debounce,
            "throttle" => TimerKind::Throttle,
            _ => return None,
        })
    }

    fn is_timer_action(&self) -> bool {
        self.timer_kind().is_some() && self.is_symbol_at("(", 1)
    }

    fn has_timer_body(&self) -> bool {
        let mut depth = 0;
        for i in self.p + 1..self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::Symbol("(") => depth += 1,
                TokenKind::Symbol(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return i + 1 < self.tokens.len() && self.tokens[i + 1].kind == TokenKind::Symbol("{");
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn timer_action(&mut self, binding: TimerBinding, loc: Location) -> Result<Stmt> {
        let Some(kind) = self.timer_kind() else {
            return Err(self.error("expected timer action"));
        };
        self.next();
        self.expect("(")?;
        let key = if matches!(kind, TimerKind::Debounce | TimerKind::Throttle) {
            let key = self.expr()?;
            self.expect(",")?;
            Some(key)
        } else {
            None
        };
        let delay = self.expr()?;
        self.expect(")")?;
        let body = self.action_block()?;
        Ok(Stmt::Timer { kind, key, delay, binding, body, loc })
    }

    pub fn statement(&mut self) -> Result<Stmt> {
        self.nested(Self::statement_body)
    }

    fn statement_body(&mut self) -> Result<Stmt> {
        let l = self.loc();
        if self.is_timer_action() && self.has_timer_body() {
            return self.timer_action(TimerBinding::Discard, l);
        }
        if self.is_ident("await") {
            return self.await_statement(l);
        }
        let mutates_variable = ["=", "+=", "-=", "*=", ".", "["].iter().any(|op| self.is_symbol_at(op, 1));
        if self.is_ident("try") && !mutates_variable {
            return self.try_statement(l);
        }
        if self.is_ident("for") {
            return self.for_statement(l);
        }
        if self.is_ident("return") {
            return self.return_statement(l);
        }
        if self.is_qualified_call(0, true) {
            return self.host_statement(l);
        }
        if (self.is_ident("emit") || self.is_ident("send")) && !mutates_variable {
            return self.emit_statement();
        }
        if (self.is_ident("withAnimation") || self.is_ident("animate")) && !mutates_variable {
            return self.animate_statement();
        }
        if (self.is_ident("let") || self.is_ident("var"))
            && self.peek_ident(1).is_some()
            && (self.is_symbol_at("=", 2) || self.is_symbol_at(":", 2))
        {
            return self.local_statement(l);
        }
        if self.is_ident("if") {
            return self.if_statement();
        }
        self.mutation(l)
    }

    #[inline(never)]
    fn await_statement(&mut self, l: Location) -> Result<Stmt> {
        self.next();
        let (name, args, timeout) = self.await_target()?;
        Ok(Stmt::Await { name, args, timeout, loc: l })
    }

    #[inline(never)]
    fn try_statement(&mut self, l: Location) -> Result<Stmt> {
        self.next();
        let body = self.action_block()?;
        if !self.is_ident("catch") {
            return Err(self.error("expected 'catch' after try block"));
        }
        self.next();
        let error = if self.current_ident().is_some() { Some(self.ident()?) } else { None };
        let catch_body = self.action_block()?;
        Ok(Stmt::TryCatch { body, error, catch_body, loc: l })
    }

    #[inline(never)]
    fn for_statement(&mut self, l: Location) -> Result<Stmt> {
        self.next();
        let item = self.ident()?;
        let mut index = None;
        if self.is_symbol(",") {
            self.next();
            index = Some(self.ident()?);
        }
        if !self.is_ident("in") {
            return Err(self.error("expected 'in'"));
        }
        self.next();
        let items = self.expr()?;
        let body = self.action_block()?;
        Ok(Stmt::ForEach { item, index, items, body, loc: l })
    }

    #[inline(never)]
    fn return_statement(&mut self, l: Location) -> Result<Stmt> {
        let line = l.line;
        self.next();
        if self.is_symbol("}") || self.at_eof() || self.loc().line > line {
            return Ok(Stmt::Return(None, l));
        }
        Ok(Stmt::Return(Some(self.expr()?), l))
    }

    #[inline(never)]
    fn host_statement(&mut self, l: Location) -> Result<Stmt> {
        let (name, args) = self.qualified_call()?;
        Ok(Stmt::Host(name, args, l))
    }

    #[inline(never)]
    fn emit_statement(&mut self) -> Result<Stmt> {
        let send = self.is_ident("send");
        self.next();
        self.expect("(")?;
        let name = match &self.tok().kind {
            TokenKind::String(name) if self.tok().interpolations.is_empty() => name.clone(),
            _ => {
            return Err(self.error(if send {
                "send(…) is emit(…), which needs an event name as a string literal first: send(\"name\", …); name a function of your own something else"
            } else {
                "emit needs an event name as a string literal first: emit(\"name\", value, …); the name cannot be a variable"
            }));
            }
        };
        let l = self.loc();
        self.next();
        let mut args = Vec::new();
        while self.is_symbol(",") {
            self.next();
            if self.is_symbol(")") { break }
            args.push(self.expr()?);
        }
        self.expect(")")?;
        Ok(Stmt::Emit(name, args, l))
    }

    #[inline(never)]
    fn animate_statement(&mut self) -> Result<Stmt> {
        self.next();
        let mut duration = 0.25;
        if self.is_symbol("(") {
            self.next();
            if let TokenKind::Number(v, _) = self.tok().kind {
                duration = v;
                self.next();
            }
            self.expect(")")?;
        }
        Ok(Stmt::Animate(duration, self.action_block()?))
    }

    #[inline(never)]
    fn local_statement(&mut self, l: Location) -> Result<Stmt> {
        let mutable = self.is_ident("var");
        self.next();
        let name = self.ident()?;
        let mut declared = None;
        if self.is_symbol(":") {
            self.next();
            declared = Some(self.type_name()?);
        }
        self.expect("=")?;
        if self.is_timer_action() && self.has_timer_body() {
            return self.timer_action(TimerBinding::Local { name, mutable }, l);
        }
        Ok(Stmt::Local { name, value: self.expr()?, mutable, loc: l, declared })
    }

    #[inline(never)]
    fn if_statement(&mut self) -> Result<Stmt> {
        self.next();
        let condition = self.expr()?;
        let then = self.action_block()?;
        let mut otherwise = Vec::new();
        if self.is_ident("else") {
            self.next();
            otherwise = if self.is_ident("if") { vec![self.statement()?] } else { self.action_block()? };
        }
        Ok(Stmt::IfElse(condition, then, otherwise))
    }

    #[inline(never)]
    fn mutation(&mut self, l: Location) -> Result<Stmt> {
        let name = self.ident()?;
        if self.is_symbol("(") {
            let args = self.call_args()?;
            return Ok(Stmt::CallAction { name, args, loc: l });
        }
        let mut awaited = Vec::new();
        let mut index = None;
        let mut field = None;
        let mut field_location = l;
        if self.is_symbol("[") {
            self.next();
            index = Some(self.mutation_operand("$index", &mut awaited)?);
            self.expect("]")?;
        }
        if self.is_symbol(".")
            && let Some(member) = self.peek_ident(1).map(str::to_owned)
            && !self.is_symbol_at("(", 2)
        {
            self.next();
            field_location = self.loc();
            self.next();
            field = Some(member);
        }
        let target = format!(
            "{name}{}{}",
            if index.is_some() { "[…]" } else { "" },
            field.as_ref().map(|f| format!(".{f}")).unwrap_or_default()
        );
        if self.is_symbol("[") || (self.is_symbol(".") && !self.is_symbol_at("(", 2)) {
            return Err(self.error(format!(
                "{target} cannot be extended here: an assignment target is name, name.field, name[i] or name[i].field; to change something deeper, assign the whole item (name[i] = [...name[i], \"field\": value])"
            )));
        }
        let simple = index.is_none() && field.is_none();
        if self.is_symbol(".") {
            self.next();
            let method = self.ident()?;
            match method.as_str() {
                "cancel" if simple => {
                    self.expect("(")?;
                    self.expect(")")?;
                    return Ok(Stmt::CancelTimer(name, l));
                }
                "toggle" => {
                    self.expect("(")?;
                    self.expect(")")?;
                    if simple {
                        return Ok(Stmt::Toggle(name, l));
                    }
                    let current = read(&name, &index, &field, l, field_location);
                    return Ok(after_await(awaited, store(name, index, field, Expr::Unary(UnaryOp::Not, Box::new(current)), l)));
                }
                "append" => {
                    self.expect("(")?;
                    let e = if simple { self.expr()? } else { self.mutation_operand("$value", &mut awaited)? };
                    if self.is_symbol(",") { self.next(); }
                    self.expect(")")?;
                    if simple {
                        return Ok(Stmt::Append(name, e, l));
                    }
                    let current = read(&name, &index, &field, l, field_location);
                    let appended = binary(
                        BinaryOp::Add,
                        binary(BinaryOp::Coalesce, current.clone(), Expr::List(Vec::new())),
                        Expr::List(vec![e]),
                    );
                    return Ok(after_await(awaited, store(name, index, field, binary(BinaryOp::Coalesce, appended, current), l)));
                }
                "remove" => {
                    self.expect("(")?;
                    if self.is_ident("at") && self.is_symbol_at(":", 1) {
                        self.next();
                        self.expect(":")?;
                    }
                    let e = if simple { self.expr()? } else { self.mutation_operand("$value", &mut awaited)? };
                    if self.is_symbol(",") { self.next(); }
                    self.expect(")")?;
                    if simple {
                        return Ok(Stmt::Remove(name, e, l));
                    }
                    let current = read(&name, &index, &field, l, field_location);
                    return Ok(after_await(awaited, store(name, index, field, Expr::Call("$removeAt".into(), vec![current, e], l), l)));
                }
                _ => {
                    return Err(self.error(format!(
                        "unknown mutation .{method}(): {target} takes = value, += value, -= value, *= value, .toggle(), .append(value) or .remove(at: index)"
                    )));
                }
            }
        }
        if self.is_symbol("=") {
            self.next();
            if simple && self.is_timer_action() && self.has_timer_body() {
                return self.timer_action(TimerBinding::Assign(name), l);
            }
            let value = self.expr()?;
            return Ok(after_await(awaited, store(name, index, field, value, l)));
        }
        let compound = match self.tok().kind {
            TokenKind::Symbol("+=") => Some(BinaryOp::Add),
            TokenKind::Symbol("-=") => Some(BinaryOp::Sub),
            TokenKind::Symbol("*=") => Some(BinaryOp::Mul),
            _ => None,
        };
        if let Some(op) = compound {
            self.next();
            if simple {
                return Ok(Stmt::Compound(name, op, self.expr()?, l));
            }
            let mut value = Vec::new();
            let e = self.mutation_operand("$value", &mut value)?;
            if !value.is_empty() && awaited.is_empty() && let Some(i) = index.take() {
                awaited.push(Stmt::Local { name: "$index".into(), value: i, mutable: false, loc: l, declared: None });
                index = Some(Expr::Ident("$index".into(), l));
            }
            awaited.extend(value);
            let current = read(&name, &index, &field, l, field_location);
            return Ok(after_await(awaited, store(name, index, field, binary(op, current, e), l)));
        }
        if simple {
            return Err(self.error("expected an assignment"));
        }
        Err(self
            .error(format!("expected =, +=, -=, *=, .toggle(), .append(value) or .remove(at: index) after {target}")))
    }

    fn mutation_operand(&mut self, name: &str, awaited: &mut Vec<Stmt>) -> Result<Expr> {
        let loc = self.loc();
        let value = self.expr()?;
        if !crate::syntax::contains_await(&value) {
            return Ok(value);
        }
        awaited.push(Stmt::Local { name: name.into(), value, mutable: false, loc, declared: None });
        Ok(Expr::Ident(name.into(), loc))
    }

    pub fn expr(&mut self) -> Result<Expr> {
        let condition = self.binary(0)?;
        if !self.is_symbol("?") {
            return Ok(condition);
        }
        self.next();
        if self.conditional_chain >= 1024 {
            return Err(self.error("more than 1024 chained conditionals in one expression"));
        }
        self.conditional_chain += 1;
        let result = self.conditional_branches(condition);
        self.conditional_chain -= 1;
        result
    }

    fn conditional_branches(&mut self, condition: Expr) -> Result<Expr> {
        let a = self.expr()?;
        self.expect(":")?;
        let b = self.expr()?;
        Ok(Expr::Ternary(Box::new(condition), Box::new(a), Box::new(b)))
    }

    fn operator(&self) -> Option<&'static (&'static str, BinaryOp, u8)> {
        let TokenKind::Symbol(s) = self.tok().kind else { return None };
        PRECEDENCE.iter().find(|(text, _, _)| *text == s)
    }

    fn binary(&mut self, min_precedence: u8) -> Result<Expr> {
        let mut lhs = self.unary()?;
        let mut operators = 0;
        while let Some(&(_, op, precedence)) = self.operator()
            && precedence > min_precedence
        {
            operators += 1;
            if operators > MAX_DEPTH {
                return Err(self.error("too many operators in one expression"));
            }
            self.next();
            let rhs = self.binary(precedence)?;
            lhs = binary(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr> {
        self.nested(|parser| {
            if parser.is_symbol("!") {
                parser.next();
                return Ok(Expr::Unary(UnaryOp::Not, Box::new(parser.unary()?)));
            }
            if parser.is_symbol("-") {
                parser.next();
                let minimum = parser.tok().integer_magnitude.is_some_and(|n| n.get() == i64::MIN.unsigned_abs());
                let operand = parser.unary()?;
                if minimum && matches!(operand, Expr::Literal(Value::Double(_))) {
                    return Ok(Expr::Literal(Value::Int(i64::MIN)));
                }
                return Ok(Expr::Unary(UnaryOp::Neg, Box::new(operand)));
            }
            if parser.is_ident("await") {
                return parser.await_expr();
            }
            let base = parser.primary()?;
            parser.postfix(base)
        })
    }

    #[inline(never)]
    fn await_expr(&mut self) -> Result<Expr> {
        let l = self.loc();
        self.next();
        let (name, args, timeout) = self.await_target()?;
        self.postfix(Expr::Await { name, args, timeout: timeout.map(Box::new), loc: l })
    }

    #[inline(never)]
    fn postfix(&mut self, base: Expr) -> Result<Expr> {
        let mut e = base;
        let mut count = 0;
        loop {
            if count >= MAX_DEPTH {
                return Err(self.error("too many member operations in one expression"));
            }
            count += 1;
            if self.is_symbol(".")
                && let Some(f) = self.take_ident(1)
            {
                if self.is_symbol_at("(", 2) && is_named(&f) {
                    self.next();
                    let call_location = self.loc();
                    self.next();
                    let mut args = vec![e];
                    args.extend(self.call_args()?);
                    e = Expr::Call(f, args, call_location);
                } else {
                    self.next();
                    let field_location = self.loc();
                    self.next();
                    if self.is_symbol("(") {
                        return Err(Self::error_at(
                            format!(
                                "unknown function {f}: a value takes only functions of the standard library, as in name.upper()"
                            ),
                            field_location,
                        ));
                    }
                    e = match e {
                        Expr::Ident(name, l)
                            if name == "env" && matches!(f.as_str(), "rtl" | "reduceMotion" | "reduceTransparency") =>
                        {
                            let slot = format!("env.{f}");
                            if !self.environment_slots.iter().any(|(name, _)| *name == slot) {
                                self.environment_slots.push((slot.clone(), l));
                            }
                            Expr::Ident(slot, l)
                        }
                        e => Expr::Field(Box::new(e), f, Some(field_location)),
                    };
                }
            } else if self.is_symbol("?.") {
                self.next();
                let field_location = self.loc();
                e = Expr::Field(Box::new(e), self.ident()?, Some(field_location));
            } else if self.is_symbol("[") {
                self.next();
                let i = self.expr()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(i));
            } else {
                return Ok(e);
            }
        }
    }

    fn color_arguments(args: Vec<Expr>, labels: Vec<Option<String>>, l: Location) -> Result<Vec<Expr>> {
        if labels.iter().all(Option::is_none) {
            return Ok(args);
        }
        let mut named: BTreeMap<&str, Expr> = BTreeMap::new();
        let mut out = Vec::new();
        for (a, label) in args.into_iter().zip(&labels) {
            match label.as_deref() {
                Some(label @ ("light" | "dark" | "opacity" | "alpha" | "setAlpha")) => {
                    let key = if label == "alpha" { "opacity" } else { label };
                    if named.insert(key, a).is_some() {
                        return Err(Self::error_at(format!("duplicate color() argument {key}:"), l));
                    }
                }
                Some(label) => {
                    return Err(Self::error_at(
                        format!("color() takes light:, dark:, opacity: and setAlpha:, not {label}:"),
                        l,
                    ));
                }
                None => out.push(a),
            }
        }
        if named.contains_key("opacity") && named.contains_key("setAlpha") {
            return Err(Self::error_at("color() takes opacity: or setAlpha:, not both", l));
        }
        for key in ["light", "dark", "opacity"] {
            if let Some(e) = named.remove(key) {
                out.push(e);
            }
        }
        if let Some(alpha) = named.remove("setAlpha") {
            out.push(Expr::List(vec![alpha]));
        }
        if out.len() > 3 {
            return Err(Self::error_at("too many color() arguments", l));
        }
        Ok(out)
    }

    fn primary(&mut self) -> Result<Expr> {
        self.nested(Self::primary_body)
    }

    fn primary_body(&mut self) -> Result<Expr> {
        let l = self.loc();
        match &self.tok().kind {
            TokenKind::Number(v, is_int) => {
                let (v, is_int) = (*v, *is_int);
                if let Some(value) = self.tok().integer_magnitude.and_then(|n| i64::try_from(n.get()).ok()) {
                    self.next();
                    return Ok(Expr::Literal(Value::Int(value)));
                }
                self.next();
                Ok(Expr::Literal(if is_int && v < 9e15 { Value::Int(v as i64) } else { Value::Double(v) }))
            }
            TokenKind::Pixels(v) => {
                let v = *v;
                self.next();
                Ok(Expr::Call(crate::syntax::PX_CALL.into(), vec![Expr::Literal(Value::Double(v))], l))
            }
            TokenKind::String(_) => self.string_literal(l),
            TokenKind::Ident(_) if self.is_qualified_call(0, false) && !self.is_method_call() => {
                let (name, args) = self.qualified_call()?;
                Ok(Expr::Call(name, args, l))
            }
            TokenKind::Ident(_) if self.is_symbol_at("=>", 1) => self.single_lambda(l),
            TokenKind::Symbol("(") if self.is_lambda_head() => self.lambda(l),
            TokenKind::Ident(_) => self.ident_expr(l),
            TokenKind::Symbol("$") => {
                self.next();
                Ok(Expr::Binding(self.ident()?, l))
            }
            TokenKind::Symbol(".") => self.enum_case(),
            TokenKind::Symbol("(") => {
                self.next();
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            TokenKind::Symbol("{") if self.is_symbol_at("...", 1) => {
                self.next();
                self.spread_record("}", l)
            }
            TokenKind::Symbol("[") => self.list_or_record(l),
            _ => Err(self.error("expected an expression")),
        }
    }

    #[inline(never)]
    fn string_literal(&mut self, l: Location) -> Result<Expr> {
        let TokenKind::String(s) = &self.tok().kind else { unreachable!() };
        if !s.as_bytes().contains(&OPEN.as_bytes()[0]) {
            let literal = Value::string(s);
            self.next();
            return Ok(Expr::Literal(literal));
        }
        let s = s.clone();
        let starts = self.tok().interpolations.clone();
        self.next();
        self.interpolate(&s, l, &starts)
    }

    #[inline(never)]
    fn single_lambda(&mut self, l: Location) -> Result<Expr> {
        let name = self.ident()?;
        self.next();
        Ok(Expr::Lambda(vec![name], Box::new(self.expr()?), l))
    }

    #[inline(never)]
    fn lambda(&mut self, l: Location) -> Result<Expr> {
        self.next();
        let mut params = Vec::new();
        while !self.is_symbol(")") {
            params.push(self.ident()?);
            if self.is_symbol(",") {
                self.next();
            }
        }
        self.next();
        self.next();
        Ok(Expr::Lambda(params, Box::new(self.expr()?), l))
    }

    #[inline(never)]
    fn ident_expr(&mut self, l: Location) -> Result<Expr> {
        let name = self.ident()?;
        if let Some(uses) = self.identifiers.as_mut() {
            uses[self.p - 1] = IdentifierUse::Value;
        }
        match name.as_str() {
            "true" => return Ok(Expr::Literal(Value::Bool(true))),
            "false" => return Ok(Expr::Literal(Value::Bool(false))),
            "nil" | "null" => return Ok(Expr::Literal(Value::Null)),
            "infinity" => return Ok(Expr::Literal(Value::string("infinity"))),
            _ => {}
        }
        if !self.is_symbol("(") {
            return Ok(Expr::Ident(name, l));
        }
        self.next();
        let mut args = Vec::new();
        let mut labels = Vec::new();
        while !self.is_symbol(")") {
            labels.push(self.take_label());
            args.push(self.expr()?);
            self.comma_or(")")?;
        }
        self.next();
        if name == "color" || name == "colour" {
            args = Self::color_arguments(args, labels, l)?;
        }
        Ok(Expr::Call(name, args, l))
    }

    #[inline(never)]
    fn enum_case(&mut self) -> Result<Expr> {
        let loc = self.loc();
        self.next();
        let name = self.ident()?;
        if !self.is_symbol("(") {
            return Ok(Expr::EnumCase(crate::syntax::CaseName { name, loc }));
        }
        self.next();
        let mut fields = vec![("case".to_string(), Expr::Literal(Value::string(&name)))];
        let mut position = 0;
        while !self.is_symbol(")") {
            let key = match self.take_label() {
                Some(label) => label,
                None => {
                    position += 1;
                    format!("_{}", position - 1)
                }
            };
            if fields.iter().any(|(k, _)| *k == key) {
                return Err(self.error(format!("duplicate argument {key}")));
            }
            fields.push((key, self.expr()?));
            if fields.len() > 16 {
                return Err(self.error("at most 16 arguments"));
            }
            self.comma_or(")")?;
        }
        self.next();
        Ok(Expr::Record(self.finished_list(fields)))
    }

    #[inline(never)]
    fn list_or_record(&mut self, l: Location) -> Result<Expr> {
        self.next();
        if self.is_symbol(":") {
            self.next();
            self.expect("]")?;
            return Ok(Expr::Record(Vec::new()));
        }
        if self.is_symbol("...") {
            return self.spread_record("]", l);
        }
        let mut items = Vec::new();
        let mut fields = Vec::new();
        let mut spread_parts = Vec::new();
        while !self.is_symbol("]") {
            if self.is_symbol("...") {
                if !items.is_empty() {
                    return Err(self.error("record spread cannot mix with list items"));
                }
                if !fields.is_empty() {
                    spread_parts.push(Expr::Record(std::mem::take(&mut fields)));
                }
                self.next();
                spread_parts.push(self.expr()?);
            } else {
                let first = self.expr()?;
                if self.is_symbol(":") {
                    if !items.is_empty() {
                        return Err(self.error("record fields cannot mix with list items"));
                    }
                    self.next();
                    let key = record_key(first, self)?;
                    fields.push((key, self.expr()?));
                } else {
                    if !spread_parts.is_empty() {
                        return Err(self.error("record spread entries need key: value"));
                    }
                    if !fields.is_empty() {
                        return Err(self.error("record fields cannot mix with list items"));
                    }
                    items.push(first);
                }
            }
            self.comma_or("]")?;
        }
        self.next();
        if !spread_parts.is_empty() {
            if !fields.is_empty() {
                spread_parts.push(Expr::Record(fields));
            }
            return Ok(Expr::Call("$mergeRecord".into(), spread_parts, l));
        }
        if !fields.is_empty() && items.is_empty() {
            return Ok(Expr::Record(self.finished_list(fields)));
        }
        Ok(Expr::List(items))
    }

    #[inline(never)]
    fn spread_record(&mut self, closing: &str, l: Location) -> Result<Expr> {
        let mut parts = Vec::new();
        let mut fields = Vec::new();
        while !self.is_symbol(closing) {
            if self.is_symbol("...") {
                if !fields.is_empty() {
                    parts.push(Expr::Record(std::mem::take(&mut fields)));
                }
                self.next();
                parts.push(self.expr()?);
            } else {
                let first = self.expr()?;
                self.expect(":")?;
                let key = record_key(first, self)?;
                fields.push((key, self.expr()?));
            }
            self.comma_or(closing)?;
        }
        self.next();
        if !fields.is_empty() {
            parts.push(Expr::Record(fields));
        }
        if parts.is_empty() || parts.len() > 16 {
            return Err(self.error("record spread needs 1…16 segments"));
        }
        Ok(Expr::Call("$mergeRecord".into(), parts, l))
    }

    fn is_method_call(&self) -> bool {
        let TokenKind::Ident(base) = &self.tok().kind else { return false };
        if self.imports.contains(base) || self.module_aliases.contains(base) || self.enum_names.contains(base) {
            return false;
        }
        match self.tokens.get(self.p + 2) {
            Some(Token { kind: TokenKind::Ident(f), .. }) => is_named(f),
            _ => false,
        }
    }

    fn is_lambda_head(&self) -> bool {
        let mut k = 1;
        while self.p + k < self.tokens.len() {
            if self.is_symbol_at(")", k) {
                return self.is_symbol_at("=>", k + 1);
            }
            if !matches!(self.tokens[self.p + k].kind, TokenKind::Ident(_)) {
                return false;
            }
            k += 1;
            if self.is_symbol_at(",", k) {
                k += 1;
            } else if !self.is_symbol_at(")", k) {
                return false;
            }
        }
        false
    }

    fn interpolate(&mut self, s: &str, l: Location, starts: &[Location]) -> Result<Expr> {
        if !s.contains(OPEN) {
            return Ok(Expr::Literal(Value::string(s)));
        }
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut code = String::new();
        let mut in_code = false;
        let mut segment = 0;
        for ch in s.chars() {
            let mut buffer = [0; 4];
            let text: &str = ch.encode_utf8(&mut buffer);
            if text == OPEN {
                if !literal.is_empty() {
                    parts.push(Expr::Literal(Value::string(&std::mem::take(&mut literal))));
                }
                in_code = true;
            } else if text == CLOSE {
                let start = starts.get(segment).copied().unwrap_or(l);
                segment += 1;
                let mut lexer = Lexer::new(&code, start.offset, start.line);
                lexer.col = start.column;
                lexer.collect_warnings = self.collect_warnings;
                let mut sub = Parser::new(lexer.tokens()?, false);
                sub.collect_warnings = self.collect_warnings;
                sub.imports = self.imports.clone();
                sub.module_aliases = self.module_aliases.clone();
                sub.enum_names = self.enum_names.clone();
                sub.depth = self.depth;
                sub.environment_slots = self.environment_slots.clone();
                parts.push(sub.expr()?);
                if !sub.at_eof() {
                    return Err(sub.error("bad interpolation"));
                }
                self.warnings.append(&mut lexer.warnings);
                self.warnings.append(&mut sub.warnings);
                self.environment_slots = sub.environment_slots;
                code.clear();
                in_code = false;
            } else if in_code {
                code.push(ch);
            } else {
                literal.push(ch);
            }
        }
        if !literal.is_empty() {
            parts.push(Expr::Literal(Value::string(&literal)));
        }
        Ok(Expr::Interpolation(parts))
    }

    fn type_name(&mut self) -> Result<LoomType> {
        self.nested(|parser| {
            let declared = if parser.is_symbol("[") {
                parser.next();
                let element = parser.type_name()?;
                let declared = if parser.is_symbol(":") {
                    parser.next();
                    LoomType::Dictionary(element.into(), parser.type_name()?.into())
                } else {
                    LoomType::List(element.into())
                };
                parser.expect("]")?;
                declared
            } else {
                let mut name = parser.ident()?;
                if parser.module_aliases.contains(&name) && parser.is_symbol(".") && parser.peek_ident(1).is_some() {
                    parser.next();
                    name.push('.');
                    name += &parser.ident()?;
                }
                LoomType::Named(name)
            };
            if parser.is_symbol("?") {
                parser.next();
                return Ok(LoomType::Optional(declared.into()));
            }
            Ok(declared)
        })
    }

    fn type_declaration(&mut self, is_enum: bool, loc: Location) -> Result<TypeDeclaration> {
        self.expect("{")?;
        let mut fields = BTreeMap::new();
        let mut cases = BTreeSet::new();
        let mut ordered = Vec::new();
        let mut payloads = BTreeMap::new();
        let what = if is_enum { "case" } else { "field" };
        while !self.is_symbol("}") {
            let location = self.loc();
            let name = self.ident()?;
            if !cases.insert(name.clone()) {
                return Err(Self::error_at(format!("duplicate {what} {name}"), location));
            }
            ordered.push(name.clone());
            if !is_enum {
                self.expect(":")?;
                fields.insert(name, self.type_name()?);
            } else if self.is_symbol("(") {
                self.next();
                payloads.insert(name, self.type_name()?);
                self.expect(")")?;
            }
            self.comma_or("}")?;
        }
        self.next();
        if cases.is_empty() {
            return Err(self.error(format!("a type must declare at least one {what}")));
        }
        let shape = if is_enum { TypeShape::Enumeration(cases) } else { TypeShape::Record(fields) };
        Ok(TypeDeclaration { shape, loc, payloads, ordered_cases: if is_enum { ordered } else { Vec::new() } })
    }
}

fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    Expr::Binary(op, Box::new(lhs), Box::new(rhs))
}

fn furthest(failures: Vec<CompileError>) -> CompileError {
    let mut failures = failures.into_iter();
    let mut best = failures.next().expect("at least one failure");
    for failure in failures {
        if (failure.line, failure.column) > (best.line, best.column) {
            best = failure;
        }
    }
    best
}

fn read(name: &str, index: &Option<Expr>, field: &Option<String>, l: Location, field_location: Location) -> Expr {
    let mut e = Expr::Ident(name.to_owned(), l);
    if let Some(i) = index {
        e = Expr::Index(Box::new(e), Box::new(i.clone()));
    }
    if let Some(f) = field {
        e = Expr::Field(Box::new(e), f.clone(), Some(field_location));
    }
    e
}

fn after_await(mut awaited: Vec<Stmt>, change: Stmt) -> Stmt {
    if awaited.is_empty() {
        return change;
    }
    awaited.push(change);
    Stmt::IfElse(Expr::Literal(Value::Bool(true)), awaited, Vec::new())
}

fn store(name: String, index: Option<Expr>, field: Option<String>, value: Expr, l: Location) -> Stmt {
    match (index, field) {
        (None, None) => Stmt::Assign(name, value, l),
        (Some(i), None) => Stmt::SetIndex(name, i, value, l),
        (index, Some(f)) => Stmt::SetField(name, index, f, value, l),
    }
}
