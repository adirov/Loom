#![forbid(unsafe_code)]

mod coding;
mod cpu;
mod emit;
pub use cpu::{Coverage, Detail, Machine, PlacedLayer, Placement, Quad, Sampler, Target};
mod validate;
mod wire;
mod words;
mod work;

pub use coding::Value;

pub type Result<T> = std::result::Result<T, String>;

pub mod limits {
    pub const ARRAY_LENGTH: usize = 256;
    pub const LOOP_ITERATIONS: usize = 1024;
    pub const NESTED_ITERATIONS: usize = 65_536;
    pub const FUNCTIONS: usize = 128;
    pub const LOCALS: usize = 1024;
    pub const NODES: usize = 200_000;
    pub const DEPTH: usize = 64;
}

macro_rules! tags {
    ($name:ident { $($variant:ident $(=> $text:literal)?),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            fn decode(i: i64, error: &str) -> Result<Self> {
                usize::try_from(i).ok().and_then(|i| Self::ALL.get(i)).copied().ok_or_else(|| error.into())
            }
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => tags!(@name $variant $($text)?)),+ }
            }
        }
    };
    (@name $variant:ident $text:literal) => { $text };
    (@name $variant:ident) => { stringify!($variant) };
}

tags!(Scalar { Float => "float", Int => "int", Uint => "uint", Bool => "bool" });
tags!(Input {
    Position => "position", Color => "color", Size => "size", Time => "time", Scale => "scale",
    TargetSize => "targetSize", InstanceUv => "instanceUV", InstanceCellUv => "instanceCellUV",
    InstanceOpacity => "instanceOpacity", InstanceCell => "instanceCell", InstanceIndex => "instanceIndex",
    InstanceArgs => "instanceArgs", InstanceCellRect => "instanceCellRect", InstanceCellBox => "instanceCellBox",
    SurfaceWorld => "surfaceWorld", SurfaceNormal => "surfaceNormal", SurfaceColor => "surfaceColor",
    SurfaceView => "surfaceView", SurfaceScreen => "surfaceScreen", Camera => "camera", Light => "light",
    Viewport => "viewport", SurfaceLocal => "surfaceLocal", SurfaceLocalNormal => "surfaceLocalNormal",
    SurfaceLocalView => "surfaceLocalView", SurfaceModel => "surfaceModel"
});
tags!(Image { Input0, Input1, Layer, Source });
tags!(Unary { Negate, Not, BitNot });
tags!(Binary {
    Add => "+", Subtract => "-", Multiply => "*", Divide => "/", Remainder => "%",
    Less => "<", LessEqual => "<=", Greater => ">", GreaterEqual => ">=", Equal => "==", NotEqual => "!=",
    And => "&&", Or => "||", BitAnd => "&", BitOr => "|", BitXor => "^", ShiftLeft => "<<", ShiftRight => ">>"
});
tags!(Intrinsic {
    Abs => "abs", Sign => "sign", Floor => "floor", Ceil => "ceil", Round => "round", Trunc => "trunc",
    Fract => "fract", Sqrt => "sqrt", Rsqrt => "rsqrt", Exp => "exp", Exp2 => "exp2", Log => "log", Log2 => "log2",
    Sin => "sin", Cos => "cos", Tan => "tan", Asin => "asin", Acos => "acos", Atan => "atan", Sinh => "sinh",
    Cosh => "cosh", Tanh => "tanh", Saturate => "saturate", Radians => "radians", Degrees => "degrees",
    Fwidth => "fwidth", Dfdx => "dfdx", Dfdy => "dfdy", Length => "length", Normalize => "normalize",
    Distance => "distance", Dot => "dot", Cross => "cross", Reflect => "reflect", Refract => "refract",
    Faceforward => "faceforward", Pow => "pow", Atan2 => "atan2", Fmod => "fmod", Mod => "mod",
    Min => "min", Max => "max", Step => "step", Clamp => "clamp", Mix => "mix", Smoothstep => "smoothstep",
    Fma => "fma", Transpose => "transpose", Determinant => "determinant"
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Color,
    Distortion,
    Layer,
    Fill,
    Instance,
    Material,
    Place,
}

impl Kind {
    pub const ALL: [Self; 7] =
        [Self::Color, Self::Distortion, Self::Layer, Self::Fill, Self::Instance, Self::Material, Self::Place];
    pub fn name(self) -> &'static str {
        ["color", "distortion", "layer", "fill", "instance", "material", "place"][self as usize]
    }
    pub fn macro_name(self) -> &'static str {
        ["COLOR_EFFECT", "DISTORTION_EFFECT", "LAYER_EFFECT", "FILL", "INSTANCE", "MATERIAL", "PLACE"][self as usize]
    }
    pub fn returns(self) -> Type {
        match self {
            Self::Distortion => Type::FLOAT2,
            Self::Place => Type::matrix(4),
            _ => Type::FLOAT4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Type {
    pub scalar: Scalar,
    pub size: u8,
    pub columns: u8,
    pub count: u16,
}

impl Type {
    pub const FLOAT: Self = Self::vector(Scalar::Float, 1);
    pub const FLOAT2: Self = Self::vector(Scalar::Float, 2);
    pub const FLOAT3: Self = Self::vector(Scalar::Float, 3);
    pub const FLOAT4: Self = Self::vector(Scalar::Float, 4);
    pub const INT: Self = Self::vector(Scalar::Int, 1);
    pub const UINT: Self = Self::vector(Scalar::Uint, 1);
    pub const BOOL: Self = Self::vector(Scalar::Bool, 1);
    pub const fn vector(scalar: Scalar, size: u8) -> Self {
        Self { scalar, size, columns: 1, count: 0 }
    }
    pub const fn matrix(size: u8) -> Self {
        Self { columns: size, ..Self::vector(Scalar::Float, size) }
    }
    pub fn is_array(self) -> bool {
        self.count != 0
    }
    pub fn is_matrix(self) -> bool {
        self.columns > 1 && !self.is_array()
    }
    pub fn is_scalar(self) -> bool {
        self.size == 1 && self.columns == 1 && !self.is_array()
    }
    pub fn is_vector(self) -> bool {
        self.size > 1 && self.columns == 1 && !self.is_array()
    }
    pub fn is_integer(self) -> bool {
        matches!(self.scalar, Scalar::Int | Scalar::Uint) && self.columns == 1 && !self.is_array()
    }
    pub fn valid(self) -> bool {
        (1..=4).contains(&self.size)
            && self.count as usize <= limits::ARRAY_LENGTH
            && (self.columns == 1 || self.scalar == Scalar::Float && self.columns == self.size && self.size >= 2)
    }
    pub fn element(self) -> Self {
        if self.is_array() {
            Self { count: 0, ..self }
        } else if self.is_matrix() {
            Self::vector(self.scalar, self.size)
        } else {
            Self::vector(self.scalar, 1)
        }
    }
    pub fn components(self) -> usize {
        self.size as usize * self.columns as usize * self.count.max(1) as usize
    }
    pub fn len_for_index(self) -> usize {
        if self.is_array() { self.count as usize } else { self.size as usize }
    }
    pub fn code(self) -> i64 {
        self.scalar as i64 | (self.size as i64) << 2 | (self.columns as i64) << 5 | (self.count as i64) << 8
    }
    pub fn from_code(code: i64) -> Result<Self> {
        let err = "bad shader type";
        let t = Self {
            scalar: Scalar::decode(code & 3, err)?,
            size: ((code >> 2) & 7) as u8,
            columns: ((code >> 5) & 7) as u8,
            count: u16::try_from(code >> 8).map_err(|_| err)?,
        };
        t.valid().then_some(t).ok_or_else(|| err.into())
    }
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.scalar.name())?;
        if self.columns > 1 {
            write!(f, "{}x", self.columns)?;
        }
        if self.size > 1 {
            write!(f, "{}", self.size)?;
        }
        if self.count > 0 {
            write!(f, "[{}]", self.count)?;
        }
        Ok(())
    }
}

impl Input {
    pub fn ty(self) -> Type {
        use Input::*;
        match self {
            Position | Size | TargetSize | InstanceUv | InstanceCellUv | SurfaceScreen | Viewport => Type::FLOAT2,
            Time | Scale | InstanceOpacity | InstanceCell | InstanceIndex => Type::FLOAT,
            SurfaceModel => Type::matrix(3),
            Color | InstanceArgs | InstanceCellRect | InstanceCellBox | SurfaceColor | Camera | Light => Type::FLOAT4,
            SurfaceWorld | SurfaceNormal | SurfaceView | SurfaceLocal | SurfaceLocalNormal | SurfaceLocalView => {
                Type::FLOAT3
            }
        }
    }
    pub fn available(self, kind: Kind) -> bool {
        use Input::*;
        match self {
            Position => !matches!(kind, Kind::Material | Kind::Place),
            Color => kind == Kind::Color,
            Size | TargetSize => kind != Kind::Material,
            Time | Scale => true,
            InstanceUv | InstanceCellUv => kind == Kind::Instance,
            InstanceOpacity | InstanceCell | InstanceIndex | InstanceArgs | InstanceCellRect | InstanceCellBox => {
                matches!(kind, Kind::Instance | Kind::Place)
            }
            _ => kind == Kind::Material,
        }
    }
}
impl Image {
    pub fn available(self, kind: Kind) -> bool {
        match self {
            Self::Input0 | Self::Input1 => kind != Kind::Place,
            Self::Layer => kind == Kind::Layer,
            Self::Source => !matches!(kind, Kind::Material | Kind::Instance | Kind::Place),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Float(f32),
    Int(i32),
    Uint(u32),
    Bool(bool),
    Local(usize),
    Global(usize),
    Input(Input),
    Argument(Box<Self>),
    Unary(Unary, Box<Self>),
    Binary(Binary, Box<Self>, Box<Self>),
    Select(Box<Self>, Box<Self>, Box<Self>),
    Call(usize, Vec<Self>),
    Intrinsic(Intrinsic, Vec<Self>),
    Construct(Type, Vec<Self>),
    Convert(Scalar, Box<Self>),
    Swizzle(Box<Self>, Vec<u8>),
    Index(Box<Self>, Box<Self>),
    Sample(Image, Box<Self>, Option<Box<Self>>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PathStep {
    Swizzle(Vec<u8>),
    Index(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Assign(usize, Vec<PathStep>, Expr),
    Branch(Expr, Vec<Self>, Vec<Self>),
    Loop { slot: usize, start: i32, count: usize, step: i32, body: Vec<Self> },
    Result(Option<Expr>),
    Exit,
    Skip,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub parameters: usize,
    pub locals: Vec<Type>,
    pub returns: Type,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub kind: Kind,
    pub globals: Vec<Type>,
    pub global_values: Vec<Vec<Expr>>,
    pub functions: Vec<Function>,
}
