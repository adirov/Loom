use super::*;

pub fn evaluate<'a, T>(
    document: &Document<'a>,
    expr: ExprId,
    slots: &[Input<'_>],
    locals: &[Input<'_>],
    environment: Environment<'a>,
    app: bool,
    read: impl FnOnce(Values<'_>, Value, usize) -> T,
) -> Result<T> {
    if locals.len() > 255 || slots.len() != document.slots.len() {
        return Err(Error::InvalidReference);
    }
    if document.program.expressions.get(expr.0 as usize).is_none() {
        return Err(Error::InvalidReference);
    }
    let constants = &document.constants;
    let bindings = document
        .functions
        .iter()
        .map(|&id| {
            Ok(crate::host::NamedBinding {
                name: constants.string(id).ok_or(Error::InvalidReference)?,
                kind: Kind::Pure,
                access: Trust::Untrusted,
                min_arguments: 0,
                max_arguments: 16,
                replies: &[],
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut hosts = Hosts::resolve(document, &bindings)?;
    hosts.environment = Some(Box::new(environment));
    let mut arena = Arena::default();
    let mut remaining = crate::values::STATE_BYTES;
    let mut import = |v: &Input<'_>| v.import(constants, &mut arena, &mut remaining, 1);
    let slots = slots.iter().map(&mut import).collect::<Result<Vec<_>>>()?;
    let locals = locals.iter().map(import).collect::<Result<Vec<_>>>()?;
    let mut budget = Budget::frame();
    let start = budget.left();
    let trust = if app { Trust::App } else { Trust::Untrusted };
    let result = Machine {
        hosts: &hosts,
        document,
        arena: &mut arena,
        trust,
        slots: &slots,
        budget: &mut budget,
        reads: &mut Vec::new(),
        stack: &mut Vec::new(),
    }
    .eval_slow(expr, &locals);
    let (value, work) = match result {
        Ok(value) => (value, start - budget.left()),
        Err(Error::Limit("instruction limit")) => (Value::Null, start - budget.left()),
        Err(Error::Limit(_)) => (Value::Null, Budget::expression_limit(trust) + 1),
        Err(e) => return Err(e),
    };
    Ok(read(
        Values {
            constants,
            arena: &arena,
        },
        value,
        work,
    ))
}
