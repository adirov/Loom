pub mod expression;
use crate::{CompileError, Lexer, Parser, Token, TokenKind, syntax::Expr};
use std::collections::HashSet;

pub const COMMANDS: &[&str] = &[
    "scenario",
    "set",
    "tap",
    "select",
    "menu",
    "type",
    "focus",
    "key",
    "scroll",
    "swipe",
    "move",
    "handle",
    "advance",
    "expect",
    "expectEvent",
    "expectCall",
];

#[derive(Debug)]
pub struct Step {
    pub name: String,
    pub line: u32,
    pub arguments: Vec<(Option<String>, Expr)>,
}

#[derive(Debug)]
pub struct Block {
    pub name: String,
    pub line: u32,
    pub steps: Vec<Step>,
}

struct Cursor {
    tokens: Vec<Token>,
    pos: usize,
}

impl Cursor {
    fn token(&self) -> &Token {
        &self.tokens[self.pos]
    }
    fn error(&self, text: impl Into<String>) -> CompileError {
        let loc = self.token().loc;
        CompileError::new(text, loc.line, loc.column)
    }
    fn name(&mut self) -> Result<String, CompileError> {
        let TokenKind::Ident(name) = &self.token().kind else {
            return Err(self.error("expected identifier"));
        };
        let name = name.clone();
        self.pos += 1;
        Ok(name)
    }

    fn step(&mut self, keyword: &str) -> Result<Step, CompileError> {
        let start = self.pos;
        let line = self.token().loc.line;
        let name = self.name()?;
        if self.token().kind != TokenKind::Symbol("(") {
            if matches!(
                name.as_str(),
                "let" | "var" | "if" | "for" | "while" | "func" | "else"
            ) {
                return Err(self.error(format!("a {keyword} takes only command calls such as set(…), tap(…) and expect(…); `{name}` is not supported. Write the value inside expect(…), for example expect(count(state(\"items\")) == 3)")));
            }
            return Err(self.error(format!("expected '(' after {name}: each step of a {keyword} is a command call such as tap(\"id\") or expect(…)")));
        }
        self.pos += 1;
        let mut depth = 0usize;
        let mut starts_argument = true;
        let mut labels = Vec::new();
        let mut seen = HashSet::new();
        while self.token().kind != TokenKind::Eof {
            if depth == 0 && self.token().kind == TokenKind::Symbol(")") {
                self.pos += 1;
                break;
            }
            if starts_argument {
                let label = match &self.token().kind {
                    TokenKind::Ident(label)
                        if self
                            .tokens
                            .get(self.pos + 1)
                            .is_some_and(|t| t.kind == TokenKind::Symbol(":")) =>
                    {
                        Some(label.clone())
                    }
                    _ => None,
                };
                if let Some(label) = &label
                    && !seen.insert(loom_strings::canonical(label).into_owned())
                {
                    self.pos += 2;
                    return Err(self.error(format!("duplicate argument {label}")));
                }
                labels.push(label);
            }
            starts_argument = false;
            match self.token().kind {
                TokenKind::Symbol("(" | "[" | "{") => depth += 1,
                TokenKind::Symbol(")" | "]" | "}") => depth = depth.saturating_sub(1),
                TokenKind::Symbol(",") if depth == 0 => starts_argument = true,
                _ => {}
            }
            self.pos += 1;
        }
        let mut tokens = self.tokens[start..self.pos].to_vec();
        tokens[0].kind = TokenKind::Ident("fixtureArguments".into());
        let mut end = self.token().clone();
        end.kind = TokenKind::Eof;
        tokens.push(end);
        let Expr::Call(_, args, _) = Parser::new(tokens, false).expr()? else {
            return Err(self.error("expected command arguments"));
        };
        if labels.len() != args.len() {
            return Err(self.error("expected ',' or ')'"));
        }
        Ok(Step {
            name,
            line,
            arguments: labels.into_iter().zip(args).collect(),
        })
    }
}

pub fn parse(source: &str, keyword: &str) -> Result<Vec<Block>, CompileError> {
    let mut cursor = Cursor {
        tokens: Lexer::new(source, 0, 1).tokens()?,
        pos: 0,
    };
    let mut blocks = Vec::new();
    let mut names = HashSet::new();
    while cursor.token().kind != TokenKind::Eof {
        let line = cursor.token().loc.line;
        if cursor.name()? != keyword {
            return Err(cursor.error(format!("expected {keyword}")));
        }
        let name = match &cursor.token().kind {
            TokenKind::String(s) if !s.is_empty() => s.clone(),
            _ => return Err(cursor.error("expected a quoted name")),
        };
        if !names.insert(loom_strings::canonical(&name).into_owned()) {
            return Err(cursor.error(format!("duplicate {keyword} {name}")));
        }
        cursor.pos += 1;
        if cursor.token().kind != TokenKind::Symbol("{") {
            return Err(cursor.error("expected '{'"));
        }
        cursor.pos += 1;
        let mut steps = Vec::new();
        while cursor.token().kind != TokenKind::Symbol("}") {
            steps.push(cursor.step(keyword)?)
        }
        cursor.pos += 1;
        blocks.push(Block { name, line, steps });
    }
    Ok(blocks)
}

pub fn check(block: &Block) -> impl Iterator<Item = (u32, String)> + '_ {
    block.steps.iter().enumerate().filter_map(|(i, step)| {
        let name = step.name.as_str();
        if matches!(name, "fixture" | "scenario") {
            (i != 0).then(|| {
                (
                    step.line,
                    format!("{name} must be the first step of a test"),
                )
            })
        } else if !COMMANDS.contains(&name) {
            Some((
                step.line,
                format!(
                    "unknown test command {name}; commands: {}",
                    COMMANDS.join(", ")
                ),
            ))
        } else {
            None
        }
    })
}
