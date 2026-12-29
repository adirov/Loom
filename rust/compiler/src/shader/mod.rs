mod embed;
pub use embed::{build as build_metal, diagnostic, embed_library, metal_source};
mod check;
mod lexer;
mod parser;

use loom_shader_program::{Kind, Scalar, Type};
pub use parser::parse;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    pub loc: Location,
}

impl Location {
    fn error(self, message: impl Into<String>) -> Error {
        Error { message: message.into(), loc: self }
    }
}

type Result<T> = std::result::Result<T, Error>;
pub type Id = usize;

#[derive(Debug)]
pub struct Syntax<'a> {
    pub items: Vec<Item<'a>>,
    pub statements: Vec<Statement<'a>>,
    pub expressions: Vec<Expression<'a>>,
}

#[derive(Debug)]
pub enum Item<'a> {
    Function { returns: &'a str, name: &'a str, params: Vec<Parameter<'a>>, body: Vec<Id>, loc: Location },
    Entry { kind: Kind, name: &'a str, body: Vec<Id>, loc: Location },
    Constant(Id),
}

#[derive(Debug)]
pub struct Parameter<'a> {
    pub ty: &'a str,
    pub reference: bool,
    pub name: &'a str,
    pub loc: Location,
}

#[derive(Debug)]
pub struct Declaration<'a> {
    pub name: &'a str,
    pub size: Option<Id>,
    pub value: Option<Id>,
    pub loc: Location,
}

#[derive(Debug)]
pub struct Statement<'a> {
    pub loc: Location,
    pub kind: Stmt<'a>,
}

#[derive(Debug)]
pub enum Stmt<'a> {
    Block(Vec<Id>),
    Declare(&'a str, bool, Vec<Declaration<'a>>),
    Assign(Id, &'a str, Id),
    Step(Id, i32),
    Branch(Id, Id, Option<Id>),
    Loop { initial: Id, condition: Id, step: Id, body: Id },
    Return(Option<Id>),
    Break,
    Continue,
    Empty,
}

#[derive(Debug)]
pub struct Expression<'a> {
    pub loc: Location,
    pub kind: Expr<'a>,
}

#[derive(Debug)]
pub enum Expr<'a> {
    Int(u32, bool),
    Float(f64),
    Name(&'a str),
    List(Vec<Id>),
    Call(&'a str, Vec<Id>),
    Method(Id, &'a str, Vec<Id>),
    Member(Id, &'a str),
    Index(Id, Id),
    Unary(&'a str, Id),
    Binary(&'a str, Id, Id),
    Ternary(Id, Id, Id),
}

fn entry_kind(n: &str) -> Option<Kind> {
    let name = n.strip_prefix("LOOM_")?;
    Kind::ALL.into_iter().find(|k| k.macro_name() == name)
}

fn type_name(name: &str) -> Option<Type> {
    for (base, scalar) in [
        ("float", Scalar::Float),
        ("half", Scalar::Float),
        ("uint", Scalar::Uint),
        ("int", Scalar::Int),
        ("bool", Scalar::Bool),
    ] {
        if let Some(tail) = name.strip_prefix(base) {
            return match tail.as_bytes() {
                [] => Some(Type::vector(scalar, 1)),
                [d @ b'2'..=b'4'] => Some(Type::vector(scalar, d - b'0')),
                [a @ b'2'..=b'4', b'x', b] if a == b && scalar == Scalar::Float => Some(Type::matrix(a - b'0')),
                _ => None,
            };
        }
    }
    None
}

pub fn compile(source: &str, name: &str) -> Result<loom_shader_program::Program> {
    measured(source, name).map(|(program, _)| program)
}

pub(crate) fn measured(source: &str, name: &str) -> Result<(loom_shader_program::Program, Option<Location>)> {
    check::program(&parse(source)?, name)
}

pub fn program_value(program: &loom_shader_program::Program) -> std::result::Result<crate::Value, String> {
    fn convert(v: loom_shader_program::Value<'_>) -> crate::Value {
        use crate::{Record, Value};
        use loom_shader_program::Value as Input;
        match v {
            Input::Null => Value::Null,
            Input::Int(i) => Value::Int(i),
            Input::Bool(b) => Value::Bool(b),
            Input::String(s) => Value::string(s),
            Input::Double(d) => Value::Double(d),
            Input::List(items) => Value::list(items.into_iter().map(convert).collect()),
            Input::Record(fields) => {
                Value::Record(Record::from_pairs(fields.into_iter().map(|(k, v)| (k.into(), convert(v)))))
            }
        }
    }
    program.value().map(convert)
}
