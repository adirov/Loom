use super::scan::{self, Info};
use super::{Ast, BUILTINS, Codegen, Location, Result, Trust, Value, error};
use crate::{Record, shader};

pub(in crate::codegen) struct Block {
    index: usize,
    info: Option<Info>,
    program: std::cell::OnceCell<Portable>,
}

type Portable = std::result::Result<(loom_shader_program::Program, Option<shader::Location>), shader::Error>;

fn within(block: Location, at: shader::Location) -> Location {
    Location { line: block.line.saturating_add(at.line.saturating_sub(1)), column: at.column, ..block }
}

impl Block {
    pub(in crate::codegen) fn new(index: usize, s: &crate::syntax::Shader) -> Self {
        Self { index, info: scan::analyze(&s.name, &s.source), program: Default::default() }
    }

    fn program(&self, file: &crate::syntax::FileAst) -> &Portable {
        self.program.get_or_init(|| {
            let s = &file.shaders[self.index];
            shader::measured(&s.source, &s.name)
        })
    }
}

pub(super) struct Call<'a> {
    pub name: &'a Ast,
    pub args: &'a [Ast],
    pub via: &'a str,
    pub fill: bool,
    pub instanced: bool,
    pub place: Option<(&'a Ast, Location)>,
    pub loc: Location,
}

impl Info {
    pub(super) fn arity(&self, name: &str, count: usize, loc: Location) -> Result<()> {
        if count > self.count {
            let suffix = if self.count == 1 { "" } else { "s" };
            return Err(error(
                format!("shader {name} reads {} argument{suffix} but gets {count}", self.count),
                Some(loc),
            ));
        }
        Ok(())
    }

    pub(in crate::codegen) fn arguments(
        &self,
        name: &str,
        args: &[Ast],
        zero_means_no_color: bool,
        loc: Location,
    ) -> Result<()> {
        self.arity(name, args.len(), loc)?;
        for (i, arg) in args.iter().enumerate() {
            let Ast::Literal(value) = arg else { continue };
            let color = self.colors.contains(&(i as i64));
            match value {
                Value::Int(_) | Value::Double(_) | Value::Bool(_)
                    if color && !(zero_means_no_color && value.as_double() == Some(0.0)) =>
                {
                    return Err(error(
                        format!(
                            "argument {} of shader {name} is a colour (loom_color(u.args[{i}])); got a number",
                            i + 1
                        ),
                        Some(loc),
                    ));
                }
                Value::String(_) if !color && !self.computed_color => {
                    return Err(error(
                        format!("argument {} of shader {name} is a number; got a colour", i + 1),
                        Some(loc),
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn check_kind(&self, name: &str, call: &Call) -> Result<()> {
        let kind = self.kind;
        let wanted = match call.via {
            "colorEffect" => Some("color"),
            "distortionEffect" => Some("distortion"),
            "layerEffect" => Some("layer"),
            _ => None,
        };
        let message = if kind == "material" {
            format!("{name} is a LOOM_MATERIAL shader; use it on a Scene3D node with .material(.shader(\"{name}\"))")
        } else if kind == "place" {
            format!("{name} is a LOOM_PLACE shader; name it in place: of an instanced MetalView")
        } else if call.instanced && kind != "instance" {
            format!("MetalView(instances:) needs a LOOM_INSTANCE shader; {name} is a {kind} shader")
        } else if !call.instanced && kind == "instance" {
            format!("{name} is a LOOM_INSTANCE shader; use it with MetalView(\"{name}\", instances: ...)")
        } else if call.fill && !call.instanced && kind != "fill" {
            format!("MetalView needs a LOOM_FILL shader; {name} is a {kind} shader")
        } else if !call.fill && kind == "fill" {
            format!("{name} is a LOOM_FILL shader; use it with MetalView(\"{name}\")")
        } else if let Some(want) = wanted
            && want != kind
        {
            format!(".{} needs a {want} shader; {name} is a {kind} shader", call.via)
        } else {
            return Ok(());
        };
        Err(error(message, Some(call.loc)))
    }
}

impl Codegen<'_> {
    pub(in crate::codegen) fn shader(&self, name: &str) -> Option<&Info> {
        self.shader_info.get(name)?.info.as_ref()
    }

    pub(in crate::codegen) fn is_portable_shader(&self, name: &str) -> bool {
        self.shader_info.get(name).is_some_and(|block| block.program(&self.file).is_ok())
    }

    pub(in crate::codegen) fn shader_table(&self, meta: &mut Record) -> Result<()> {
        let mut table = Vec::with_capacity(self.file.shaders.len());
        for s in &self.file.shaders {
            let name = &s.name;
            let block = &self.shader_info[name];
            let portable = block.program(&self.file);
            if self.trust != Trust::App
                && let Err(e) = portable
            {
                return Err(error(
                    format!(
                        "shader {name}: {}. A {} document runs only Loom shaders, the portable subset described in the shaders docs; custom Metal needs app trust",
                        e.message,
                        self.trust.name()
                    ),
                    Some(within(s.loc, e.loc)),
                ));
            }
            if let Ok((_, Some(deep))) = portable {
                return Err(error(
                    format!(
                        "shader {name}: this statement is nested deeper than a document can store; split a long expression into variables, or move inner branches and loops into a function"
                    ),
                    Some(within(s.loc, *deep)),
                ));
            }
            let Some(info) = &block.info else {
                return Err(error(
                    format!(
                        "shader {name} must define LOOM_COLOR_EFFECT({name}), LOOM_DISTORTION_EFFECT({name}), LOOM_LAYER_EFFECT({name}) or LOOM_FILL({name})"
                    ),
                    Some(s.loc),
                ));
            };
            let mut entry = Record::empty();
            entry.set("kind", Value::string(info.kind));
            entry.set("args", Value::Int(info.count as i64));
            entry.set("colors", Value::list(info.colors.iter().copied().map(Value::Int).collect()));
            entry.set("line", Value::Int(s.loc.line as i64));
            if let Ok((program, _)) = portable {
                entry.set("program", shader::program_value(program).map_err(|e| error(e, Some(s.loc)))?);
                let source = program.metal_source(name).map_err(|e| error(e, Some(s.loc)))?;
                entry.set("source", Value::String(source.into()));
            } else {
                entry.set("source", Value::string(&s.source));
            }
            table.push((name.as_str().into(), Value::Record(entry)));
        }
        meta.set("shaders", Value::Record(Record::from_pairs(table)));
        Ok(())
    }

    pub(super) fn check_shader(&self, call: Call) -> Result<()> {
        let loc = call.loc;
        let mut drawn = None;
        if let Ast::Literal(Value::String(n)) = call.name {
            if let Some(info) = self.shader(n) {
                info.check_kind(n, &call)?;
                if call.place.is_none() {
                    info.arguments(n, call.args, false, loc)?;
                }
                drawn = Some(info);
            } else if !self.shader_info.contains_key(n.as_ref()) {
                let builtin = BUILTINS.contains(&n.as_ref());
                if self.trust != Trust::App && !builtin {
                    return Err(error(
                        format!(
                            "shader {n} is not one of the built-in shaders ({}) that a {} document may use",
                            BUILTINS.join(", "),
                            self.trust.name()
                        ),
                        Some(loc),
                    ));
                }
                if matches!(&**n, "atlas" | "quad") != call.instanced && (builtin || !call.instanced) {
                    let message = if call.instanced {
                        format!(
                            "MetalView(instances:) needs a LOOM_INSTANCE shader such as atlas or quad; {n} is not one"
                        )
                    } else {
                        format!("{n} is an instanced shader; use it with MetalView(\"{n}\", instances: ...)")
                    };
                    return Err(error(message, Some(loc)));
                }
            }
        }
        if let Some((e, at)) = call.place {
            if !call.instanced {
                return Err(error("place: needs instances: with how many instances to place", Some(at)));
            }
            let Ast::Literal(Value::String(n)) = e else {
                return Err(error("place: takes the name of a LOOM_PLACE shader", Some(at)));
            };
            let Some(info) = self.shader(n) else {
                return Err(error(format!("place: names {n}, which is not a shader block of this document"), Some(at)));
            };
            if info.kind != "place" {
                return Err(error(
                    format!("place: needs a LOOM_PLACE shader; {n} is a {} shader", info.kind),
                    Some(at),
                ));
            }
            let mut shared = info.clone();
            if let Some(fragment) = drawn {
                shared.count = shared.count.max(fragment.count);
                shared.computed_color |= fragment.computed_color;
                shared.colors.extend(&fragment.colors);
            }
            shared.arguments(n, call.args, false, at)?;
        }
        Ok(())
    }
}
