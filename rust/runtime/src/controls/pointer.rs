use super::Point;

#[derive(Clone, Copy, Debug)]
pub struct PressTravel {
    pub start: Point,
    pub is_drag: bool,
}

impl PressTravel {
    pub const DRAG_THRESHOLD: f64 = 3.0;
    pub const LONG_PRESS_TOLERANCE: f64 = 2.0;

    pub fn new(start: Point) -> Self {
        Self {
            start,
            is_drag: false,
        }
    }

    #[inline]
    pub fn reaches(point: Point, start: Point, threshold: f64) -> bool {
        point != start && (point.x - start.x).hypot(point.y - start.y) >= threshold
    }

    #[inline]
    pub fn move_to(&mut self, point: Point, threshold: f64) {
        self.is_drag = self.is_drag || Self::reaches(point, self.start, threshold);
    }

    #[inline]
    pub fn allows_window_hold(&self, point: Point) -> bool {
        self.allows_long_press(point)
            && self.start.x - point.x < Self::LONG_PRESS_TOLERANCE
            && point.y - self.start.y < Self::LONG_PRESS_TOLERANCE
    }

    pub fn allows_long_press(&self, point: Point) -> bool {
        !self.is_drag
            && (point.x - self.start.x).abs() <= Self::LONG_PRESS_TOLERANCE
            && (point.y - self.start.y).abs() <= Self::LONG_PRESS_TOLERANCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn drag_latches_at_threshold() {
        let mut press = PressTravel::new(point(40., 60.));
        press.move_to(point(42., 62.), 3.);
        assert!(!press.is_drag);
        press.move_to(point(40., 57.), 3.);
        assert!(press.is_drag);
        press.move_to(press.start, 3.);
        assert!(press.is_drag);
    }

    #[test]
    fn threshold_measures_from_start() {
        let mut press = PressTravel::new(point(40., 60.));
        for x in [45., 35.] {
            press.move_to(point(x, 60.), 10.);
        }
        assert!(!press.is_drag);
        press.move_to(point(46., 68.), 10.);
        assert!(press.is_drag);
    }

    #[test]
    fn no_motion_and_nan() {
        let start = point(40., 60.);
        assert!(!PressTravel::reaches(start, start, 0.));
        assert!(PressTravel::reaches(point(40.5, 60.), start, 0.));
        assert!(!PressTravel::reaches(point(f64::NAN, 60.), start, 0.));
    }

    #[test]
    fn extreme_thresholds() {
        assert!(PressTravel::reaches(point(44., 60.), point(40., 60.), -5.));
        assert!(!PressTravel::reaches(
            point(1e160, 0.),
            Point::default(),
            1e200
        ));
        assert!(!PressTravel::reaches(
            point(1e-201, 0.),
            Point::default(),
            1e-200
        ));
    }

    #[test]
    fn hold_checks_both_axes() {
        let mut press = PressTravel::new(point(40., 60.));
        press.move_to(point(42.5, 60.), 3.);
        assert!(!press.allows_long_press(point(42.5, 60.)));
        assert!(press.allows_long_press(point(42., 58.)));
        press.move_to(point(44., 60.), 3.);
        assert!(!press.allows_long_press(press.start));
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PointerPress {
    pub checks_window_hit: bool,
    pub checks_topmost: bool,
    pub activates_on_press: bool,
    pub held: bool,
    pub travel: PressTravel,
}

impl PointerPress {
    pub fn new(control: super::widgets::Control, start: Point, checks_window_hit: bool) -> Self {
        Self {
            checks_window_hit,
            checks_topmost: false,
            activates_on_press: control.tap_on_press,
            held: false,
            travel: PressTravel::new(start),
        }
    }

    pub fn hold(
        &mut self,
        control: super::widgets::Control,
        shown: bool,
    ) -> Option<crate::model::ActionId> {
        if self.held || self.travel.is_drag || !shown || control.busy || control.disabled {
            return None;
        }
        let action = control.long_press?;
        self.held = true;
        Some(action)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoverCandidate {
    pub instance: u32,
    pub local: Point,
    pub disabled: bool,
    pub busy: bool,
    pub chart: bool,
    pub action: bool,
    pub color: bool,
    pub content: bool,
    pub scrub: bool,
    pub segments: bool,
    pub tooltip: bool,
}

pub struct HoverTargets {
    pub targets: [Option<HoverCandidate>; 7],
    open: u8,
}

impl HoverTargets {
    pub fn new(questions: u8) -> Self {
        Self {
            targets: [None; 7],
            open: questions,
        }
    }

    pub fn complete(&self) -> bool {
        self.open == 0
    }

    pub fn take(&mut self, candidate: HoverCandidate) {
        let flags = [
            candidate.action,
            candidate.color,
            candidate.content,
            candidate.scrub,
            candidate.segments,
            candidate.chart,
            candidate.tooltip,
        ];
        for (i, flag) in flags.into_iter().enumerate() {
            let bit = 1u8 << i;
            if self.open & bit != 0 && flag && (i >= 5 || !candidate.disabled) {
                self.targets[i] = Some(candidate);
                self.open &= !bit;
            }
        }
    }

    pub fn drop_busy(&mut self) {
        for target in &mut self.targets {
            if target.is_some_and(|t| t.busy) {
                *target = None;
            }
        }
    }
}

#[cfg(test)]
mod press_tests {
    use super::*;
    use crate::controls::{
        keyboard::{FocusNode, FocusOrder, KeyResult, focused_key, scroll_step},
        widgets::{Control, Kind},
    };
    use crate::model::TableRange;
    fn start() -> Point {
        Point { x: 40., y: 60. }
    }
    fn handler() -> Control {
        Control {
            long_press: Some(crate::model::ActionId(2)),
            ..Control::default()
        }
    }
    #[test]
    fn hold_delay_requires_a_handler() {
        let held = handler();
        assert_eq!(held.hold_delay(0.35), Some(0.35));
        assert_eq!(held.hold_delay(0.1), Some(0.1));
        assert_eq!(
            Control {
                delay: Some(0.8),
                ..held
            }
            .hold_delay(0.1),
            Some(0.8)
        );
        assert_eq!(
            Control {
                tap: true,
                ..Default::default()
            }
            .hold_delay(0.35),
            None
        );
        assert_eq!(
            Control {
                disabled: true,
                ..held
            }
            .hold_delay(0.35),
            None
        );
    }
    #[test]
    fn hold_runs_once() {
        let held = handler();
        let mut press = PointerPress::new(held, start(), false);
        assert!(!press.held);
        assert_eq!(press.hold(held, true), held.long_press);
        assert!(press.held);
        assert_eq!(press.hold(held, true), None);
    }
    #[test]
    fn busy_disabled_hidden_or_missing_handler_prevents_hold() {
        for (c, shown) in [
            (
                Control {
                    busy: true,
                    ..handler()
                },
                true,
            ),
            (handler(), false),
            (
                Control {
                    disabled: true,
                    ..handler()
                },
                true,
            ),
            (
                Control {
                    tap: true,
                    ..Default::default()
                },
                true,
            ),
        ] {
            let mut press = PointerPress::new(c, start(), false);
            assert_eq!(press.hold(c, shown), None);
            assert!(!press.held);
        }
    }
    #[test]
    fn dragged_press_is_never_held() {
        let c = handler();
        let mut press = PointerPress::new(c, start(), false);
        press.travel.move_to(Point { x: 49., y: 60. }, 10.);
        assert!(!press.travel.is_drag);
        press.travel.move_to(Point { x: 50., y: 60. }, 10.);
        press.travel.move_to(start(), 10.);
        assert!(press.travel.is_drag);
        assert_eq!(press.hold(c, true), None);
        assert!(!press.held);
    }
    #[test]
    fn press_keeps_start_policy() {
        let plain = PointerPress::new(
            Control {
                tap: true,
                ..Default::default()
            },
            start(),
            false,
        );
        assert!(!plain.activates_on_press);
        assert!(!plain.checks_window_hit);
        let opening = PointerPress::new(
            Control {
                tap: true,
                tap_on_press: true,
                ..Default::default()
            },
            Point::default(),
            true,
        );
        assert!(opening.activates_on_press);
        assert!(opening.checks_window_hit);
    }
    #[test]
    fn hold_needs_the_pointer_near_start() {
        let mut p = PointerPress::new(handler(), start(), false);
        assert!(p.travel.allows_long_press(Point { x: 42., y: 58. }));
        assert!(!p.travel.allows_long_press(Point { x: 42.5, y: 60. }));
        p.travel.move_to(Point { x: 60., y: 60. }, 3.);
        assert!(!p.travel.allows_long_press(start()));
    }
    #[test]
    fn activation_and_keyboard_scroll_rules() {
        let seg = Control {
            kind: Kind::Segments,
            ..handler()
        };
        assert_eq!(seg.hold_delay(0.35), None);
        assert!(seg.keeps_double_click());
        assert!(
            !Control {
                kind: Kind::Button,
                disabled: true,
                ..Default::default()
            }
            .can_activate()
        );
        let row = Control {
            tap: true,
            disabled: true,
            ..Default::default()
        };
        assert!(row.can_activate());
        let busy = Control { busy: true, ..row };
        assert!(!busy.can_activate());
        assert_eq!(focused_key("space", seg), KeyResult::Consume);
        assert_eq!(focused_key("space", busy), KeyResult::Consume);
        let nodes = [
            FocusNode {
                children: TableRange { start: 0, count: 2 },
                ..Default::default()
            },
            FocusNode {
                hidden: true,
                ..Default::default()
            },
            FocusNode::default(),
        ];
        assert_eq!(
            FocusOrder::default().first_scroll(&nodes, &[1, 2], 0, |id| id > 0),
            Some(2)
        );
        assert_eq!(scroll_step("down", false, 100., true), Some(40.));
        assert_eq!(scroll_step("down", false, 100., false), None);
    }
}
