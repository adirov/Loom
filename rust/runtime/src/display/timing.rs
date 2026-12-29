use crate::layout::style::Input;
use crate::model::{Trust, Value};
use crate::values::Values;
use loom_motion::{Curve, CurveKind, KeyframeOptions, Preset, Timing};

pub(crate) const MOST_FRAMES: usize = 512;
const MOST_NESTED: usize = 64;

type Found<'a> = Vec<(&'a str, Value)>;

pub(crate) fn field(fields: &Found<'_>, name: &str) -> Option<Value> {
    fields.iter().rev().find(|(key, _)| *key == name).map(|&(_, value)| value)
}

pub(crate) fn fields<'a>(values: Values<'a>, value: Value) -> Option<Found<'a>> {
    let Value::Record(id) = value else { return None };
    let (keys, items) = values.record(id).ok()?;
    let named = keys.iter().zip(items).map(|(&key, &item)| values.string(key).ok().map(|key| (key, item)));
    named.collect()
}

pub(crate) fn text<'a>(values: Values<'a>, value: Value) -> Option<&'a str> {
    let Value::String(id) = value else { return None };
    values.string(id).ok()
}

pub(crate) fn truthy(values: Values<'_>, value: Value) -> bool {
    crate::layout::page::input(values, value).is_ok_and(Input::truthy)
}

fn most(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

fn least(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

pub fn clamped([a, b, c, d]: [f64; 4]) -> Option<Timing> {
    if ![a, b, c, d].iter().all(|v| v.is_finite()) {
        return None;
    }
    let (across, along) = (|v: f64| v.clamp(0.0, 1.0), |v: f64| v.clamp(-10.0, 10.0));
    Some(Timing::Bezier([across(a), along(b), across(c), along(d)]))
}

fn space(c: char) -> bool {
    matches!(c, '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

fn cubic(name: &str) -> Option<Timing> {
    let inside = name.strip_suffix(')')?;
    let (function, arguments) = inside.split_at_checked(inside.find('(')?)?;
    if !function.eq_ignore_ascii_case("cubicbezier") && !function.eq_ignore_ascii_case("cubic-bezier") {
        return None;
    }
    let mut points = [0.0; 4];
    let mut count = 0;
    for part in arguments[1..].split(',').filter(|part| !part.is_empty()) {
        *points.get_mut(count)? = crate::number::parse_double(part.trim_matches(space))?;
        count += 1;
    }
    if count == 4 { clamped(points) } else { None }
}

pub fn named_timing(name: &str) -> Option<Timing> {
    Preset::named(name).map(Timing::Preset).or_else(|| cubic(name))
}

pub(crate) fn timing(values: Values<'_>, value: Value) -> Option<Timing> {
    match value {
        Value::String(_) => text(values, value).and_then(named_timing),
        Value::List(range) => {
            let &[a, b, c, d] = values.list(range).ok()? else { return None };
            clamped([values.double(a)?, values.double(b)?, values.double(c)?, values.double(d)?])
        }
        _ => None,
    }
}

pub(crate) fn timed(timing: Timing, duration: f64, delay: f64) -> Curve {
    let kind = match timing {
        Timing::Preset(preset) => CurveKind::Preset(preset),
        Timing::Bezier(points) => CurveKind::Bezier(points),
    };
    Curve::new(kind, duration, delay)
}

fn sprung(name: &str, bounce: f64, delay: f64) -> Option<Curve> {
    Some(match name {
        "spring" | "smooth" => Curve::spring(0.5, bounce, delay),
        "bouncy" => Curve::spring(0.5, 0.3, delay),
        "snappy" => Curve::spring(0.3, 0.15, delay),
        "interactive" => Curve::spring(0.15, 0.0, delay),
        _ => return None,
    })
}

fn stretched(mut curve: Curve, over: f64, duration: f64) -> Curve {
    if let CurveKind::Spring { spring_duration, .. } = &mut curve.kind {
        *spring_duration = over;
    }
    curve.duration = duration;
    curve
}

fn spread<'a>(values: Values<'a>, mut found: Found<'a>) -> Found<'a> {
    for _ in 0..MOST_NESTED {
        let call = ["curve", "value"].into_iter().find_map(|key| {
            field(&found, key).and_then(|value| fields(values, value)).map(|call| (key, call))
        });
        let Some((key, mut call)) = call else { break };
        found.retain(|(name, _)| *name != key);
        call.retain(|(name, _)| found.iter().all(|(own, _)| own != name));
        call.append(&mut found);
        found = call;
    }
    found
}

pub fn named_curve(name: &str) -> (f64, Option<Curve>) {
    let curve = sprung(name, 0.0, 0.0).or_else(|| named_timing(name).map(|t| timed(t, 0.25, 0.0)));
    match curve {
        Some(curve) => (curve.duration, Some(curve)),
        None => (crate::number::parse_double(name).unwrap_or(0.0), None),
    }
}

pub fn input_curve(input: crate::session::Input<'_>) -> (f64, Option<Curve>) {
    let constants = crate::binary::Constants::default();
    let mut arena = crate::values::Arena::default();
    let Ok(value) = input.value(&constants, &mut arena) else { return (0.0, None) };
    curve(Values { constants: &constants, arena: &arena }, value)
}

pub(crate) fn curve(values: Values<'_>, value: Value) -> (f64, Option<Curve>) {
    let whole = |curve: Curve| (curve.duration, Some(curve));
    match value {
        Value::List(_) => timing(values, value).map_or((0.0, None), |t| whole(timed(t, 0.25, 0.0))),
        Value::String(_) => text(values, value).map_or((0.0, None), named_curve),
        Value::Record(_) => match fields(values, value) {
            Some(found) => described(values, &spread(values, found)),
            None => (0.0, None),
        },
        _ => {
            let duration = values.double(value);
            (duration.unwrap_or(if truthy(values, value) { 0.25 } else { 0.0 }), None)
        }
    }
}

fn described(values: Values<'_>, found: &Found<'_>) -> (f64, Option<Curve>) {
    let whole = |curve: Curve| (curve.duration, Some(curve));
    let number = |name: &str| field(found, name).and_then(|value| values.double(value));
    let plays = |v: f64| v.is_finite() && v > 0.0;
    let delay = most(0.0, number("delay").unwrap_or(0.0));
    if let Some(response) = number("spring").or_else(|| number("response")) {
        let curve = Curve::spring(response, number("bounce").unwrap_or(0.0), delay);
        let Some(duration) = number("duration") else { return whole(curve) };
        let given = number("springDuration");
        if !plays(duration) || given.is_some_and(|given| !plays(given)) {
            return (0.0, None);
        }
        let over = given.map_or(curve.duration, |given| given.clamp(0.001, 10.0));
        return whole(stretched(curve, over, least(10.0, duration)));
    }
    if let Some(stiffness) = number("stiffness") {
        let mass = least(10_000.0, most(0.01, number("mass").unwrap_or(1.0)));
        let stiffness = most(0.01, stiffness);
        let damping = most(0.0, number("damping").unwrap_or_else(|| 2.0 * (stiffness * mass).sqrt()));
        let curve = Curve::stiff(mass, stiffness, damping, delay);
        let (Some(over), Some(duration)) = (number("springDuration"), number("duration")) else {
            return whole(curve);
        };
        if !plays(over) || !plays(duration) {
            return (0.0, None);
        }
        return whole(stretched(curve, over.clamp(0.001, 10.0), duration.clamp(0.001, 10.0)));
    }
    let first = field(found, "value").or_else(|| field(found, "_0"));
    let first_number = first.and_then(|value| values.double(value));
    let duration = number("duration").or(first_number).map(|v| most(0.0, least(10.0, v)));
    let named = field(found, "curve").or(if first_number.is_none() { first } else { None });
    let named = named.or_else(|| field(found, "case"));
    let bounce = number("bounce").unwrap_or(0.0);
    let spring = named.and_then(|value| text(values, value)).and_then(|name| sprung(name, bounce, delay));
    if let Some(curve) = spring {
        return match duration {
            Some(duration) if !(duration > 0.0) => (0.0, None),
            Some(duration) => whole(stretched(curve, curve.duration, duration)),
            None => whole(curve),
        };
    }
    let timing = named.and_then(|value| timing(values, value)).unwrap_or(Timing::Preset(Preset::Default));
    whole(timed(timing, duration.unwrap_or(0.25), delay))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionLimits {
    pub duration: f64,
    pub repeats: f32,
    pub blur: f64,
    pub replicas: u16,
    pub morphology: f64,
    pub argument: f64,
    pub samples: bool,
    pub draws_pins: bool,
    pub particles: usize,
}

impl MotionLimits {
    pub const TRUSTED: Self = Self { duration: 600.0, repeats: f32::INFINITY, blur: 200.0, replicas: 1000, morphology: 64., argument: f32::MAX as f64, samples: true, draws_pins: false, particles: 1500 };
    pub const UNTRUSTED: Self = Self { duration: 10.0, repeats: 100.0, blur: 30.0, replicas: 64, morphology: 8., argument: 64.0, samples: false, draws_pins: false, particles: 300 };

    pub fn of(trust: Trust) -> Self {
        if trust == Trust::Untrusted { Self::UNTRUSTED } else { Self::TRUSTED }
    }

    pub fn scene_animation(
        &self,
        values: Values<'_>,
        props: &[crate::session::EvaluatedProperty],
    ) -> (f64, Option<Curve>) {
        let Some(prop) = props.iter().rev().find(|p| {
            p.action.is_none() && p.key == super::effects::key::ANIMATION && p.value != Value::Null
        }) else {
            return (0., None);
        };
        let (duration, timing) = curve(values, prop.value);
        (duration, timing.map(|c| self.curve(c)))
    }

    pub(crate) fn curve(&self, mut curve: Curve) -> Curve {
        let playing = curve.playing_duration();
        if let CurveKind::Spring { spring_duration, .. } = &mut curve.kind
            && *spring_duration == 0.0
            && playing > self.duration
            && playing < f64::from(f32::MAX)
        {
            *spring_duration = self.duration;
            curve.duration = self.duration;
        }
        curve
    }

    pub(crate) fn options(&self, options: &mut KeyframeOptions) {
        options.duration = least(options.duration, self.duration);
        options.delay = least(options.delay, self.duration);
        options.repeat_count = options.repeat_count.min(self.repeats);
    }
}
