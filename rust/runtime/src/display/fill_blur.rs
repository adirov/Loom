use super::effects::Fields;
use crate::{
    model::Value,
    values::{Result, Values},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillBlur {
    pub radius: [f32; 2],
    pub scale: [f32; 2],
    pub flags: u32,
    pub within: [f32; 4],
}

pub(super) fn axes(values: Values<'_>, v: Value) -> Option<[f64; 2]> {
    let number = |v| values.double(v).filter(|x| x.is_finite());
    if let Value::List(r) = v {
        let &[x, y] = values.list(r).ok()? else {
            return None;
        };
        Some([number(x)?, number(y)?])
    } else {
        Some([number(v)?; 2])
    }
}

pub(super) fn pass(values: Values<'_>, record: Value) -> Option<FillBlur> {
    let Value::Record(id) = record else {
        return None;
    };
    let (keys, _) = values.record(id).ok()?;
    for &key in keys {
        if !matches!(
            values.string(key).ok()?,
            "blur" | "scale" | "edge" | "linear" | "within"
        ) {
            return None;
        }
    }
    let fields = Fields { values, record };
    let radius = axes(values, fields.find("blur").ok()??)?.map(|v| v.clamp(0., 100.) as f32);
    let scale = match fields.find("scale").ok()? {
        None => [1.; 2],
        Some(v) => axes(values, v)?.map(|v| v.clamp(0.125, 1.) as f32),
    };
    let mut flags = match fields.find("edge").ok()? {
        None => 0,
        Some(Value::String(id)) => match values.string(id).ok()? {
            "clear" => 0,
            "extend" => 1,
            _ => return None,
        },
        _ => return None,
    };
    match fields.find("linear").ok()? {
        None | Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => flags |= 2,
        _ => return None,
    }
    let mut within = [0.; 4];
    if let Some(value) = fields.find("within").ok()? {
        let Value::List(r) = value else { return None };
        let items = values.list(r).ok()?;
        if items.len() != 4 {
            return None;
        }
        for (component, &item) in within.iter_mut().zip(items) {
            *component = values.double(item).filter(|x| x.is_finite())? as f32;
        }
        if within[2] <= 0. || within[3] <= 0. {
            return None;
        }
        flags |= 5;
    }
    Some(FillBlur {
        radius,
        scale,
        flags,
        within,
    })
}

pub(super) fn effect_passes(fields: &Fields<'_>) -> Result<Option<Vec<FillBlur>>> {
    let Some(value) = fields.find("passes")? else {
        return Ok(Some(Vec::new()));
    };
    if value == Value::Null {
        return Ok(Some(Vec::new()));
    }
    let Value::List(range) = value else {
        return Ok(None);
    };
    let items = fields.values.list(range)?;
    if items.len() > 8 {
        return Ok(None);
    }
    let mut result = Vec::with_capacity(items.len());
    for &item in items {
        let Some(blur) = pass(fields.values, item) else {
            return Ok(None);
        };
        result.push(blur);
    }
    Ok(Some(result))
}

#[cfg(test)]
pub(super) fn trailing(fields: &Fields<'_>) -> Result<Vec<FillBlur>> {
    let Some(items) = fields.list("passes")? else {
        return Ok(Vec::new());
    };
    if items.len() > 8 {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    for &item in items {
        let nested = Fields {
            values: fields.values,
            record: item,
        };
        if nested.find("shader")?.is_some() {
            result.clear();
        } else if let Some(blur) = pass(fields.values, item) {
            result.push(blur);
        } else {
            return Ok(Vec::new());
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::Constants, session::Input, values::Arena};

    fn blurs(passes: &[Input<'_>]) -> Vec<FillBlur> {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(&[("passes", Input::List(passes))])
            .value(&constants, &mut arena)
            .unwrap();
        trailing(&Fields {
            values: Values {
                constants: &constants,
                arena: &arena,
            },
            record,
        })
        .unwrap()
    }

    #[test]
    fn blur_chains_validate_count_axes_rect_and_flags() {
        let pass = Input::Record(&[
            ("blur", Input::List(&[Input::Int(122), Input::Int(-1)])),
            ("scale", Input::List(&[Input::Double(0.01), Input::Int(3)])),
            (
                "within",
                Input::List(&[Input::Int(2), Input::Int(-3), Input::Int(4), Input::Int(5)]),
            ),
            ("linear", Input::Bool(true)),
        ]);
        let expected = FillBlur {
            radius: [100., 0.],
            scale: [0.125, 1.],
            flags: 7,
            within: [2., -3., 4., 5.],
        };
        assert_eq!(blurs(&[pass; 8]), vec![expected; 8]);
        assert!(blurs(&[pass; 9]).is_empty());
        assert!(blurs(&[Input::Record(&[("blur", Input::List(&[Input::Int(1)]))])]).is_empty());
        assert!(
            blurs(&[Input::Record(&[
                ("blur", Input::Int(1)),
                ("edge", Input::Text("bad"))
            ])])
            .is_empty()
        );
        assert!(
            blurs(&[Input::Record(&[
                ("blur", Input::Int(1)),
                ("within", Input::List(&[Input::Int(0); 4]))
            ])])
            .is_empty()
        );
    }

    #[test]
    fn only_blurs_after_the_last_program_are_applied_to_the_final_picture() {
        let a = Input::Record(&[("blur", Input::Double(0.5))]);
        let b = Input::Record(&[("shader", Input::Text("color"))]);
        let c = Input::Record(&[("blur", Input::Int(2)), ("edge", Input::Text("extend"))]);
        assert_eq!(
            blurs(&[a, b, c]),
            vec![FillBlur {
                radius: [2.; 2],
                scale: [1.; 2],
                flags: 1,
                within: [0.; 4]
            }]
        );
    }
}
