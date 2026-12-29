#![forbid(unsafe_code)]

mod binary;
pub mod command;
mod builtins;
mod color;
mod date;
mod document;
pub mod documentation;
mod expr;
pub mod host;
pub mod json;
pub mod language;
mod limits;
mod number;
mod ops;
mod prune;
mod record;
mod standard;
mod value;
mod view;
pub mod vm;

pub use color::ColorRef;
pub use document::{
    Action, ActionOp, AwaitBranch, AwaitSite, Change, Document, Extra, FirstValue, Handler, Node, NodeKind, Overlap,
    Prop, PropKey, PropValue, Source, StateSlot, TimerTarget,
};
pub use expr::{CALL_DEPTH_LIMIT, Expr, Instr, SlotField};
pub use loom_numbers::BinaryOp;
pub use number::{description as double_description, double_text, parse_double, parse_int};
pub use ops::{Builtin, EachOp, TimerKind, UnaryOp};
pub use record::{Record, Shape};
pub use value::{LongList, Value};

mod codegen;
pub mod contract;
pub mod dump;
mod error;
pub mod features;
pub mod formatter;
mod lexer;
pub mod libraries;
mod parser;
pub mod screen_build;
pub mod service;
mod skin;
pub use skin::{layer_contract, probe_declarations};
pub mod edit;
pub mod fixture;
pub mod source_index;
pub mod shader;
pub mod syntax;
mod text;

pub use codegen::{
    Compiled, ComponentCall, DebugSymbols, DocumentFunction, ExpressionSymbol, ModuleSource, Prelude, Resolver, SourceSite, builtin_module,
};
pub use error::{CompileError, Edit, Fix, TypeCompletion, excerpt};
pub use lexer::{Lexer, SyntaxScan, Token, TokenKind};
pub use parser::{Parser, parse, syntax_errors};
pub use text::{diagnostic_ranges, error_range, is_mark, utf16_column};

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
    codegen::contract(source, options, None)
}

pub fn compile(source: &str, options: &Options) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, false, None, None, None, codegen::Capture::Document)
}

pub type SourceMap = std::collections::BTreeMap<i32, std::ops::Range<u64>>;

pub fn compile_with_source_map(
    source: &str,
    options: &Options,
    resources: Option<Resources<'_>>,
    performance_checks: bool,
) -> Result<(Compiled, SourceMap), CompileError> {
    let mut map = SourceMap::new();
    let compiled = codegen::compile(source, options, performance_checks, None, resources, None, codegen::Capture::SourceMap(&mut map))?;
    Ok((compiled, map))
}

pub fn compile_with_symbols(
    source: &str,
    options: &Options,
    resources: Resources<'_>,
    binary_assets: BinaryAssets<'_>,
) -> Result<Compiled, CompileError> {
    let mut map = SourceMap::new();
    let capture = codegen::Capture::SourceMap(&mut map);
    codegen::compile(source, options, false, None, Some(resources), Some(binary_assets), capture)
}

pub fn compile_with_performance_checks(source: &str, options: &Options) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, true, None, None, None, codegen::Capture::Document)
}

#[derive(Clone, Debug, Default)]
pub struct ThemeVocabulary {
    pub colors: std::collections::BTreeSet<String>,
    pub fonts: std::collections::BTreeSet<String>,
}

pub fn compile_with_theme(
    source: &str,
    options: &Options,
    theme: &ThemeVocabulary,
    performance_checks: bool,
) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, performance_checks, Some(theme), None, None, codegen::Capture::Document)
}

pub type Resources<'a> = &'a dyn Fn(&str) -> Option<String>;

pub type BinaryAssets<'a> = &'a dyn Fn(&str, Option<&str>) -> Result<Vec<u8>, String>;

pub fn check(source: &str, options: &Options, on_parsed: &mut dyn FnMut()) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, true, None, None, None, codegen::Capture::Check(on_parsed))
}

pub fn check_with_assets(
    source: &str,
    options: &Options,
    resources: Resources<'_>,
    binary_assets: BinaryAssets<'_>,
    on_parsed: &mut dyn FnMut(),
) -> Result<Compiled, CompileError> {
    check_with_assets_and_theme(source, options, resources, binary_assets, None, on_parsed)
}

pub fn check_with_assets_and_theme(
    source: &str,
    options: &Options,
    resources: Resources<'_>,
    binary_assets: BinaryAssets<'_>,
    theme: Option<&ThemeVocabulary>,
    on_parsed: &mut dyn FnMut(),
) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, true, theme, Some(resources), Some(binary_assets), codegen::Capture::Check(on_parsed))
}

pub fn compile_with_assets(
    source: &str,
    options: &Options,
    resources: Resources<'_>,
    binary_assets: BinaryAssets<'_>,
    theme: Option<&ThemeVocabulary>,
    performance_checks: bool,
) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, performance_checks, theme, Some(resources), Some(binary_assets), codegen::Capture::Document)
}

pub fn compile_with_resources(
    source: &str,
    options: &Options,
    resources: Resources<'_>,
    theme: Option<&ThemeVocabulary>,
    performance_checks: bool,
) -> Result<Compiled, CompileError> {
    codegen::compile(source, options, performance_checks, theme, Some(resources), None, codegen::Capture::Document)
}

pub fn contract_with_resources(
    source: &str,
    options: &Options,
    resources: Resources<'_>,
) -> Result<contract::Contract, CompileError> {
    codegen::contract(source, options, Some(resources))
}
