use super::locale::Formats;
use crate::{Record, Value};
use loom_compiler::{Document, Expr, Instr, Node, NodeKind, Prop, PropKey, PropValue};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    environment::Environment,
    model::Trust,
    model::Value as Runtime,
    session::{Input, Session},
    values::Values,
};

pub fn export(values: Values<'_>, value: Runtime) -> Result<Value, String> {
    fn convert(
        values: Values<'_>,
        value: Runtime,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<Value, String> {
        if depth > 64 || *remaining == 0 {
            return Err("fixture value exceeds its size limit".into());
        }
        *remaining -= 1;
        Ok(match value {
            Runtime::Null => Value::Null,
            Runtime::Bool(v) => Value::Bool(v),
            Runtime::Int(v) => Value::Int(v),
            Runtime::Double(v) => Value::Double(v),
            Runtime::String(id) => Value::string(values.string(id).map_err(reason)?),
            Runtime::List(range) => Value::list(
                values
                    .list(range)
                    .map_err(reason)?
                    .iter()
                    .map(|v| convert(values, *v, depth + 1, remaining))
                    .collect::<Result<_, _>>()?,
            ),
            Runtime::Record(id) => {
                let (keys, items) = values.record(id).map_err(reason)?;
                let mut fields = Vec::with_capacity(keys.len());
                for (key, item) in keys.iter().zip(items) {
                    fields.push((
                        values.string(*key).map_err(reason)?.into(),
                        convert(values, *item, depth + 1, remaining)?,
                    ));
                }
                Value::Record(Record::from_pairs(fields))
            }
            Runtime::Spans(_) => Value::string(&values.text(value).map_err(reason)?),
        })
    }
    convert(values, value, 0, &mut 100_000)
}

pub(super) fn reason(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

#[derive(Default)]
struct Storage<'a> {
    list: Vec<Input<'a>>,
    fields: Vec<(&'a str, Input<'a>)>,
}

fn fill<'a>(v: &'a Value, levels: &'a mut [Storage<'a>]) -> Result<Input<'a>, String> {
    Ok(match v {
        Value::Null => Input::Null,
        Value::String(s) => Input::Text(s),
        Value::Bool(v) => Input::Bool(*v),
        Value::Int(v) => Input::Int(*v),
        Value::Double(v) => Input::Double(*v),
        Value::LongList(_) => return Err("a test cannot inject a virtual list".into()),
        Value::List(_) | Value::Record(_) => {
            let Some((slot, rest)) = levels.split_first_mut() else {
                return Err("invalid fixture storage".into());
            };
            match v {
                Value::List(items) => {
                    slot.list.reserve(items.len());
                    let mut pending = rest;
                    for item in items.iter() {
                        let (here, tail) = pending.split_at_mut(size(item));
                        slot.list.push(fill(item, here)?);
                        pending = tail;
                    }
                    Input::List(&slot.list)
                }
                Value::Record(fields) => {
                    slot.fields.reserve(fields.len());
                    let mut pending = rest;
                    for (name, item) in fields.iter() {
                        let (here, tail) = pending.split_at_mut(size(item));
                        slot.fields.push((name, fill(item, here)?));
                        pending = tail;
                    }
                    Input::Record(&slot.fields)
                }
                _ => unreachable!(),
            }
        }
    })
}

fn size(v: &Value) -> usize {
    match v {
        Value::List(items) => 1 + items.iter().map(size).sum::<usize>(),
        Value::Record(fields) => 1 + fields.values().iter().map(size).sum::<usize>(),
        _ => 0,
    }
}

pub fn with_inputs<T>(
    args: &[&Value],
    f: impl FnOnce(&[Input<'_>]) -> Result<T, String>,
) -> Result<T, String> {
    let n = args.iter().map(|v| size(v)).sum::<usize>();
    let mut storage: Vec<_> = (0..n).map(|_| Storage::default()).collect();
    let mut remaining = storage.as_mut_slice();
    let mut inputs = Vec::with_capacity(args.len());
    for value in args {
        let (here, tail) = remaining.split_at_mut(size(value));
        inputs.push(fill(value, here)?);
        remaining = tail;
    }
    f(&inputs)
}

pub fn compute(code: Vec<Instr>) -> Result<Value, String> {
    compute_in(code, Environment::default())
}

pub(super) fn compute_in(code: Vec<Instr>, environment: Environment<'_>) -> Result<Value, String> {
    let document = Document {
        title: "".into(),
        state: vec![],
        exprs: vec![Expr::new(code)],
        actions: vec![],
        nodes: vec![Node::new(
            NodeKind::Text,
            vec![Prop::new(PropKey::Text, PropValue::Expr(0))],
            vec![],
        )],
        root: 0,
        functions: vec![],
        handlers: vec![],
        sources: Box::new([]),
        meta: Record::empty(),
        extra: None,
    };
    let bytes = document.encoded()?;
    let session = Session::open_with_environment(
        decode(&bytes, DecodeProfile::Bundled).map_err(reason)?,
        Trust::App,
        &[],
        &[],
        environment.with_fact_host(&Formats::OPCODES, Formats::system().as_ref()),
    )
    .map_err(reason)?;
    let p = session
        .properties()
        .first()
        .ok_or("missing fixture expression result")?;
    export(session.values(), p.value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_input_uses_disjoint_slices() {
        let value = crate::json::parse(r#"[{"a":[1,2],"b":true},[["ok"]]]"#).unwrap();
        with_inputs(&[&value, &Value::Bool(true)], |items| {
            assert!(matches!(
                items,
                [
                    Input::List([
                        Input::Record([
                            ("a", Input::List([Input::Int(1), Input::Int(2)])),
                            ("b", Input::Bool(true))
                        ]),
                        Input::List([Input::List([Input::Text("ok")])])
                    ]),
                    Input::Bool(true)
                ]
            ));
            Ok(())
        })
        .unwrap();
    }
}
