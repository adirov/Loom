use crate::{BinaryOp, Builtin, Instr, Value};

use super::exprs::location_of;
use super::{Codegen, Result, Scope, error};
use crate::syntax::{Expr as Ast, Location, LoomType, PX_CALL};

pub(super) const PX: &str = "px";
pub(super) const PART: &str = "#part";

pub(super) fn px() -> LoomType {
    LoomType::Named(PX.into())
}

pub(super) fn part() -> LoomType {
    LoomType::Named(PART.into())
}

pub(super) fn is_px(t: &LoomType) -> bool {
    matches!(t.unwrapped(), LoomType::Named(n) if n == PX)
}

pub(super) fn is_part(t: &LoomType) -> bool {
    matches!(t.unwrapped(), LoomType::Named(n) if n == PART)
}

pub(super) fn is_length(t: &LoomType) -> bool {
    is_px(t) || is_part(t)
}

pub(super) fn is_whole(t: &LoomType) -> bool {
    matches!(t.unwrapped(), LoomType::Named(n) if n == "int")
}

pub(crate) fn is_number_literal(e: &Ast) -> bool {
    match e {
        Ast::Literal(Value::Int(_) | Value::Double(_)) => true,
        Ast::Unary(crate::UnaryOp::Neg, x) => is_number_literal(x),
        _ => false,
    }
}

pub(crate) fn mentions_pixels(e: &Ast) -> bool {
    match e {
        Ast::Call(name, args, _) => name == PX_CALL || args.iter().any(mentions_pixels),
        Ast::Interpolation(items) | Ast::List(items) => items.iter().any(mentions_pixels),
        Ast::Record(fields) => fields.iter().any(|f| mentions_pixels(&f.1)),
        Ast::Unary(_, x) | Ast::Field(x, _, _) | Ast::Lambda(_, x, _) => mentions_pixels(x),
        Ast::Binary(_, a, b) | Ast::Index(a, b) => mentions_pixels(a) || mentions_pixels(b),
        Ast::Ternary(c, a, b) => mentions_pixels(c) || mentions_pixels(a) || mentions_pixels(b),
        Ast::Await { args, timeout, .. } => {
            args.iter().any(mentions_pixels) || timeout.as_deref().is_some_and(mentions_pixels)
        }
        Ast::Literal(_) | Ast::Ident(..) | Ast::Binding(..) | Ast::EnumCase(_) => false,
    }
}

pub(crate) fn names_any(e: &Ast, names: &std::collections::HashSet<String>) -> bool {
    match e {
        Ast::Ident(name, _) => names.contains(name),
        Ast::Call(_, args, _) | Ast::Interpolation(args) | Ast::List(args) => args.iter().any(|a| names_any(a, names)),
        Ast::Record(fields) => fields.iter().any(|f| names_any(&f.1, names)),
        Ast::Unary(_, x) | Ast::Field(x, _, _) | Ast::Lambda(_, x, _) => names_any(x, names),
        Ast::Binary(_, a, b) | Ast::Index(a, b) => names_any(a, names) || names_any(b, names),
        Ast::Ternary(c, a, b) => names_any(c, names) || names_any(a, names) || names_any(b, names),
        Ast::Await { args, timeout, .. } => {
            args.iter().any(|a| names_any(a, names)) || timeout.as_deref().is_some_and(|t| names_any(t, names))
        }
        Ast::Literal(_) | Ast::Binding(..) | Ast::EnumCase(_) => false,
    }
}

const DECLARE: &str =
    "the compiler doesn't know the type of a value used with a length: declare it, `: px` or `: number`";

impl Codegen<'_> {
    fn scale(&mut self) -> Instr {
        self.uses_pixels = true;
        Instr::Slot(self.scale_slot)
    }

    fn length_slot(&mut self, points: f64) -> Instr {
        self.uses_pixels = true;
        let at = match self.lengths.iter().position(|l| l.to_bits() == points.to_bits()) {
            Some(at) => at,
            None => {
                self.lengths.push(points);
                self.lengths.len() - 1
            }
        };
        Instr::Slot(self.scale_slot + 1 + at as i32)
    }

    pub(super) fn emit_pixels(&mut self, args: &[Ast], l: Location, code: &mut Vec<Instr>) -> Result<()> {
        if !self.pixels {
            return Err(error(
                "`px` lengths need the pixel switch: LOOM_COMPILE_PIXELS, or `loom-compile --pixels`",
                Some(l),
            ));
        }
        let [Ast::Literal(value)] = args else { return Err(error("bad pixel length", Some(l))) };
        let Some(points) = value.as_finite_double() else { return Err(error("bad pixel length", Some(l))) };
        let slot = self.length_slot(points);
        code.push(slot);
        Ok(())
    }

    pub(super) fn emit_pixel_rounding(
        &mut self,
        name: &str,
        args: &[Ast],
        scope: &Scope,
        code: &mut Vec<Instr>,
        l: Location,
    ) -> Result<bool> {
        let builtin = match name {
            "floor" => Builtin::PxFloor,
            "round" => Builtin::PxRound,
            "ceil" => Builtin::PxCeil,
            _ => return Ok(false),
        };
        if !self.pixels || args.len() != 1 {
            return Ok(false);
        }
        let ty = self.type_of(&args[0], scope, 0);
        if !is_length(&ty) {
            if ty == LoomType::Unknown && mentions_pixels(&args[0]) {
                return Err(error(format!("{name} of a value that may be a length: {DECLARE}"), Some(l)));
            }
            return Ok(false);
        }
        self.emit(&args[0], scope, code)?;
        let scale = self.scale();
        code.push(scale);
        code.push(Instr::Call(builtin, 2));
        Ok(true)
    }

    pub(super) fn emit_pixel_binary(
        &mut self,
        op: BinaryOp,
        a: &Ast,
        b: &Ast,
        scope: &Scope,
        code: &mut Vec<Instr>,
    ) -> Result<bool> {
        if !self.pixels {
            return Ok(false);
        }
        let (ta, tb) = (self.type_of(a, scope, 0), self.type_of(b, scope, 0));
        let (la, lb) = (is_length(&ta), is_length(&tb));
        if !la && !lb {
            return Ok(false);
        }
        let loc = location_of(a).or_else(|| location_of(b));
        let other = if la { &tb } else { &ta };
        use BinaryOp::*;
        if matches!(op, And | Or | Coalesce) {
            return Ok(false);
        }
        if !(la && lb) && *other.unwrapped() == LoomType::Unknown {
            return Err(error(DECLARE, loc));
        }
        match op {
            Add | Sub => {
                if !(la && lb) {
                    return Err(error("a length adds only to a length: write `12px`", loc));
                }
                Ok(false)
            }
            Mul => {
                if la && lb {
                    return Err(error("a length multiplies only by a number", loc));
                }
                Ok(false)
            }
            Div => {
                if !la {
                    return Err(error("a number doesn't divide by a length", loc));
                }
                if !lb {
                    return Ok(false);
                }
                self.emit_pixel_counts(op, a, b, scope, code)?;
                Ok(true)
            }
            Eq | Ne | Lt | Le | Gt | Ge => {
                if !(la && lb) {
                    return Err(error("a length compares only with a length: write `12px`", loc));
                }
                self.emit_pixel_counts(op, a, b, scope, code)?;
                Ok(true)
            }
            Mod => Err(error("% doesn't take lengths", loc)),
            And | Or | Coalesce => Ok(false),
        }
    }

    fn emit_pixel_counts(
        &mut self,
        op: BinaryOp,
        a: &Ast,
        b: &Ast,
        scope: &Scope,
        code: &mut Vec<Instr>,
    ) -> Result<()> {
        for side in [a, b] {
            self.emit(side, scope, code)?;
            let scale = self.scale();
            code.push(scale);
            code.push(Instr::Call(Builtin::PxCount, 2));
        }
        code.push(Instr::Binary(op));
        Ok(())
    }

    pub(super) fn check_pixel_value(&self, e: &Ast, scope: &Scope) -> Result<()> {
        if self.pixels && is_part(&self.type_of(e, scope, 0)) {
            return Err(error(
                "part of a pixel where a length goes: round it with floor, round or ceil",
                location_of(e),
            ));
        }
        Ok(())
    }

    pub(super) fn check_pixel_state(&self, name: &str, e: &Ast, l: Location) -> Result<()> {
        if self.pixels && mentions_pixels(e) {
            return Err(error(
                format!(
                    "state {name} starts from a length, whose pixels would stay those of the first scale: start it \
                     from a number, `state {name}: px = 0`, or name the length with `let`"
                ),
                Some(l),
            ));
        }
        Ok(())
    }

    pub(super) fn is_pixel_state(&self, name: &str) -> bool {
        self.file.state_types.get(name).is_some_and(is_px)
    }

    pub(super) fn scale_state(&self) -> Vec<crate::StateSlot> {
        if !self.uses_pixels {
            return Vec::new();
        }
        let scale = crate::StateSlot { name: crate::view::SCALE_SLOT.into(), initial: Value::Double(1.0) };
        let lengths = self.lengths.iter().map(|&points| crate::StateSlot {
            name: format!("{}{points}", crate::view::LENGTH_SLOT).into(),
            initial: Value::Double(points),
        });
        std::iter::once(scale).chain(lengths).collect()
    }
}
