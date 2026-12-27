use super::super::field::tests::FixtureCharacters;
use super::*;
fn time(hours: i64, minutes: i64, seconds: Option<i64>) -> TimeValue {
    TimeValue {
        hours,
        minutes,
        seconds,
    }
}
fn edit(value: TimeValue, i: usize) -> TimePicker {
    let mut state = TimePicker::default();
    assert!(state.show(value));
    state.begin(Some(i));
    state
}
fn digits(state: &mut TimePicker, d: &[u8]) {
    for &v in d {
        state.type_digit(v, false, true).unwrap();
    }
}
#[test]
fn optional_seconds() {
    let t = time(9, 5, None);
    assert_eq!(t.digits().collect::<Vec<_>>(), ["09", "05"]);
    assert_eq!(t.field(2), None);
    let full = t.set(2, 40);
    assert_eq!(full.digits().collect::<Vec<_>>(), ["09", "05", "40"]);
    t.with_record(|v| {
        assert!(matches!(
            v,
            Input::Record([
                ("hours", Input::Int(9)),
                ("minutes", Input::Int(5)),
                ("seconds", Input::Null)
            ])
        ))
    });
}
#[test]
fn clock_fields_keep_the_time_value_digit_format() {
    let digits = |hours| time(hours, 0, None).digits().next().unwrap();
    assert_eq!(digits(0), "00");
    assert_eq!(digits(9), "09");
    assert_eq!(digits(10), "10");
    assert_eq!(digits(-1), "0-1");
}
#[test]
fn two_digits_fill_and_move_on() {
    let mut s = edit(time(9, 5, None), 0);
    digits(&mut s, &[1, 7]);
    assert_eq!(s.time, time(17, 5, None));
    assert_eq!(s.focused, Some(1));
    digits(&mut s, &[7, 5]);
    assert_eq!(s.time, time(17, 59, None));
    assert_eq!(s.focused, Some(0));
    digits(&mut s, &[2, 9]);
    assert_eq!(s.time.hours, 23);
}
#[test]
fn leading_zero_is_a_digit() {
    for (d, h, m) in [
        ([0, 9, 3, 0], 9, 30),
        ([0, 8, 0, 5], 8, 5),
        ([0, 0, 1, 5], 0, 15),
        ([1, 0, 0, 0], 10, 0),
    ] {
        let mut s = edit(time(12, 45, None), 0);
        digits(&mut s, &d);
        assert_eq!(s.time, time(h, m, None));
        assert_eq!(s.focused, Some(0));
    }
    let mut s = edit(time(12, 45, Some(50)), 0);
    digits(&mut s, &[0, 9, 0, 5, 0, 7]);
    assert_eq!(s.time, time(9, 5, Some(7)));
}
#[test]
fn host_change_restarts_only_edited_field() {
    let mut s = edit(time(9, 5, None), 0);
    digits(&mut s, &[1]);
    assert!(!s.show(time(1, 5, None)));
    assert!(s.show(time(1, 30, None)));
    assert_eq!(s.digit(4, false, true), Some((time(14, 30, None), true)));
    assert!(s.show(time(2, 30, None)));
    assert_eq!(s.digit(1, false, true), Some((time(1, 30, None), false)));
}
#[test]
fn losing_seconds_moves_to_minutes_and_replaces() {
    for (start, typed) in [(0, 2), (7, 1)] {
        let mut s = edit(time(9, 5, Some(start)), 2);
        digits(&mut s, &[typed]);
        assert!(s.show(time(9, 5, None)));
        assert_eq!(s.focused, Some(1));
        assert_eq!(s.digit(3, false, true), Some((time(9, 3, None), false)));
    }
}
#[test]
fn focus_wraps_and_ends() {
    let mut s = edit(time(1, 2, Some(3)), 2);
    assert_eq!(s.neighbor(true), 0);
    assert_eq!(s.neighbor(false), 1);
    assert!(!s.select(2));
    s.end();
    assert_eq!(s.focused, None);
    assert_eq!(s.digit(1, false, true), None);
    s.focused = Some(1);
    s.begin(None);
    assert_eq!(s.focused, Some(1));
    s.end();
    s.begin(None);
    assert_eq!(s.focused, Some(0));
}
#[test]
fn adjust_wraps_and_restarts() {
    let mut s = edit(time(23, 0, None), 0);
    assert_eq!(s.adjust(0, true, false, true).unwrap().hours, 0);
    assert_eq!(s.adjust(1, false, false, true).unwrap().minutes, 59);
    assert_eq!(s.adjust(2, true, false, true), None);
    digits(&mut s, &[1]);
    s.step(0, true, false, true);
    assert_eq!(s.digit(3, false, true), Some((time(3, 0, None), false)));
}
#[test]
fn accessible_entry_clamps_rounds_and_ignores_nonfinite() {
    let mut s = edit(time(9, 5, Some(7)), 0);
    assert_eq!(
        [99., -4., 7.6].map(|v| s.enter(0, v, false, true).unwrap().hours),
        [23, 0, 8]
    );
    assert_eq!(s.enter(2, 1e300, false, true).unwrap().seconds, Some(59));
    for v in [f64::NAN, f64::INFINITY] {
        assert!(s.enter(0, v, false, true).is_none())
    }
    assert!(s.enter(3, 3., false, true).is_none());
    digits(&mut s, &[1]);
    assert!(s.enter(0, 1., false, true).is_none());
    assert_eq!(s.digit(2, false, true).unwrap().0.hours, 12);
    s.set_field(0, 4., false, true);
    assert_eq!(s.digit(2, false, true).unwrap().0.hours, 2);
}
#[test]
fn names_codes_digits_and_disabled() {
    use TimeKey::*;
    for keys in [
        [29, 18, 19, 20, 21, 23, 22, 26, 28, 25],
        [82, 83, 84, 85, 86, 87, 88, 89, 91, 92],
    ] {
        for (i, key) in keys.into_iter().enumerate() {
            assert_eq!(time_key(key, false, false, true), Digit(i as u8))
        }
    }
    for (name, code, shift, key) in [
        ("left", 123, false, Move(false)),
        ("right", 124, false, Move(true)),
        ("tab", 48, false, Move(true)),
        ("tab", 48, true, Move(false)),
        ("escape", 53, false, Leave),
    ] {
        assert_eq!(time_key_name(name, shift, false, true), key);
        assert_eq!(time_key(code, shift, false, true), key);
        assert_eq!(time_key_name(name, shift, false, false), Ignore);
        assert_eq!(time_key(code, shift, false, false), Ignore);
        assert_eq!(
            time_key_name(name, shift, true, true),
            if matches!(code, 48 | 53) { key } else { Ignore }
        );
    }
    assert_eq!(
        [18, 124, 48, 53].map(|key| time_key(key, false, true, true)),
        [Ignore, Ignore, Move(true), Leave]
    );
    assert_eq!(time_key(51, false, false, true), Ignore);
    for name in ["1", "enter"] {
        assert_eq!(time_key_name(name, false, false, true), Ignore)
    }
}
#[test]
fn type_text_replaces_appends_and_obeys_busy_and_enabled() {
    let mut s = edit(time(9, 5, None), 0);
    for (busy, enabled) in [(true, true), (false, false)] {
        assert_eq!(
            s.type_text("1", busy, enabled, &FixtureCharacters),
            Ok(None)
        );
        assert_eq!(s.digit(1, busy, enabled), None)
    }
    for t in ["12", "a"] {
        assert_eq!(s.type_text(t, false, true, &FixtureCharacters), Ok(None))
    }
    assert_eq!(s.time, time(9, 5, None));
    for (t, h, m) in [("1", 1, 5), ("7", 17, 5), ("٤", 17, 4)] {
        assert_eq!(
            s.type_text(t, false, true, &FixtureCharacters),
            Ok(Some(time(h, m, None)))
        );
    }
    assert_eq!(s.focused, Some(1));
}
#[test]
fn accessible_edits_obey_busy_and_enabled() {
    let mut s = TimePicker::default();
    assert!(!s.begin_focus(false));
    assert!(s.focused.is_none());
    assert!(s.begin_focus(true));
    assert_eq!(s.focused, Some(0));
    assert!(s.show(time(23, 0, None)));
    for (busy, enabled) in [(true, true), (false, false)] {
        assert!(s.step(0, true, busy, enabled).is_none());
        assert!(s.set_field(0, 12., busy, enabled).is_none());
        assert!(s.adjust(0, true, busy, enabled).is_none());
        assert!(s.enter(0, 12., busy, enabled).is_none());
    }
    assert_eq!(s.time, time(23, 0, None));
    assert_eq!(s.step(0, true, false, true).unwrap().hours, 0);
    assert_eq!(s.time.hours, 0);
    assert_eq!(s.step(1, false, false, true).unwrap().minutes, 59);
    assert_eq!(s.time.minutes, 59);
    assert_eq!(s.set_field(0, 12., false, true).unwrap().hours, 12);
    assert_eq!(s.time.hours, 12);
}
#[test]
fn centered_minutes_only_with_seconds() {
    let mut l = TimeLayout::default();
    let f = Point { x: 22., y: 21. };
    let sep = Point { x: 4., y: 17. };
    let size = Point { x: 120., y: 30. };
    assert!(l.update(size, &[f, f], sep));
    assert_eq!(
        l.fields,
        [37., 68.].map(|x| Frame {
            x,
            y: 5.,
            width: 22.,
            height: 21.
        })
    );
    assert_eq!(
        l.separators[0],
        Frame {
            x: 62.,
            y: 7.,
            width: 4.,
            height: 17.
        }
    );
    assert!(l.update(size, &[f, f, f], sep));
    assert_eq!(
        l.fields.iter().map(|f| f.x).collect::<Vec<_>>(),
        [18., 49., 80.]
    );
    assert_eq!(l.separators.map(|f| f.x), [43., 74.]);
    assert_eq!(l.field(Point { x: 80., y: 10. }), Some(2));
    assert_eq!(l.field(Point { x: 45., y: 10. }), None);
    assert!(!l.update(size, &[], sep));
}
#[test]
fn knob_pointer_and_triangles() {
    let g = ColorGeometry::new(350., 122.);
    assert_eq!(
        g.plane,
        Frame {
            x: 0.,
            y: 0.,
            width: 350.,
            height: 82.
        }
    );
    assert_eq!(
        g.bar,
        Frame {
            x: 42.,
            y: 82.,
            width: 266.,
            height: 29.
        }
    );
    for (hue, saturation, x, y) in [
        (0.5, 0.5, 152.5, 18.5),
        (0., 1., 0., 0.),
        (1., 0., 305., 37.),
    ] {
        assert_eq!(
            g.knob(Hsv {
                hue,
                saturation,
                brightness: 1.
            }),
            Frame {
                x,
                y,
                width: 45.,
                height: 45.
            }
        );
    }
    for (value, x) in [(1., 36.), (0., 302.)] {
        assert_eq!(
            g.pointer(value),
            Frame {
                x,
                y: 76.,
                width: 12.,
                height: 42.
            }
        );
        let [upper, lower] = ColorGeometry::triangles(g.pointer(value));
        assert_eq!(upper[2], Point { x: x + 6., y: 82.5 });
        assert_eq!(
            lower[2],
            Point {
                x: x + 6.,
                y: 111.5
            }
        )
    }
    assert_eq!(ColorGeometry::new(60., 122.).bar.width, 0.);
}
#[test]
fn first_color_is_read_even_if_equivalent() {
    struct Echo(bool);
    impl ColorComponents for Echo {
        fn unpack(&self, rgb: u32) -> Hsv {
            assert_eq!(rgb, 0xff0000);
            assert!(self.0);
            Hsv {
                hue: 1.,
                saturation: 1.,
                brightness: 1.,
            }
        }
        fn pack(&self, _: Hsv) -> u32 {
            0xff0000
        }
    }
    let mut c = ColorPicker::default();
    c.show("１23456", &Echo(false), &FixtureCharacters).unwrap();
    assert_eq!(c.color.hue, 0.);
    assert_eq!(c.shown, None);
    for first in [true, false] {
        c.show("#ff0000", &Echo(first), &FixtureCharacters).unwrap();
        assert_eq!(c.color.hue, 1.)
    }
}
