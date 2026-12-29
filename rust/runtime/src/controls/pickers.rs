#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeValue {
    pub hours: i64,
    pub minutes: i64,
    pub seconds: Option<i64>,
}

impl TimeValue {
    pub fn field(self, index: usize) -> Option<i64> {
        match index {
            0 => Some(self.hours),
            1 => Some(self.minutes),
            2 => self.seconds,
            _ => None,
        }
    }

    pub fn set(mut self, index: usize, value: i64) -> Self {
        match index {
            0 => self.hours = value,
            1 => self.minutes = value,
            _ => self.seconds = Some(value),
        }
        self
    }
    fn last(self) -> usize {
        1 + usize::from(self.seconds.is_some())
    }
    pub fn limit(index: usize) -> i64 {
        if index == 0 { 23 } else { 59 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimeKey {
    Digit(u8),
    Move(bool),
    Leave,
    Ignore,
}

pub fn time_key(code: u16, shift: bool, busy: bool, enabled: bool) -> TimeKey {
    if !enabled || busy && !matches!(code, 48 | 53) {
        return TimeKey::Ignore;
    }
    if let Some(digit) = super::input_keys::digit(code) {
        return TimeKey::Digit(digit);
    }
    match code {
        48 => TimeKey::Move(!shift),
        124 => TimeKey::Move(true),
        123 => TimeKey::Move(false),
        53 => TimeKey::Leave,
        _ => TimeKey::Ignore,
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct TimePicker {
    pub time: TimeValue,
    pub focused: Option<usize>,
    pub replaces: bool,
}

impl TimePicker {
    pub fn begin(&mut self, field: Option<usize>) {
        self.focused = field.or(self.focused).or(Some(0));
        self.replaces = true;
    }
    pub fn end(&mut self) {
        self.focused = None;
        self.replaces = false;
    }

    pub fn select(&mut self, field: usize) -> bool {
        if self.focused == Some(field) {
            return false;
        }
        self.begin(Some(field));
        true
    }

    pub fn show(&mut self, next: TimeValue) -> bool {
        if next == self.time {
            return false;
        }
        if self
            .focused
            .is_some_and(|i| next.field(i) != self.time.field(i))
        {
            self.replaces = true;
        }
        self.apply(next);
        true
    }

    pub fn apply(&mut self, next: TimeValue) {
        self.time = next;
        self.focused = self.focused.map(|i| i.min(next.last()));
    }

    pub fn neighbor(&self, right: bool) -> usize {
        let current = self.focused.unwrap_or(0);
        if right {
            if current < self.time.last() {
                current + 1
            } else {
                0
            }
        } else {
            current.checked_sub(1).unwrap_or(self.time.last())
        }
    }

    pub fn tabs_out(&self, forward: bool) -> bool {
        self.focused.is_some_and(|field| field == if forward { self.time.last() } else { 0 })
    }

    pub fn digit(&mut self, digit: u8, busy: bool, enabled: bool) -> Option<(TimeValue, bool)> {
        if !enabled || busy {
            return None;
        }
        let i = self.focused?;
        let current = self.time.field(i)?;
        if self.replaces || current >= 10 {
            self.replaces = false;
            return Some((self.time.set(i, i64::from(digit)), false));
        }
        Some((
            self.time.set(
                i,
                current
                    .checked_mul(10)?
                    .checked_add(i64::from(digit))?
                    .min(TimeValue::limit(i)),
            ),
            true,
        ))
    }

    pub fn type_digit(&mut self, digit: u8, busy: bool, enabled: bool) -> Option<TimeValue> {
        if digit > 9 {
            return None;
        }
        let (next, advances) = self.digit(digit, busy, enabled)?;
        if advances {
            self.select(self.neighbor(true));
        }
        self.apply(next);
        Some(next)
    }

    pub fn adjust(&mut self, i: usize, up: bool, busy: bool, enabled: bool) -> Option<TimeValue> {
        if busy || !enabled {
            return None;
        }
        let value = self.time.field(i)?;
        if self.focused == Some(i) {
            self.replaces = true;
        }
        let limit = TimeValue::limit(i);
        Some(self.time.set(
            i,
            if up {
                if value >= limit { 0 } else { value + 1 }
            } else if value <= 0 {
                limit
            } else {
                value - 1
            },
        ))
    }

    pub fn enter(&mut self, i: usize, value: f64, busy: bool, enabled: bool) -> Option<TimeValue> {
        if busy || !enabled || !value.is_finite() {
            return None;
        }
        let held = self.time.field(i)?;
        let entered = value.clamp(0., TimeValue::limit(i) as f64).round() as i64;
        if entered == held {
            return None;
        }
        if self.focused == Some(i) {
            self.replaces = true;
        }
        Some(self.time.set(i, entered))
    }
}

use super::{Point, swift_max, swift_min};
use crate::model::Frame;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub hue: f64,
    pub saturation: f64,
    pub brightness: f64,
}

pub trait ColorComponents {
    fn unpack(&self, rgb: u32) -> Hsv;
    fn pack(&self, hsv: Hsv) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPart {
    Plane,
    Brightness,
}

pub struct ColorGeometry {
    pub plane: Frame,
    pub bar: Frame,
}

impl ColorGeometry {
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            plane: Frame {
                x: 0.,
                y: 0.,
                width,
                height: swift_max(0., height - 40.),
            },
            bar: Frame {
                x: 42.,
                y: height - 40.,
                width: swift_max(0., width - 84.),
                height: 29.,
            },
        }
    }
    pub fn pointer(&self, brightness: f64) -> Frame {
        Frame {
            x: self.bar.x - 6. + self.bar.width * (1. - brightness),
            y: self.bar.y - 6.,
            width: 12.,
            height: 42.,
        }
    }
    pub fn part(&self, point: Point, pointer: Frame) -> ColorPart {
        let contains = |f: Frame| {
            point.x >= f.x && point.x < f.x + f.width && point.y >= f.y && point.y < f.y + f.height
        };
        if self.bar.width > 0. && (contains(self.bar) || contains(pointer)) {
            ColorPart::Brightness
        } else {
            ColorPart::Plane
        }
    }
    pub fn pick(&self, part: ColorPart, point: Point, mut c: Hsv) -> Hsv {
        let unit = |x: f64| if x > 0. { swift_min(1., x) } else { 0. };
        match part {
            ColorPart::Plane if self.plane.width > 0. && self.plane.height > 0. => {
                c.hue = unit(point.x / self.plane.width);
                c.saturation = unit(1. - point.y / self.plane.height);
            }
            ColorPart::Brightness if self.bar.width > 0. => {
                c.brightness = unit(1. - (point.x - self.bar.x) / self.bar.width)
            }
            _ => (),
        }
        c
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorTouch {
    Press(Point),
    Drag(Point),
    Release,
    Cancel,
}

impl ColorTouch {
    pub(crate) fn moved(self, x: f64, y: f64) -> Self {
        let shift = |p: Point| Point { x: p.x + x, y: p.y + y };
        match self {
            Self::Press(p) => Self::Press(shift(p)),
            Self::Drag(p) => Self::Drag(shift(p)),
            touch => touch,
        }
    }
}

pub struct ColorPicker {
    pub color: Hsv,
    shown: Option<u32>,
    part: Option<ColorPart>,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self {
            color: Hsv {
                hue: 0.,
                saturation: 1.,
                brightness: 1.,
            },
            shown: None,
            part: None,
        }
    }
}

impl ColorPicker {
    pub fn show(
        &mut self,
        text: &str,
        codec: &impl ColorComponents,
        rules: &impl super::characters::Characters,
    ) -> Result<(), super::field::FieldError> {
        let hex = text.strip_prefix('#').unwrap_or(text);
        let digits = if hex.is_ascii() {
            hex.get(..6)
        } else {
            let mut size = 0;
            for (cluster, _) in super::characters::Clusters::new(rules, hex)?.take(6) {
                size += cluster.len();
            }
            (size == 6).then(|| &hex[..size])
        };
        let Some(next) = digits
            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
        else {
            return Ok(());
        };
        self.show_rgb(next, codec);
        Ok(())
    }

    pub fn restore(color: Hsv, shown: Option<u32>, part: Option<ColorPart>) -> Self {
        Self { color, shown, part }
    }

    pub fn tracking(&self) -> (Option<u32>, Option<ColorPart>) {
        (self.shown, self.part)
    }

    pub fn show_rgb(&mut self, next: u32, codec: &impl ColorComponents) -> bool {
        if self.shown == Some(next) {
            return false;
        }
        let read = self.shown.is_none() || next != codec.pack(self.color);
        if read {
            self.color = codec.unpack(next);
        }
        self.shown = Some(next);
        read
    }

    pub fn press(
        &mut self,
        point: Point,
        geometry: &ColorGeometry,
        shown: Option<Frame>,
        codec: &impl ColorComponents,
    ) -> u32 {
        let part = geometry.part(
            point,
            shown.unwrap_or_else(|| geometry.pointer(self.color.brightness)),
        );
        self.part = Some(part);
        self.color = geometry.pick(part, point, self.color);
        codec.pack(self.color)
    }
    pub fn drag(
        &mut self,
        mut point: Point,
        geometry: &ColorGeometry,
        codec: &impl ColorComponents,
    ) -> Option<u32> {
        let part = self.part?;
        let before = codec.pack(self.color);
        if part == ColorPart::Plane {
            point.x = swift_max(1., point.x);
        }
        self.color = geometry.pick(part, point, self.color);
        let after = codec.pack(self.color);
        (after != before).then_some(after)
    }
    pub fn release(&mut self, codec: &impl ColorComponents) -> Option<u32> {
        self.part.take().map(|_| codec.pack(self.color))
    }
    pub fn cancel(&mut self) {
        self.part = None;
    }
}

use super::characters::{Characters, Clusters};
use super::field::FieldError;
use crate::{
    layout::box_model::Size,
    model::Value,
    session::Input,
    values::{Result as ValueResult, Values},
};

impl TimeValue {
    pub fn read(values: Values<'_>, value: Value) -> ValueResult<Self> {
        let mut time = Self::default();
        if let Value::Record(record) = value {
            let (keys, items) = values.record(record)?;
            for (&k, &v) in keys.iter().zip(items) {
                match values.string(k)? {
                    "hours" => time.hours = values.integer(v).unwrap_or(0),
                    "minutes" => time.minutes = values.integer(v).unwrap_or(0),
                    "seconds" => time.seconds = values.integer(v),
                    _ => (),
                }
            }
        }
        Ok(time)
    }
    pub fn with_record<T>(self, send: impl FnOnce(Input<'_>) -> T) -> T {
        send(Input::Record(&[
            ("hours", Input::Int(self.hours)),
            ("minutes", Input::Int(self.minutes)),
            ("seconds", self.seconds.map_or(Input::Null, Input::Int)),
        ]))
    }
    pub fn fields(self) -> impl ExactSizeIterator<Item = i64> {
        (0..self.last() + 1).map(move |i| self.field(i).unwrap())
    }
    pub fn digits(self) -> impl Iterator<Item = String> {
        self.fields().map(|n| {
            if n < 10 {
                format!("0{n}")
            } else {
                n.to_string()
            }
        })
    }
}

pub fn time_key_name(name: &str, shift: bool, busy: bool, enabled: bool) -> TimeKey {
    let code = match name {
        "left" => 123,
        "right" => 124,
        "tab" => 48,
        "escape" => 53,
        _ => return TimeKey::Ignore,
    };
    time_key(code, shift, busy, enabled)
}

impl TimePicker {
    pub fn begin_focus(&mut self, enabled: bool) -> bool {
        if enabled {
            self.begin(None)
        }
        enabled
    }
    pub fn press(&mut self, key: TimeKey) -> TimeKey {
        match key {
            TimeKey::Digit(digit) if self.type_digit(digit, false, true).is_none() => TimeKey::Ignore,
            TimeKey::Move(right) if !self.select(self.neighbor(right)) => TimeKey::Ignore,
            _ => key,
        }
    }

    pub fn type_text(
        &mut self,
        text: &str,
        busy: bool,
        enabled: bool,
        rules: &impl Characters,
    ) -> Result<Option<TimeValue>, FieldError> {
        if busy || !enabled {
            return Ok(None);
        }
        let mut it = Clusters::new(rules, text)?;
        let Some((_, g)) = it.next() else {
            return Ok(None);
        };
        if it.next().is_some() {
            return Ok(None);
        }
        Ok(g.decimal
            .and_then(|digit| self.type_digit(digit, false, true)))
    }
    pub fn step(&mut self, i: usize, up: bool, busy: bool, enabled: bool) -> Option<TimeValue> {
        let next = self.adjust(i, up, busy, enabled)?;
        self.apply(next);
        Some(next)
    }
    pub fn set_field(
        &mut self,
        i: usize,
        value: f64,
        busy: bool,
        enabled: bool,
    ) -> Option<TimeValue> {
        let next = self.enter(i, value, busy, enabled)?;
        self.apply(next);
        Some(next)
    }
}

#[derive(Default)]
pub struct TimeLayout {
    pub fields: Vec<Frame>,
    pub separators: [Frame; 2],
}
impl TimeLayout {
    pub const FONT_SIZE: f32 = 13.;
    pub const FONT_WEIGHT: f32 = 400.;
    pub const FIELD_PADDING: Point = Point { x: 6., y: 4. };
    pub const FOCUS_RADIUS: f64 = 4.;

    pub fn measured<E>(time: TimeValue, size: Point, mut line: impl FnMut(&str) -> Result<Size, E>) -> Result<Self, E> {
        let mut fields = Vec::with_capacity(3);
        for digits in time.digits() {
            let text = line(&digits)?;
            fields.push(Point { x: text.width.ceil() + Self::FIELD_PADDING.x, y: text.height + Self::FIELD_PADDING.y });
        }
        let colon = line(":")?;
        let mut layout = Self::default();
        layout.update(size, &fields, Point { x: colon.width.ceil(), y: colon.height });
        Ok(layout)
    }

    pub fn arrange(
        size: Point,
        minutes: f64,
        seconds: bool,
        separator: Point,
    ) -> (impl Fn(usize, Point) -> Frame, [Frame; 2]) {
        let frame = move |s: Point, x: f64| Frame {
            x,
            y: ((size.y - s.y) / 2.).round(),
            width: s.x,
            height: s.y,
        };
        let x = if seconds {
            ((size.x - minutes) / 2.).round()
        } else {
            size.x - minutes - 30.
        };
        let field = move |index, s: Point| {
            let left = match index {
                0 => x - s.x - separator.x - 5.,
                1 => x,
                _ => x + minutes + separator.x + 5.,
            };
            frame(s, left)
        };
        (field, [frame(separator, x - separator.x - 2.), frame(separator, x + minutes + 3.)])
    }

    pub fn update(&mut self, size: Point, fields: &[Point], separator: Point) -> bool {
        self.fields.clear();
        let [_, minutes, seconds @ ..] = fields else {
            self.separators = [Frame::default(); 2];
            return false;
        };
        let (place, separators) = Self::arrange(size, minutes.x, !seconds.is_empty(), separator);
        self.fields.extend(fields.iter().enumerate().map(|(i, &s)| place(i, s)));
        self.separators = separators;
        true
    }

    pub fn contains(f: Frame, p: Point) -> bool {
        p.x >= f.x && p.x < f.x + f.width && p.y >= f.y && p.y < f.y + f.height
    }

    pub fn field(&self, p: Point) -> Option<usize> {
        self.fields.iter().position(|&f| Self::contains(f, p))
    }
}
impl ColorGeometry {
    pub fn knob(&self, hsv: Hsv) -> Frame {
        let side = 45.;
        let x = self.plane.width * hsv.hue - side / 2.;
        let y = self.plane.height * (1. - hsv.saturation) - side / 2.;
        Frame {
            x: swift_max(0., swift_min(x, self.plane.width - side)),
            y: swift_max(0., swift_min(y, self.plane.height - side)),
            width: side,
            height: side,
        }
    }
    pub fn triangles(f: Frame) -> [[Point; 3]; 2] {
        let left = f.x + 0.5;
        let right = f.x + f.width - 0.5;
        let x = (left + right) / 2.;
        [(f.y + 0.5, 6.), (f.y + f.height - 0.5, -6.)].map(|(y, d)| {
            [
                Point { x: left, y },
                Point { x: right, y },
                Point { x, y: y + d },
            ]
        })
    }
}

pub fn hex(packed: u32) -> [u8; 7] {
    let mut out = [b'#'; 7];
    for (i, digit) in out[1..].iter_mut().enumerate() {
        *digit = b"0123456789abcdef"[((packed >> (20 - i * 4)) & 15) as usize]
    }
    out
}

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;
