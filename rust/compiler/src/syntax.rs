use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use crate::{BinaryOp, TimerKind, UnaryOp, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Location {
    pub line: u32,
    pub column: u32,
    pub offset: u64,
}

pub const PX_CALL: &str = "#px";

#[derive(Clone, Debug)]
pub struct CaseName {
    pub name: String,
    pub loc: Location,
}

impl CaseName {
    pub fn as_str(&self) -> &str {
        &self.name
    }
}

impl std::ops::Deref for CaseName {
    type Target = str;
    fn deref(&self) -> &str {
        &self.name
    }
}

impl PartialEq<str> for CaseName {
    fn eq(&self, other: &str) -> bool {
        self.name == other
    }
}

impl fmt::Display for CaseName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl From<&str> for CaseName {
    fn from(name: &str) -> Self {
        Self { name: name.into(), loc: Location::default() }
    }
}

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(Value),
    Ident(String, Location),
    Binding(String, Location),
    EnumCase(CaseName),
    Interpolation(Vec<Expr>),
    List(Vec<Expr>),
    Record(Vec<(String, Expr)>),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String, Option<Location>),
    Index(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>, Location),
    Lambda(Vec<String>, Box<Expr>, Location),
    Await { name: String, args: Vec<Expr>, timeout: Option<Box<Expr>>, loc: Location },
}

#[derive(Clone, Debug)]
pub enum TimerBinding {
    Discard,
    Local { name: String, mutable: bool },
    Assign(String),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Assign(String, Expr, Location),
    Compound(String, BinaryOp, Expr, Location),
    Toggle(String, Location),
    Append(String, Expr, Location),
    Remove(String, Expr, Location),
    SetField(String, Option<Expr>, String, Expr, Location),
    SetIndex(String, Expr, Expr, Location),
    Emit(String, Vec<Expr>, Location),
    Animate(f64, Vec<Stmt>),
    Timer { kind: TimerKind, key: Option<Expr>, delay: Expr, binding: TimerBinding, body: Vec<Stmt>, loc: Location },
    CancelTimer(String, Location),
    IfElse(Expr, Vec<Stmt>, Vec<Stmt>),
    Host(String, Vec<Expr>, Location),
    Local { name: String, value: Expr, mutable: bool, loc: Location, declared: Option<LoomType> },
    Await { name: String, args: Vec<Expr>, timeout: Option<Expr>, loc: Location },
    ForEach { item: String, index: Option<String>, items: Expr, body: Vec<Stmt>, loc: Location },
    TryCatch { body: Vec<Stmt>, error: Option<String>, catch_body: Vec<Stmt>, loc: Location },
    CallAction { name: String, args: Vec<Expr>, loc: Location },
    Return(Option<Expr>, Location),
}

#[derive(Clone, Debug)]
pub enum ArgValue {
    Expr(Expr),
    Action(Vec<Stmt>),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub loc: Option<Location>,
    pub label: Option<String>,
    pub value: ArgValue,
}

#[derive(Clone, Debug)]
pub struct Modifier {
    pub name: String,
    pub args: Vec<Arg>,
    pub loc: Location,
    pub views: Option<Vec<View>>,
}

#[derive(Clone, Debug)]
pub enum View {
    Call {
        name: String,
        args: Vec<Arg>,
        children: Option<Vec<View>>,
        trailing_action: Option<Vec<Stmt>>,
        modifiers: Vec<Modifier>,
        loc: Location,
    },
    Conditional(Expr, Vec<View>, Option<Vec<View>>),
    ForEach {
        inline: bool,
        item: String,
        index: Option<String>,
        items: Expr,
        key: Option<Expr>,
        body: Vec<View>,
        modifiers: Vec<Modifier>,
        loc: Location,
    },
    Local(String, Expr, Location, Option<LoomType>),
    Content,
    Slot(String, Vec<Expr>, Option<Vec<View>>, Location),
}

#[derive(Clone, Debug)]
pub struct Component {
    pub loc: Location,
    pub name: String,
    pub params: Vec<(String, Option<Expr>)>,
    pub body: Vec<View>,
    pub param_types: BTreeMap<String, LoomType>,
}

#[derive(Clone, Debug)]
pub struct ActionFunction {
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub is_async: bool,
    pub loc: Location,
}

impl ActionFunction {
    pub fn is_single_call(&self) -> bool {
        !self.is_async && matches!(self.body.as_slice(), [Stmt::Host(..) | Stmt::CallAction { .. }])
    }
}

#[derive(Clone, Debug)]
pub struct PureBinding {
    pub name: String,
    pub declared: Option<LoomType>,
    pub value: Expr,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct PureFunction {
    pub name: String,
    pub params: Vec<String>,
    pub body: std::rc::Rc<Expr>,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct Handler {
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub exclusive: bool,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub slot: String,
    pub call: String,
    pub args: Vec<Expr>,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct Meta {
    pub key: String,
    pub value: Expr,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct Shader {
    pub name: String,
    pub source: String,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub keyword: String,
    pub name: String,
    pub args: Vec<Arg>,
    pub loc: Location,
}

#[derive(Clone, Debug)]
pub struct ModuleImport {
    pub path: String,
    pub alias: Option<String>,
    pub loc: Location,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum LoomType {
    Named(String),
    List(Arc<LoomType>),
    Dictionary(Arc<LoomType>, Arc<LoomType>),
    Optional(Arc<LoomType>),
    Null,
    Unknown,
}

impl LoomType {
    pub const BUILTINS: &[&str] =
        &["string", "int", "double", "number", "bool", "value", "any", "record", "date", "fn", "px"];

    pub fn is_builtin(name: &str) -> bool {
        LoomType::BUILTINS.contains(&name)
    }

    pub fn unwrapped(&self) -> &LoomType {
        match self {
            LoomType::Optional(wrapped) => wrapped,
            other => other,
        }
    }

    pub fn iterated(&self) -> Option<&LoomType> {
        match self.unwrapped() {
            LoomType::List(element) => Some(element),
            _ => None,
        }
    }

    pub fn element(&self) -> Option<&LoomType> {
        match self.unwrapped() {
            LoomType::List(element) | LoomType::Dictionary(_, element) => Some(element),
            _ => None,
        }
    }
}

pub(crate) fn display_name(name: &str) -> &str {
    name.strip_prefix('@').and_then(|s| s.split_once('.')).map_or(name, |(_, short)| short)
}

impl LoomType {
    pub(crate) fn beside(&self, expected: &Self) -> String {
        let actual = self.to_string();
        if actual == expected.to_string() { format!("a different {actual}") } else { actual }
    }
}

impl fmt::Display for LoomType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoomType::Named(name) => f.write_str(display_name(name)),
            LoomType::List(element) => write!(f, "[{element}]"),
            LoomType::Dictionary(key, value) => write!(f, "[{key}: {value}]"),
            LoomType::Optional(wrapped) => write!(f, "{wrapped}?"),
            LoomType::Unknown => f.write_str("unknown"),
            LoomType::Null => f.write_str("nil"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FunctionTypes {
    pub parameters: BTreeMap<String, LoomType>,
    pub result: Option<LoomType>,
    pub generics: BTreeSet<String>,
}

impl FunctionTypes {
    pub fn is_higher_order(&self) -> bool {
        self.parameters.values().any(|t| *t == LoomType::Named("fn".into()))
    }
}

#[derive(Clone, Debug)]
pub enum TypeShape {
    Record(BTreeMap<String, LoomType>),
    Enumeration(BTreeSet<String>),
}

#[derive(Clone, Debug)]
pub struct TypeDeclaration {
    pub shape: TypeShape,
    pub loc: Location,
    pub payloads: BTreeMap<String, LoomType>,
    pub ordered_cases: Vec<String>,
}

impl TypeDeclaration {
    pub fn bare_cases(&self) -> impl Iterator<Item = &String> {
        self.ordered_cases.iter().filter(|c| !self.payloads.contains_key(*c))
    }
}

#[derive(Clone, Debug, Default)]
pub struct FileAst {
    pub spans: BTreeMap<u64, u64>,
    pub imports: BTreeSet<String>,
    pub requirements: Vec<(String, Location)>,
    pub module_imports: Vec<ModuleImport>,
    pub constant_names: BTreeSet<String>,
    pub types: BTreeMap<String, std::rc::Rc<TypeDeclaration>>,
    pub state_types: BTreeMap<String, LoomType>,
    pub function_types: BTreeMap<String, FunctionTypes>,
    pub func_bindings: BTreeMap<String, std::rc::Rc<[PureBinding]>>,
    pub handlers: Vec<Handler>,
    pub sources: Vec<Source>,
    pub meta: Vec<Meta>,
    pub shaders: Vec<Shader>,
    pub title: String,
    pub state: Vec<(String, Expr, Location)>,
    pub components: BTreeMap<String, std::rc::Rc<Component>>,
    pub functions: Vec<PureFunction>,
    pub action_readings: BTreeMap<String, ActionFunction>,
    pub action_functions: BTreeMap<String, ActionFunction>,
    pub voxels: Vec<Asset>,
    pub game_assets: Vec<Asset>,
    pub roots: Vec<View>,
}

pub(crate) fn contains_await(e: &Expr) -> bool {
    match e {
        Expr::Await { .. } => true,
        Expr::Literal(_) | Expr::Ident(..) | Expr::Binding(..) | Expr::EnumCase(_) => false,
        Expr::Interpolation(parts) | Expr::List(parts) => parts.iter().any(contains_await),
        Expr::Record(fields) => fields.iter().any(|f| contains_await(&f.1)),
        Expr::Unary(_, x) | Expr::Field(x, _, _) | Expr::Lambda(_, x, _) => contains_await(x),
        Expr::Binary(_, a, b) | Expr::Index(a, b) => contains_await(a) || contains_await(b),
        Expr::Ternary(c, a, b) => contains_await(c) || contains_await(a) || contains_await(b),
        Expr::Call(_, args, _) => args.iter().any(contains_await),
    }
}

impl Expr {
    pub(crate) fn contains_lambda(&self) -> bool {
        match self {
            Self::Lambda(..) => true,
            Self::Literal(..) | Self::EnumCase(..) | Self::Binding(..) | Self::Ident(..) => false,
            Self::List(parts) | Self::Interpolation(parts) | Self::Call(_, parts, _) => {
                parts.iter().any(Self::contains_lambda)
            }
            Self::Record(fields) => fields.iter().any(|(_, v)| v.contains_lambda()),
            Self::Await { args, timeout, .. } => {
                args.iter().any(Self::contains_lambda) || timeout.as_deref().is_some_and(Self::contains_lambda)
            }
            Self::Unary(_, v) | Self::Field(v, _, _) => v.contains_lambda(),
            Self::Binary(_, a, b) | Self::Index(a, b) => a.contains_lambda() || b.contains_lambda(),
            Self::Ternary(a, b, c) => a.contains_lambda() || b.contains_lambda() || c.contains_lambda(),
        }
    }
}
