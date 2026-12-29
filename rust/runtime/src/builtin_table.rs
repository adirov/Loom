use crate::{
    binary::Constants,
    model::Value,
    values::{Arena, Error, Result, Values},
};

#[inline]
pub(crate) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    match crate::builtins::short(constants, arena, op, args)? {
        Some(value) => Ok(value),
        None => general(constants, arena, op, args),
    }
}

fn general(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    match crate::builtins::call(constants, arena, op, args) {
        Err(Error::Unsupported(_)) if crate::text_facts::supported(op) => {
            let mut remaining = crate::values::STATE_BYTES;
            let reply = crate::text_facts::reply(
                Values { constants, arena },
                op,
                args,
                &mut remaining,
            )?;
            crate::builtins::batch::finish(
                constants,
                arena,
                crate::builtins::batch::Request {
                    opcode: op,
                    arguments: args,
                },
                reply,
            )
        }
        result => result,
    }
}
