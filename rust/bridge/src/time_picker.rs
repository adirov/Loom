use crate::{scroll::ControlRect, vectors::LoomVectorPoint};
use loom_runtime::controls::{
    Point,
    pickers::{TimeKey, TimeLayout, TimePicker, TimeValue},
};

#[derive(Default)]
#[repr(C)]
pub struct Metrics {
    font_size: f64,
    weight: f64,
    padding_x: f64,
    padding_y: f64,
    radius: f64,
}

pub fn metrics() -> Metrics {
    Metrics {
        font_size: TimeLayout::FONT_SIZE.into(),
        weight: TimeLayout::FONT_WEIGHT.into(),
        padding_x: TimeLayout::FIELD_PADDING.x,
        padding_y: TimeLayout::FIELD_PADDING.y,
        radius: TimeLayout::FOCUS_RADIUS,
    }
}

#[derive(Default)]
#[repr(C)]
pub struct Separators {
    first: ControlRect,
    second: ControlRect,
}

pub fn layout(width: f64, height: f64, colon_width: f64, colon_height: f64, fields: &mut [ControlRect]) -> Separators {
    let Some(minutes) = fields.get(1) else { return Separators::default() };
    let (place, [first, second]) = TimeLayout::arrange(
        Point { x: width, y: height },
        minutes.width,
        fields.len() > 2,
        Point { x: colon_width, y: colon_height },
    );
    for (index, field) in fields.iter_mut().enumerate() {
        *field = place(index, Point { x: field.width, y: field.height }).into();
    }
    Separators { first: first.into(), second: second.into() }
}

#[derive(Default)]
#[repr(C)]
pub struct Frames {
    hours: ControlRect,
    minutes: ControlRect,
    seconds: ControlRect,
    separators: Separators,
}

pub fn frames(size: LoomVectorPoint, colon: LoomVectorPoint, sizes: [LoomVectorPoint; 3], has_seconds: bool) -> Frames {
    let mut fields = sizes.map(|p| ControlRect { width: p.x, height: p.y, ..ControlRect::default() });
    let count = if has_seconds { 3 } else { 2 };
    let separators = layout(size.x, size.y, colon.x, colon.y, &mut fields[..count]);
    let [hours, minutes, seconds] = fields;
    Frames { hours, minutes, seconds, separators }
}

pub fn contains(mut field: ControlRect, x: f64, y: f64) -> bool {
    if field.width < 0. {
        field.x += field.width;
        field.width = -field.width;
    }
    if field.height < 0. {
        field.y += field.height;
        field.height = -field.height;
    }
    TimeLayout::contains(field.into(), Point { x, y })
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct ClockFields {
    hours: i64,
    minutes: i64,
    seconds: i64,
    has_seconds: bool,
}

impl From<TimeValue> for ClockFields {
    fn from(t: TimeValue) -> Self {
        Self {
            hours: t.hours,
            minutes: t.minutes,
            seconds: t.seconds.unwrap_or_default(),
            has_seconds: t.seconds.is_some(),
        }
    }
}

impl From<ClockFields> for TimeValue {
    fn from(t: ClockFields) -> Self {
        Self {
            hours: t.hours,
            minutes: t.minutes,
            seconds: t.has_seconds.then_some(t.seconds),
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct PickerEdit {
    time: ClockFields,
    focused: isize,
    replaces: bool,
    accepted: bool,
    advances: bool,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Press {
    state: PickerEdit,
    action: i8,
}

impl PickerEdit {
    pub fn ignored(self) -> Press {
        Press { state: self.rejected(), action: key(TimeKey::Ignore) }
    }

    pub fn press(self, action: TimeKey) -> Press {
        let mut picker = self.picker();
        let previous = picker.focused;
        let action = picker.press(action);
        let state = Self::result(picker, action != TimeKey::Ignore, previous != picker.focused);
        Press { state, action: key(action) }
    }

    pub fn begin(self, field: isize, enabled: bool) -> Self {
        if !enabled {
            return self.rejected();
        }
        self.update(|p| {
            p.begin(field.try_into().ok());
            true
        })
    }

    pub fn picker(self) -> TimePicker {
        TimePicker {
            time: self.time.into(),
            focused: self.focused.try_into().ok(),
            replaces: self.replaces,
        }
    }

    pub fn rejected(self) -> Self {
        Self {
            accepted: false,
            advances: false,
            ..self
        }
    }

    pub fn update(self, run: impl FnOnce(&mut TimePicker) -> bool) -> Self {
        let mut picker = self.picker();
        let accepted = run(&mut picker);
        Self::result(picker, accepted, false)
    }

    pub fn edit(self, run: impl FnOnce(&mut TimePicker) -> Option<(TimeValue, bool)>) -> Self {
        let mut picker = self.picker();
        let Some((time, advances)) = run(&mut picker) else {
            return self.rejected();
        };
        picker.time = time;
        Self::result(picker, true, advances)
    }

    fn result(picker: TimePicker, accepted: bool, advances: bool) -> Self {
        Self {
            time: picker.time.into(),
            focused: picker.focused.map_or(-1, |i| i as isize),
            replaces: picker.replaces,
            accepted,
            advances,
        }
    }
}

#[test]
fn disabled_time_picker_does_not_focus_an_explicit_field() {
    let state = PickerEdit {
        time: ClockFields::default(),
        focused: -1,
        replaces: false,
        accepted: false,
        advances: false,
    };
    let result = state.begin(1, false);
    assert!(!result.accepted);
    assert_eq!(result.focused, -1);
    assert!(!result.replaces);
    let enabled = state.begin(1, true);
    assert!(enabled.accepted);
    assert_eq!(enabled.focused, 1);
    assert!(enabled.replaces);
}

pub fn key(key: TimeKey) -> i8 {
    match key {
        TimeKey::Digit(digit) => digit as i8,
        TimeKey::Move(false) => -1,
        TimeKey::Move(true) => -2,
        TimeKey::Leave => -3,
        TimeKey::Ignore => -4,
    }
}

#[test]
fn time_picker_key_edits_commit_once_and_keep_pending_digits_when_blocked() {
    use loom_runtime::controls::pickers::{time_key, time_key_name};

    let start = PickerEdit::result(TimePicker::default(), false, false);
    let press = |state: PickerEdit, code| state.press(time_key(code, false, false, true));
    assert!(!press(start, 18).state.accepted);
    let first = press(start.begin(0, true), 18);
    assert_eq!(first.action, 1);
    assert_eq!(first.state.time.hours, 1);
    assert!(!first.state.advances);
    assert!(!first.state.replaces);

    for (busy, enabled) in [(true, true), (false, false)] {
        for key in [time_key(25, false, busy, enabled), time_key_name("right", false, busy, enabled)] {
            let refused = first.state.press(key);
            assert_eq!(refused.action, -4);
            assert!(!refused.state.accepted);
            assert_eq!(refused.state.picker(), first.state.picker());
        }
    }

    let second = press(first.state, 26);
    assert_eq!(second.action, 7);
    assert_eq!(second.state.time.hours, 17);
    assert_eq!(second.state.focused, 1);
    assert!(second.state.advances && second.state.replaces);
    let zero = press(second.state, 82);
    let next = press(zero.state, 87);
    assert_eq!(next.state.time.minutes, 5);
    assert_eq!(next.state.focused, 0);
    let back = next.state.press(time_key_name("tab", true, true, true));
    assert_eq!(back.action, -1);
    assert_eq!(back.state.focused, 1);
    assert_eq!(press(back.state, 53).action, -3);
}

#[test]
fn time_picker_field_frames_and_pointer_edges_match_measured_layout() {
    use loom_runtime::{layout::box_model::Size, model::Frame};

    let style = metrics();
    assert_eq!((style.font_size, style.weight, style.radius), (13., 400., 4.));
    for scale in [1., 1.5, 2.] {
        for seconds in [None, Some(7)] {
            let time = TimeValue { hours: 9, minutes: 41, seconds };
            let size = Point { x: 119.5 * scale, y: 29.5 * scale };
            let measure = |text: &str| {
                let (width, height) = match text {
                    "09" => (16.25, 16.),
                    "41" => (15., 17.),
                    "07" => (17., 16.5),
                    ":" => (3.25, 15.5),
                    _ => unreachable!(),
                };
                Size { width: width * scale, height: height * scale }
            };
            let reference = TimeLayout::measured(time, size, |s| Ok::<_, ()>(measure(s))).unwrap();
            let mut fields: Vec<_> = time.digits().map(|digits| {
                let line = measure(&digits);
                ControlRect {
                    width: line.width.ceil() + style.padding_x,
                    height: line.height + style.padding_y,
                    ..ControlRect::default()
                }
            }).collect();
            let colon = measure(":");
            let pair = layout(size.x, size.y, colon.width.ceil(), colon.height, &mut fields);
            assert_eq!(reference.separators, [Frame::from(pair.first), Frame::from(pair.second)]);
            for (index, field) in fields.into_iter().enumerate() {
                assert_eq!(reference.fields[index], Frame::from(field));
                assert!(contains(field, field.x, field.y));
                assert!(!contains(field, field.x + field.width, field.y));
                assert!(!contains(field, field.x, field.y + field.height));
                assert!(!contains(field, pair.first.x, pair.first.y));
            }
        }
    }
}
