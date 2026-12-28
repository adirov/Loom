pub use crate::builtins::text::starts_right_to_left;

use super::{Point, swift_max, swift_min};
use crate::{identity::InstanceId, layout::box_model::Size, model::Frame};

pub const DELAY: f64 = 1.0;
pub const DURATION: f64 = 10.0;
pub const DEBOUNCE_INTERVAL: f64 = 0.15;
pub const WAIT_EPSILON: f64 = 0.005;

pub fn tooltip_frame(text: Size, at: Point, bounds: Size) -> Frame {
    let width = text.width.ceil() + 16.;
    let height = text.height.ceil() + 8.;
    let below = at.y + 20.;
    let y = if below + height <= bounds.height - 4. {
        below
    } else {
        swift_max(4., at.y - height - 6.)
    };
    let x = swift_max(4., swift_min(at.x, bounds.width - width - 4.));
    Frame {
        x,
        y,
        width,
        height,
    }
}

pub fn should_reschedule(wait: f64) -> bool {
    wait > WAIT_EPSILON
}

pub fn is_visible_on_screen(rect: Frame) -> bool {
    rect.width.is_finite() && rect.height.is_finite() && rect.width > 0. && rect.height > 0.
}

#[derive(Clone, Debug, PartialEq)]
pub struct TooltipRegion {
    pub rect: Frame,
    pub text: String,
}

impl TooltipRegion {
    pub fn unchanged(found: &[Self], registered: &[Frame]) -> usize {
        let mut count = 0;
        while count < found.len() && count < registered.len() && found[count].rect == registered[count]
        {
            count += 1;
        }
        count
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownTooltip<'a> {
    pub text: &'a str,
    pub at: Point,
}

#[derive(Default, Clone, Debug)]
pub struct TooltipState {
    target: Option<InstanceId>,
    pointer: Option<Point>,
    point: Option<Point>,
    due: Option<f64>,
    shown: bool,
    is_left: bool,
}

impl TooltipState {
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn is_aimed(&self) -> bool {
        self.target.is_some()
    }

    pub fn next_due(&self) -> Option<f64> {
        self.due
    }

    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    pub fn aim(&mut self, target: Option<InstanceId>, point: Option<Point>, now: f64) {
        let rests = point == self.pointer;
        self.pointer = point;
        let same = target.is_some() && target == self.target;
        if same && (rests || self.shown || self.due.is_none()) {
            return;
        }
        self.point = point;
        let ready = self.shown;
        self.dismiss();
        self.target = target;
        if target.is_none() {
            return;
        }
        if ready {
            self.show(now);
        } else {
            self.due = Some(now + DELAY);
        }
    }

    pub fn exit(&mut self) {
        self.aim(None, None, 0.);
    }

    pub fn dismiss(&mut self) {
        self.due = None;
        self.shown = false;
    }

    pub fn leave_for_menu(&mut self) {
        self.dismiss();
        self.pointer = None;
    }

    pub fn follow(&mut self, is_over: impl FnOnce(InstanceId, Point) -> bool) {
        if let (true, Some(target), Some(pointer)) = (self.shown, self.target, self.pointer) {
            self.is_left = !is_over(target, pointer);
        }
    }

    pub fn advance(&mut self, now: f64) {
        let Some(deadline) = self.due else {
            return;
        };
        if now < deadline {
            return;
        }
        if self.shown {
            self.dismiss();
            return;
        }
        self.show(now);
    }

    pub fn current<'a>(
        &self,
        text: impl FnOnce(InstanceId) -> Option<&'a str>,
    ) -> Option<ShownTooltip<'a>> {
        if !self.shown || self.is_left {
            return None;
        }
        let id = self.target?;
        let at = self.point?;
        let text = text(id).filter(|text| !text.is_empty())?;
        Some(ShownTooltip { text, at })
    }

    fn show(&mut self, now: f64) {
        self.shown = true;
        self.is_left = false;
        self.due = Some(now + DURATION);
    }
}

#[derive(Default)]
pub(crate) struct RestingPointer {
    places: [u64; 2],
    is_stirred: bool,
    checked: Option<(Point, f64)>,
}

impl RestingPointer {
    const PAUSE: f64 = 0.05;
    const SHAPE: usize = 1;

    pub fn settle(&mut self, places: [u64; 2]) {
        self.places = places;
        self.is_stirred = false;
    }

    pub fn stir(&mut self, places: [u64; 2], is_moving: bool) -> bool {
        let is_new = is_moving || places != self.places;
        if places[Self::SHAPE] != self.places[Self::SHAPE] {
            self.checked = None;
        }
        self.places = places;
        self.is_stirred |= is_new;
        is_new
    }

    pub fn looks_again(&mut self, point: Point, now: f64, draws_soon: bool) -> bool {
        let waits = self.checked.is_some_and(|(at, time)| at == point && (0.0..Self::PAUSE).contains(&(now - time)));
        if draws_soon && waits {
            return false;
        }
        self.checked = Some((point, now));
        self.is_stirred
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Frame {
        Frame {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn tooltip_frame_stays_inside_bounds() {
        let text = Size {
            width: 80.,
            height: 12.,
        };
        let bounds = Size {
            width: 200.,
            height: 200.,
        };
        assert_eq!(
            tooltip_frame(
                text,
                Point { x: 10., y: 10. },
                bounds
            ),
            rect(10., 30., 96., 20.)
        );
        assert_eq!(
            tooltip_frame(
                text,
                Point { x: 190., y: 190. },
                bounds
            ),
            rect(100., 164., 96., 20.)
        );
    }

    #[test]
    fn unchanged_prefix_stops_at_first_moved_region() {
        let a = rect(0., 0., 10., 10.);
        let b = rect(0., 10., 10., 10.);
        let c = rect(0., 20., 10., 10.);
        let wrap = |list: &[Frame]| {
            list.iter()
                .map(|&r| TooltipRegion {
                    rect: r,
                    text: String::from("new"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(TooltipRegion::unchanged(&wrap(&[a, b, c]), &[a, b, c]), 3);
        assert_eq!(TooltipRegion::unchanged(&wrap(&[a, c, b]), &[a, b, c]), 1);
        assert_eq!(TooltipRegion::unchanged(&wrap(&[a]), &[a, b]), 1);
        assert_eq!(TooltipRegion::unchanged(&wrap(&[a, b]), &[]), 0);
        assert_eq!(TooltipRegion::unchanged(&[], &[a]), 0);
    }

    #[test]
    fn tooltip_state_timing_switch_move_and_suppress() {
        let first = InstanceId(1);
        let second = InstanceId(2);
        let mut s = TooltipState::default();
        s.aim(Some(first), Some(Point { x: 20., y: 20. }), 0.);
        assert_eq!(s.next_due(), Some(1.0));
        s.advance(0.8);
        assert!(!s.is_shown());

        s.aim(Some(first), Some(Point { x: 22., y: 20. }), 0.9);
        assert_eq!(s.next_due(), Some(1.9));
        s.advance(1.5);
        assert!(!s.is_shown());

        s.advance(1.9);
        assert_eq!(
            s.current(|_| Some("First")),
            Some(ShownTooltip {
                text: "First",
                at: Point { x: 22., y: 20. }
            })
        );

        s.aim(Some(first), Some(Point { x: 150., y: 40. }), 2.0);
        assert_eq!(
            s.current(|_| Some("First")),
            Some(ShownTooltip {
                text: "First",
                at: Point { x: 22., y: 20. }
            })
        );

        s.aim(Some(second), Some(Point { x: 20., y: 70. }), 2.1);
        assert_eq!(
            s.current(|_| Some("Second")),
            Some(ShownTooltip {
                text: "Second",
                at: Point { x: 20., y: 70. }
            })
        );

        s.dismiss();
        assert!(!s.is_shown());
        s.aim(Some(second), Some(Point { x: 25., y: 70. }), 3.0);
        s.advance(5.0);
        assert!(!s.is_shown());

        s.exit();
        s.aim(Some(first), Some(Point { x: 20., y: 20. }), 5.0);
        s.advance(6.1);
        assert!(s.is_shown());
        s.follow(|_, _| false);
        assert_eq!(s.current(|_| Some("First")), None);
        s.follow(|id, at| id == first && at == Point { x: 20., y: 20. });
        assert!(s.current(|_| Some("First")).is_some());
        assert_eq!(s.current(|_| Some("")), None);

        s.advance(16.2);
        assert!(!s.is_shown());
    }

    #[test]
    fn a_resting_pointer_looks_once_after_a_change_and_every_50_ms_while_things_move() {
        let point = Point { x: 20., y: 20. };
        let mut resting = RestingPointer::default();
        assert!(!resting.looks_again(point, 1., false));
        assert!(resting.stir([1; 2], false));
        assert!(resting.looks_again(point, 1., false));
        resting.settle([1; 2]);
        assert!(!resting.stir([1; 2], false));
        assert!(!resting.looks_again(point, 2., false));

        let mut looks = 0;
        for frame in 0..60 {
            resting.stir([1; 2], true);
            if resting.looks_again(point, 3. + f64::from(frame) / 60., true) {
                looks += 1;
                resting.settle([1; 2]);
            }
        }
        assert!((15..=20).contains(&looks), "{looks}");
        resting.stir([2; 2], false);
        assert!(resting.looks_again(Point { x: 21., y: 20. }, 3.99, true));
        assert!(resting.looks_again(point, 3.991, true));
        assert!(!resting.looks_again(point, 3.992, true));
        assert!(resting.looks_again(point, 3.993, false));
        assert!(!resting.looks_again(point, 3.994, true));
        resting.stir([2, 3], false);
        assert!(resting.looks_again(point, 3.995, true));
    }
}
