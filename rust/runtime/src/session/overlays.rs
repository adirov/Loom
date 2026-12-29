use super::*;
use crate::page::effects::{Call, Options, Place, Sides, draws};

const LONGEST_NUMBER: usize = 64;

fn number(values: Values<'_>, value: Option<Value>) -> Option<f64> {
    match value? {
        Value::Int(whole) => Some(whole as f64),
        Value::Double(real) => Some(real),
        Value::Bool(flag) => Some(f64::from(u8::from(flag))),
        Value::String(id) => values.string(id).ok().filter(|text| text.len() <= LONGEST_NUMBER)?.parse().ok(),
        _ => None,
    }
}

fn finite(values: Values<'_>, value: Option<Value>) -> Option<f64> {
    number(values, value).filter(|n| n.is_finite())
}

fn text(values: Values<'_>, value: Option<Value>) -> Option<&str> {
    match value? {
        Value::String(id) => values.string(id).ok(),
        _ => None,
    }
}

fn place(values: Values<'_>, value: Value) -> Place {
    if let Some(id) = text(values, Some(value)) {
        return Place::Named(id.to_owned());
    }
    let Value::List(range) = value else { return Place::Nowhere };
    match values.list(range).ok().filter(|sides| sides.len() == 4).map(|sides| sides.iter().map(|&side| finite(values, Some(side))).collect::<Option<Vec<_>>>()) {
        Some(Some(sides)) => Place::Rect(Frame { x: sides[0], y: sides[1], width: sides[2], height: sides[3] }),
        _ => Place::Nowhere,
    }
}

fn then(values: Values<'_>, value: Option<Value>) -> Option<String> {
    let Some(Value::Record(id)) = value else { return None };
    let (keys, fields) = values.record(id).ok()?;
    let at = keys.iter().rposition(|&key| values.string(key) == Ok("then"))?;
    text(values, Some(fields[at])).filter(|name| !name.is_empty()).map(str::to_owned)
}

fn options(values: Values<'_>, value: Option<Value>) -> Options {
    let mut options = Options::default();
    let Some(Value::Record(id)) = value else { return options };
    let Ok((keys, fields)) = values.record(id) else { return options };
    for (&key, &field) in keys.iter().zip(fields) {
        let field = Some(field);
        match values.string(key).unwrap_or_default() {
            "then" => options.then = text(values, field).filter(|name| !name.is_empty()).map(str::to_owned),
            "elevation" => options.elevation = number(values, field).unwrap_or(50.),
            "scale" => options.scale = number(values, field).unwrap_or(2.),
            "anchor" => options.anchor = text(values, field).unwrap_or("center").to_owned(),
            "inset" => options.inset = number(values, field).unwrap_or(0.),
            "duration" => options.duration = number(values, field),
            "size" => {
                options.size = match field {
                    Some(Value::List(range)) => values.list(range).ok().map(|sides| Sides::Two(number(values, sides.first().copied()), number(values, sides.get(1).copied()))),
                    _ => number(values, field).map(Sides::One),
                }
            }
            _ => {}
        }
    }
    options
}

fn call(values: Values<'_>, function: &str, args: &[Value], is_whole: bool) -> Option<Option<Call>> {
    let flies = match function {
        "effects.play" => false,
        "effects.fly" => true,
        _ => return None,
    };
    let name = text(values, args.first().copied()).filter(|name| draws(name))?;
    let to = if flies { 2 } else { 1 };
    let Some(at) = text(values, args.get(to).copied()) else { return Some(None) };
    let given = args.get(to + 1).copied();
    Some(Some(if is_whole {
        Call { flies, name: name.to_owned(), from: if flies { place(values, args[1]) } else { Place::Nowhere }, at: at.to_owned(), options: options(values, given) }
    } else {
        Call { flies, name: String::new(), from: Place::Nowhere, at: String::new(), options: Options { then: then(values, given), ..Options::default() } }
    }))
}

impl Session<'_> {
    pub(super) fn keep_overlays(&mut self) {
        if self.frame.effects.is_empty() {
            return;
        }
        let mut kept = Vec::new();
        let mut taken = Vec::new();
        let limit = crate::page::effects::limit(self.trust);
        let mut queued = self.overlays.len();
        for (index, effect) in self.frame.effects.iter().enumerate() {
            let Effect::Action { function, args, .. } = effect else { continue };
            let name = self.document.functions.get(*function as usize).and_then(|id| self.document.constants.string(*id));
            if let Some(found) = name.and_then(|name| call(self.values(), name, args, queued < limit)) {
                taken.push(index);
                kept.extend(found.filter(|_| queued < limit * 2));
                queued += 1;
            }
        }
        for index in taken.into_iter().rev() {
            self.frame.effects.remove(index);
        }
        self.overlays.extend(kept);
    }

    pub(crate) fn take_overlays(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.overlays)
    }
}
