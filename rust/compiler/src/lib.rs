#![forbid(unsafe_code)]

mod binary;
mod builtins;
mod color;
mod date;
mod document;
mod expr;
mod host;
mod json;
mod limits;
mod number;
mod ops;
mod prune;
mod record;
mod regex;
mod standard;
mod value;
mod view;
mod vm;

pub use color::ColorRef;
pub use document::{
    Action, ActionOp, AwaitBranch, AwaitSite, Change, Document, Extra, FirstValue, Handler, Node, NodeKind, Overlap,
    Prop, PropKey, PropValue, Source, StateSlot, TimerTarget,
};
pub use expr::{CALL_DEPTH_LIMIT, Expr, Instr, SlotField};
pub use number::{double_text, parse_double, parse_int};
pub use ops::{BinaryOp, Builtin, EachOp, TimerKind, UnaryOp};
pub use record::{Record, Shape};
pub use value::{LongList, Value};

mod codegen;
pub mod contract;
pub mod dump;
mod error;
pub mod features;
mod lexer;
pub mod libraries;
mod parser;
pub mod syntax;
mod text;

pub use codegen::{Compiled, ModuleSource, Prelude, Resolver};
pub use error::{CompileError, excerpt};
pub use lexer::{Lexer, Token, TokenKind};
pub use parser::{Parser, parse, syntax_errors};
pub use text::utf16_column;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trust {
    Untrusted,
    User,
    App,
}

impl Trust {
    fn name(self) -> &'static str {
        match self {
            Self::Untrusted => "untrusted",
            Self::User => "user",
            Self::App => "app",
        }
    }
}

pub struct Options<'a> {
    pub trust: Trust,
    pub prelude: Option<&'a Prelude>,
    pub libraries: &'a libraries::Libraries,
    pub resolver: Option<Resolver<'a>>,
    pub source_id: Option<&'a str>,
    pub lints: bool,
    pub pixels: bool,
}

pub fn contract(source: &str, options: &Options) -> Result<contract::Contract, CompileError> {
    codegen::contract(source, options)
}

pub fn compile(source: &str, options: &Options) -> Result<Compiled, CompileError> {
    codegen::compile(source, options)
}
