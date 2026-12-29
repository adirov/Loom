use loom_runtime::controls::pickers::{TimeKey, TimePicker, TimeValue};

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct ClockFields {
    hours: i64,
    minutes: i64,
    seconds: i64,
    has_seconds: bool,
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

impl PickerEdit {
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
        let TimeValue {
            hours,
            minutes,
            seconds,
        } = picker.time;
        Self {
            time: ClockFields {
                hours,
                minutes,
                seconds: seconds.unwrap_or_default(),
                has_seconds: seconds.is_some(),
            },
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
