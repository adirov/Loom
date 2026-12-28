use super::Point;
use crate::layout::tree::Kind;
pub fn leaves_press(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Toggle
            | Kind::Slider
            | Kind::StepSlider
            | Kind::Segments
            | Kind::ColorPicker
            | Kind::TimePicker
            | Kind::TextField
            | Kind::SearchField
            | Kind::TokenField
            | Kind::CodeField
            | Kind::KeyEntry
    )
}

pub(super) fn takes_press_first(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::ColorPicker
            | Kind::TimePicker
            | Kind::CodeField
            | Kind::KeyEntry
            | Kind::TokenField
            | Kind::SearchField
    )
}

#[derive(Default)]
pub struct Targets {
    pub control: Option<(Kind, bool)>,
    pub movable_row: bool,
    pub draggable: bool,
    pub below_control: bool,
    pub yields: bool,
    pub scrolling: bool,
    pub menu: bool,
    pub long_press: bool,
}
impl Targets {
    pub fn reach(&self) -> Reach {
        if let Some((kind, disabled)) = self.control
            && (kind == Kind::ChartPreview || leaves_press(kind))
        {
            return if !disabled
                && matches!(
                    kind,
                    Kind::Slider | Kind::StepSlider | Kind::ColorPicker | Kind::ChartPreview
                ) {
                Reach::Immediate
            } else {
                Reach::Scroll
            };
        }
        if self.movable_row {
            return Reach::AfterHold;
        }
        if !self.draggable || self.yields && self.below_control {
            return Reach::Scroll;
        }
        if self.scrolling || !self.long_press && self.menu {
            Reach::AfterHold
        } else if self.long_press {
            Reach::PressImmediate
        } else {
            Reach::Immediate
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    Scroll,
    PressImmediate,
    Immediate,
    AfterHold,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FingerEvent {
    Down,
    Held,
    Move,
    Up,
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FingerStep {
    Press { point: Point, lifts: bool },
    Move(Point),
    Release(Point),
    Menu(Point),
    Cancel,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct FingerDrag {
    claim: Option<(Point, f64, bool)>,
}

impl FingerDrag {
    pub fn claimed(&self) -> bool {
        self.claim.is_some()
    }

    pub fn follow(
        &mut self,
        event: FingerEvent,
        point: Point,
        reach: impl FnOnce(Point) -> Reach,
        mut emit: impl FnMut(FingerStep),
    ) {
        if matches!(event, FingerEvent::Down | FingerEvent::Held) {
            if event == FingerEvent::Held && self.claim.is_some() {
                return;
            }
            let reach = reach(point);
            let pressed = event == FingerEvent::Down;
            let claims = if pressed {
                matches!(reach, Reach::PressImmediate | Reach::Immediate)
            } else {
                reach == Reach::AfterHold
            };
            self.claim = claims.then_some((point, if reach == Reach::Immediate { 0. } else { 8. }, pressed));
            if claims && pressed {
                emit(FingerStep::Press { point, lifts: false });
            }
            return;
        }
        let Some((last, slop, pressed)) = self.claim else {
            return;
        };
        let leaves = (point.x - last.x).hypot(point.y - last.y) > slop;
        if event != FingerEvent::Move {
            self.claim = None;
        }
        match event {
            FingerEvent::Cancel => {
                if pressed {
                    emit(FingerStep::Cancel);
                }
            }
            FingerEvent::Up if !pressed => emit(FingerStep::Menu(last)),
            FingerEvent::Up => {
                if leaves {
                    emit(FingerStep::Move(point));
                    emit(FingerStep::Release(point));
                } else {
                    emit(FingerStep::Release(last));
                }
            }
            _ => {
                if leaves {
                    self.claim = Some((point, 0., true));
                    if !pressed {
                        emit(FingerStep::Press { point: last, lifts: true });
                    }
                    emit(FingerStep::Move(point));
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    time: f64,
    point: Point,
}

#[derive(Debug, Default)]
pub struct DragSamples {
    samples: [Sample; 32],
    start: usize,
    count: usize,
}

impl DragSamples {
    fn at(&self, index: usize) -> Sample {
        self.samples[(self.start + index) % 32]
    }

    pub fn last(&self) -> Option<Point> {
        self.count.checked_sub(1).map(|index| self.at(index).point)
    }

    #[inline]
    pub fn add(&mut self, point: Point, time: f64) {
        let first = (0..self.count)
            .find(|&i| time - self.at(i).time <= 0.08)
            .unwrap_or(if time.is_finite() { self.count } else { 0 });
        let removed = first.saturating_sub(1).max(usize::from(self.count == 32));
        self.start = (self.start + removed) % 32;
        self.count -= removed;
        self.samples[(self.start + self.count) % 32] = Sample { time, point };
        self.count += 1;
    }

    #[inline]
    pub fn velocity(&self, time: f64) -> Point {
        let Some(last) = self.count.checked_sub(1).map(|i| self.at(i)) else {
            return Point::default();
        };
        if !(time - last.time <= 0.08) {
            return Point::default();
        }
        let Some(first) = (0..self.count)
            .map(|i| self.at(i))
            .find(|s| last.time - s.time <= 0.08 * 1.5 && s.time < last.time)
        else {
            return Point::default();
        };
        let elapsed = last.time - first.time;
        Point {
            x: (last.point.x - first.point.x) / elapsed,
            y: (last.point.y - first.point.y) / elapsed,
        }
    }
}

#[derive(Debug, Default)]
pub struct SwipeSamples {
    samples: Vec<(f64, f64)>,
}

impl SwipeSamples {
    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn all(&self) -> &[(f64, f64)] {
        &self.samples
    }

    pub fn translation(&self) -> f64 {
        self.samples.last().map_or(0., |s| s.1)
    }

    pub fn last_interval(&self) -> Option<f64> {
        let [.., previous, last] = self.samples.as_slice() else {
            return None;
        };
        Some(last.0 - previous.0)
    }

    pub fn add(&mut self, translation: f64, time: f64) {
        self.samples.push((time, translation));
        self.samples.retain(|s| !(time - s.0 > 0.1));
    }

    pub fn velocity(&self, time: f64) -> f64 {
        let Some((first, last)) = self.samples.first().zip(self.samples.last()) else {
            return 0.;
        };
        let elapsed = last.0 - first.0;
        if time - last.0 <= 0.1 && elapsed > 0.008 {
            (last.1 - first.1) / elapsed
        } else {
            0.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FingerEvent::*;
    fn p(x: f64) -> Point {
        Point { x: 40. + x, y: 60. }
    }
    #[derive(Default)]
    struct Finger {
        drag: FingerDrag,
        asked: usize,
    }
    impl Finger {
        fn send(&mut self, event: FingerEvent, x: f64, reach: Reach) -> Vec<FingerStep> {
            let mut result = vec![];
            self.drag.follow(
                event,
                p(x),
                |point| {
                    assert_eq!(point, p(x));
                    self.asked += 1;
                    reach
                },
                |step| result.push(step),
            );
            result
        }
    }
    #[test]
    fn finger_drags_immediately() {
        let mut f = Finger::default();
        assert_eq!(
            f.send(Down, 0., Reach::Immediate),
            [FingerStep::Press {
                point: p(0.),
                lifts: false
            }]
        );
        assert!(f.drag.claimed());
        for x in [1., 30.] {
            assert_eq!(f.send(Move, x, Reach::Scroll), [FingerStep::Move(p(x))]);
        }
        assert_eq!(
            f.send(Up, 30., Reach::Scroll),
            [FingerStep::Release(p(30.))]
        );
        assert!(!f.drag.claimed());
        assert_eq!(f.asked, 1);
        assert_eq!(
            f.send(Down, 0., Reach::Immediate),
            [FingerStep::Press {
                point: p(0.),
                lifts: false
            }]
        );
        assert_eq!(
            f.send(Up, 5., Reach::Scroll),
            [FingerStep::Move(p(5.)), FingerStep::Release(p(5.))]
        );
    }
    #[test]
    fn held_event_keeps_an_immediate_drag_claimed() {
        let mut f = Finger::default();
        assert_eq!(
            f.send(Down, 0., Reach::Immediate),
            [FingerStep::Press {
                point: p(0.),
                lifts: false
            }]
        );
        assert!(f.send(Held, 0., Reach::Scroll).is_empty());
        assert!(f.drag.claimed());
        assert_eq!(f.send(Up, 0., Reach::Scroll), [FingerStep::Release(p(0.))]);
    }
    #[test]
    fn press_immediate_keeps_slop_and_hold() {
        let mut f = Finger::default();
        assert_eq!(
            f.send(Down, 0., Reach::PressImmediate),
            [FingerStep::Press { point: p(0.), lifts: false }]
        );
        assert!(f.send(Move, 6., Reach::Scroll).is_empty());
        assert!(f.send(Held, 6., Reach::Scroll).is_empty());
        assert!(f.drag.claimed());
        assert_eq!(f.send(Up, 6., Reach::Scroll), [FingerStep::Release(p(0.))]);
        assert!(!f.drag.claimed());
        assert_eq!(f.asked, 1);
        assert_eq!(
            f.send(Down, 0., Reach::PressImmediate),
            [FingerStep::Press { point: p(0.), lifts: false }]
        );
        assert!(f.send(Move, 6., Reach::Scroll).is_empty());
        assert_eq!(f.send(Move, 40., Reach::Scroll), [FingerStep::Move(p(40.))]);
        assert_eq!(f.send(Up, 40., Reach::Scroll), [FingerStep::Release(p(40.))]);
    }
    #[test]
    fn held_drag_waits_past_slop() {
        let mut f = Finger::default();
        assert!(f.send(Down, 0., Reach::AfterHold).is_empty());
        assert!(!f.drag.claimed());
        assert!(f.send(Held, 0., Reach::AfterHold).is_empty());
        assert!(f.drag.claimed());
        assert!(f.send(Move, 8., Reach::Scroll).is_empty());
        assert_eq!(
            f.send(Move, -9., Reach::Scroll),
            [
                FingerStep::Press {
                    point: p(0.),
                    lifts: true
                },
                FingerStep::Move(p(-9.))
            ]
        );
        assert_eq!(f.send(Move, 2., Reach::Scroll), [FingerStep::Move(p(2.))]);
        assert_eq!(f.send(Up, 2., Reach::Scroll), [FingerStep::Release(p(2.))]);
        assert!(!f.drag.claimed());
    }
    #[test]
    fn hold_opens_menu_at_start() {
        let mut f = Finger::default();
        assert!(f.send(Held, 0., Reach::AfterHold).is_empty());
        assert!(f.send(Move, 3., Reach::Scroll).is_empty());
        assert_eq!(f.send(Up, 3., Reach::Scroll), [FingerStep::Menu(p(0.))]);
        assert!(!f.drag.claimed());
    }
    #[test]
    fn scrolling_is_unclaimed() {
        let mut f = Finger::default();
        for reach in [Reach::Scroll, Reach::AfterHold] {
            assert!(f.send(Down, 0., reach).is_empty());
        }
        for reach in [Reach::Scroll, Reach::Immediate] {
            assert!(f.send(Held, 0., reach).is_empty());
        }
        for event in [Move, Up, Cancel] {
            assert!(f.send(event, 30., Reach::Scroll).is_empty());
        }
        assert!(!f.drag.claimed());
    }
    #[test]
    fn cancelling_retracts_only_a_press() {
        let mut f = Finger::default();
        f.send(Down, 0., Reach::Immediate);
        assert_eq!(f.send(Cancel, 0., Reach::Scroll), [FingerStep::Cancel]);
        assert!(!f.drag.claimed());
        assert!(f.send(Move, 30., Reach::Scroll).is_empty());
        f.send(Held, 0., Reach::AfterHold);
        assert!(f.send(Cancel, 0., Reach::Scroll).is_empty());
        assert!(!f.drag.claimed());
    }
}

#[cfg(test)]
mod drag_samples_tests {
    use super::*;
    #[test]
    fn velocity_uses_recent_samples_and_expires() {
        let mut samples = DragSamples::default();
        samples.add(Point::default(), 0.);
        samples.add(Point { x: 100., y: 0. }, 1.);
        let last = Point { x: 110., y: 5. };
        samples.add(last, 1.05);
        let v = samples.velocity(1.05);
        assert!((v.x - 200.).abs() <= 0.001);
        assert!((v.y - 100.).abs() <= 0.001);
        assert_eq!(samples.velocity(1.2), Point::default());
        assert_eq!(samples.last(), Some(last));
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragReport {
    pub translation: Point,
    pub ended: bool,
    pub grab: Point,
    pub velocity: Point,
    pub began: bool,
    pub modifiers: u32,
}

pub struct DragGesture {
    pub instance: u32,
    pub start: Point,
    pub grab: Point,
    pub active: bool,
    reported: bool,
    samples: DragSamples,
}

impl DragGesture {
    pub fn new(instance: u32, start: Point, grab: Point, time: Option<f64>) -> Self {
        let mut samples = DragSamples::default();
        if let Some(time) = time {
            samples.add(start, time);
        }
        Self {
            instance,
            start,
            grab,
            active: false,
            reported: false,
            samples,
        }
    }

    pub fn sample(
        &mut self,
        point: Point,
        threshold: f64,
        ended: bool,
        time: f64,
        width: f64,
        rtl: bool,
        modifiers: u32,
    ) -> Option<DragReport> {
        let reaches = super::pointer::PressTravel::reaches(point, self.start, threshold);
        if ended {
            if !(self.active || threshold == 0. && reaches) {
                return None;
            }
            if self.samples.last() != Some(point) {
                self.samples.add(point, time);
            }
        } else {
            self.samples.add(point, time);
            self.active |= reaches;
            if !self.active {
                return None;
            }
        }
        let sign = if rtl { -1. } else { 1. };
        let v = self.samples.velocity(time);
        let began = !self.reported;
        self.reported = true;
        Some(DragReport {
            translation: Point {
                x: sign * (point.x - self.start.x),
                y: point.y - self.start.y,
            },
            ended,
            grab: Point {
                x: if rtl {
                    width - self.grab.x
                } else {
                    self.grab.x
                },
                y: self.grab.y,
            },
            velocity: Point {
                x: sign * v.x,
                y: v.y,
            },
            began,
            modifiers,
        })
    }
}
