use super::{
    LoomBridgeAnswer, bytes,
    frame::Writer,
    input::{integer, list, packet},
};
use loom_compiler::{EachOp, Expr, Instr};
use loom_runtime::session::Input;

fn instruction(value: Input<'_>) -> Option<Instr> {
    Some(match value {
        Input::Null => Instr::Index,
        Input::Int(_) => Instr::Slot(integer(value)?),
        Input::Text(name) => Instr::Field(name.into()),
        Input::List([local]) => Instr::Local(integer(*local)?),
        Input::List([target, Input::Null]) => Instr::Apply(integer(*target)?, 0),
        Input::List([target, base]) => Instr::Each(EachOp::Map, integer(*target)?, integer(*base)?),
        _ => return None,
    })
}

pub(crate) fn inspect(execution: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        packet(input, |program| {
            let code = list(program)?;
            let mut exprs = Vec::with_capacity(code.len());
            for &expr in code {
                let values = list(expr)?
                    .iter()
                    .copied()
                    .map(instruction)
                    .collect::<Option<Vec<_>>>()?;
                exprs.push(Expr::new(values));
            }
            if execution == 1 {
                Expr::link_for_execution(&mut exprs);
            } else {
                Expr::link(&mut exprs);
            }
            let mut writer = Writer(Vec::new());
            writer.count(exprs.len())?;
            for expr in exprs {
                writer.byte(u8::from(expr.uses_locals()))?;
                writer.byte(u8::from(expr.refinable()))?;
                writer.u32(expr.lowest_local().try_into().unwrap_or(u32::MAX))?;
                for ids in [expr.deps(), expr.whole_deps()] {
                    writer.count(ids.len())?;
                    for &id in ids {
                        writer.count(id)?;
                    }
                }
                writer.count(expr.field_deps().len())?;
                for field in expr.field_deps() {
                    writer.count(field.slot)?;
                    writer.string(&field.name)?;
                }
                let edges = expr.callees();
                writer.count(edges.len())?;
                for (id, base) in edges {
                    writer.count(id)?;
                    writer.u32(base.map_or(u32::MAX, |v| v as u32))?;
                }
            }
            Some(writer.0)
        })
    })
}
