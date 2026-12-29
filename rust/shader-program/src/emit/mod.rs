use crate::*;
use std::fmt::{self, Write};

mod expr;

const MAX_SOURCE: usize = 16 << 20;

impl Program {
    pub fn valid_name(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 64
            && !name.as_bytes()[0].is_ascii_digit()
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    }

    pub fn metal_source(&self, name: &str) -> Result<String> {
        if !Self::valid_name(name) {
            return Err("bad shader name".into());
        }
        self.check(true)?;
        Emitter::new(self, Target::Metal(name)).module()
    }
    pub fn wgsl_source(&self) -> Result<String> {
        self.check(true)?;
        Emitter::new(self, Target::Wgsl).module()
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Metal(&'a str),
    Wgsl,
}

struct Emitter<'a> {
    program: &'a Program,
    target: Target<'a>,
    prefix: String,
    index: usize,
    loops: usize,
    temporaries: usize,
    out: String,
}

impl Write for Emitter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if s.len() > MAX_SOURCE - self.out.len() {
            return Err(fmt::Error);
        }
        self.out.push_str(s);
        Ok(())
    }
}

impl<'a> Emitter<'a> {
    fn new(program: &'a Program, target: Target<'a>) -> Self {
        let prefix = match target {
            Target::Metal(name) => format!("ls_{name}_"),
            Target::Wgsl => "l".into(),
        };
        Self { program, target, prefix, index: 0, loops: 0, temporaries: 0, out: String::new() }
    }

    fn wgsl(&self) -> bool {
        matches!(self.target, Target::Wgsl)
    }
    fn entry(&self) -> bool {
        self.index + 1 == self.program.functions.len()
    }
    fn suffix(&self) -> &'static str {
        if self.wgsl() { "i" } else { "" }
    }

    fn ty(&self, t: Type) -> String {
        if !self.wgsl() {
            return Type { count: 0, ..t }.to_string();
        }
        let base = match t.scalar {
            Scalar::Float => "f32",
            Scalar::Int => "i32",
            Scalar::Uint => "u32",
            Scalar::Bool => "bool",
        };
        let shape = if t.columns > 1 {
            format!("mat{}x{}<{base}>", t.columns, t.size)
        } else if t.size > 1 {
            format!("vec{}<{base}>", t.size)
        } else {
            base.into()
        };
        if t.is_array() { format!("array<{shape}, {}>", t.count) } else { shape }
    }

    fn module(mut self) -> Result<String> {
        self.emit().map_err(|_| "shader source is too large".to_string())?;
        Ok(self.out)
    }

    fn emit(&mut self) -> fmt::Result {
        let program = self.program;
        if self.wgsl() {
            self.write_str(if program.kind == Kind::Material {
                include_str!("scene.wgsl")
            } else {
                include_str!("prelude.wgsl")
            })?;
        }
        for (index, (&t, values)) in program.globals.iter().zip(&program.global_values).enumerate() {
            let ty = self.ty(t);
            let name = format!("{}g{index}", self.prefix);
            match (self.wgsl(), t.is_array()) {
                (true, true) => write!(self, "var<private> {name}: {ty} = {ty}(")?,
                (true, false) => write!(self, "const {name}: {ty} = ")?,
                (false, true) => write!(self, "constant {ty} {name}[{}] = {{", t.count)?,
                (false, false) => write!(self, "constant {ty} {name} = ")?,
            }
            self.args(values)?;
            if t.is_array() {
                self.write_char(if self.wgsl() { ')' } else { '}' })?
            }
            self.write_str(";\n")?;
        }
        for (index, f) in program.functions.iter().enumerate() {
            self.index = index;
            self.header(f)?;
            self.block(&f.body, 1)?;
            self.write_str("    ")?;
            self.ret(None, false)?;
            self.write_str("}\n")?;
        }
        if self.wgsl() && program.kind == Kind::Place {
            self.write_str(include_str!("placed.wgsl"))?
        }
        Ok(())
    }

    fn handles(&self) -> (&'static str, &'static str) {
        match self.program.kind {
            Kind::Material => {
                ("constant LoomSceneUniforms &u, LoomShaderInputs inputs, LoomSurface surface", "u, inputs, surface")
            }
            Kind::Layer => ("constant LoomUniforms &u, LoomShaderInputs inputs, LoomContent layer", "u, inputs, layer"),
            Kind::Instance => {
                ("constant LoomUniforms &u, LoomShaderInputs inputs, LoomInstance instance", "u, inputs, instance")
            }
            Kind::Place => ("constant LoomUniforms &u, LoomInstance instance", "u, instance"),
            _ => ("constant LoomUniforms &u, LoomShaderInputs inputs", "u, inputs"),
        }
    }

    fn header(&mut self, f: &Function) -> fmt::Result {
        let kind = self.program.kind;
        if self.entry() {
            match self.target {
                Target::Metal(name) => writeln!(self, "LOOM_{}({name}) {{", kind.macro_name())?,
                Target::Wgsl => {
                    self.write_str(match kind {
                        Kind::Place => include_str!("place.wgsl"),
                        Kind::Material => include_str!("material.wgsl"),
                        Kind::Instance => include_str!("instance.wgsl"),
                        _ => include_str!("fragment.wgsl"),
                    })?;
                    if kind == Kind::Color {
                        self.write_str(include_str!("color.wgsl"))?
                    }
                }
            }
        } else {
            let name = format!("{}f{}", self.prefix, self.index);
            let ty = self.ty(f.returns);
            if self.wgsl() {
                write!(self, "fn {name}(")?
            } else {
                write!(self, "static {ty} {name}(")?
            }
            for (i, &t) in f.locals.iter().take(f.parameters).enumerate() {
                if i != 0 {
                    self.write_str(", ")?
                }
                let arg = self.ty(t);
                if self.wgsl() { write!(self, "p{i}: {arg}")? } else { write!(self, "{arg} v{i}")? }
            }
            if self.wgsl() {
                writeln!(self, ") -> {ty} {{")?
            } else {
                if f.parameters > 0 {
                    self.write_str(", ")?
                }
                let handles = self.handles().0;
                writeln!(self, "{handles}) {{")?
            }
        }
        for (i, &t) in f.locals.iter().enumerate() {
            let ty = self.ty(t);
            if self.wgsl() {
                write!(self, "    var v{i}: {ty}")?;
                if i < f.parameters {
                    write!(self, " = p{i}")?
                }
                self.write_str(";\n")?;
            } else if i >= f.parameters {
                if t.is_array() {
                    writeln!(self, "    {ty} v{i}[{}] = {{}};", t.count)?
                } else {
                    let zero = self.zero(t);
                    writeln!(self, "    {ty} v{i} = {zero};")?
                }
            }
        }
        Ok(())
    }

    fn zero(&self, t: Type) -> String {
        if self.wgsl() {
            format!("{}()", self.ty(t))
        } else if t == Type::BOOL {
            "false".into()
        } else {
            format!("{}(0)", self.ty(t))
        }
    }

    fn ret(&mut self, e: Option<&Expr>, explicit: bool) -> fmt::Result {
        let (before, after) = match (self.entry(), self.wgsl(), self.program.kind) {
            (true, true, Kind::Distortion) => ("loom_pixel(loom_content, ", ", u.contentScale)"),
            (true, false, kind) if !matches!(kind, Kind::Distortion | Kind::Place) => ("half4(", ")"),
            _ => ("", ""),
        };
        write!(self, "return {before}")?;
        if let Some(e) = e {
            self.expr(e)?
        } else if explicit && !self.wgsl() {
            self.write_char('0')?
        } else {
            self.write_str(&self.zero(self.program.functions[self.index].returns))?
        }
        writeln!(self, "{after};")
    }

    fn block(&mut self, body: &[Stmt], indent: usize) -> fmt::Result {
        let pad = "    ".repeat(indent);
        let f = &self.program.functions[self.index];
        for s in body {
            self.write_str(&pad)?;
            match s {
                Stmt::Assign(slot, path, e) => {
                    if let Some(PathStep::Swizzle(lanes)) = path.last()
                        && self.wgsl()
                        && lanes.len() > 1
                    {
                        self.temporaries += 1;
                        let tmp = self.temporaries;
                        write!(self, "{{\n{pad}    let lt{tmp} = ")?;
                        self.expr(e)?;
                        self.write_str(";\n")?;
                        for (i, &lane) in lanes.iter().enumerate() {
                            write!(self, "{pad}    ")?;
                            self.destination(*slot, &path[..path.len() - 1])?;
                            writeln!(self, ".{} = lt{tmp}.{};", component(lane), component(i as u8))?
                        }
                        writeln!(self, "{pad}}}")?;
                    } else {
                        self.destination(*slot, path)?;
                        self.write_str(" = ")?;
                        self.expr(e)?;
                        self.write_str(";\n")?;
                    }
                }
                Stmt::Branch(cond, yes, no) => {
                    self.write_str("if (")?;
                    self.expr(cond)?;
                    self.write_str(") {\n")?;
                    self.block(yes, indent + 1)?;
                    if !no.is_empty() {
                        writeln!(self, "{pad}}} else {{")?;
                        self.block(no, indent + 1)?;
                    }
                    writeln!(self, "{pad}}}")?;
                }
                Stmt::Loop { slot, start, count, step, body } => {
                    let var = format!("lk{}", self.loops);
                    let decl = if self.wgsl() { format!("var {var}: i32 = 0i") } else { format!("int {var} = 0") };
                    let i = self.suffix();
                    let ty = self.ty(f.locals[*slot]);
                    writeln!(self, "for ({decl}; {var} < {count}{i}; {var}++) {{")?;
                    writeln!(self, "{pad}    v{slot} = {ty}({start}{i} + {var} * {step}{i});")?;
                    self.loops += 1;
                    self.block(body, indent + 1)?;
                    self.loops -= 1;
                    writeln!(self, "{pad}}}")?;
                }
                Stmt::Result(e) => self.ret(e.as_ref(), true)?,
                Stmt::Exit => self.write_str("break;\n")?,
                Stmt::Skip => self.write_str("continue;\n")?,
            }
        }
        Ok(())
    }

    fn destination(&mut self, slot: usize, path: &[PathStep]) -> fmt::Result {
        let mut t = self.program.functions[self.index].locals[slot];
        write!(self, "v{slot}")?;
        for step in path {
            match step {
                PathStep::Index(i) => {
                    self.subscript(i, t.len_for_index())?;
                    t = t.element()
                }
                PathStep::Swizzle(c) => self.swizzle(c)?,
            }
        }
        Ok(())
    }
}

fn component(k: u8) -> char {
    b"xyzw"[k as usize] as char
}

#[cfg(test)]
mod tests;
