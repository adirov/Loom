use crate::{scroll::ControlRect, vectors::LoomVectorPoint};
use loom_runtime::{
    controls::{
        Point,
        step_slider::{Geometry, Lens, Settle, StepSlider},
    },
    layout::box_model::{Insets, Size},
};

#[derive(Clone, Copy, Default, PartialEq)]
#[repr(C)]
pub struct Track {
    width: f64,
    height: f64,
    count: isize,
    min_x: f64,
    line_width: f64,
    per: f64,
    leading: f64,
    trailing: f64,
    top: f64,
    shift: f64,
    start: f64,
    end: f64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Edges {
    leading: f64,
    trailing: f64,
    top: f64,
    bottom: f64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Title {
    title: ControlRect,
    image: ControlRect,
}

const NOWHERE: ControlRect = ControlRect { x: f64::INFINITY, y: f64::INFINITY, width: 0., height: 0. };

pub fn step(index: isize) -> usize {
    index.max(0) as usize
}

fn size(p: LoomVectorPoint) -> Size {
    Size { width: p.x, height: p.y }
}

impl Track {
    pub fn new(extent: LoomVectorPoint, count: isize, edges: Edges, titled: bool, markers: &[f64], scale: f64) -> Self {
        let insets = Insets { top: edges.top, leading: edges.leading, bottom: edges.bottom, trailing: edges.trailing };
        let g = Geometry::new(size(extent), step(count), insets, titled, markers, scale);
        Self {
            width: g.size.width,
            height: g.size.height,
            count: g.count as isize,
            min_x: g.min_x,
            line_width: g.line_width,
            per: g.per,
            leading: g.insets.leading,
            trailing: g.insets.trailing,
            top: g.insets.top,
            shift: g.shift,
            start: g.start,
            end: g.end,
        }
    }

    pub fn geometry(self) -> Geometry {
        Geometry {
            size: Size { width: self.width, height: self.height },
            count: step(self.count),
            min_x: self.min_x,
            line_width: self.line_width,
            per: self.per,
            insets: Insets { top: self.top, leading: self.leading, bottom: 0., trailing: self.trailing },
            shift: self.shift,
            start: self.start,
            end: self.end,
        }
    }

    pub fn marker(self, index: isize, extent: LoomVectorPoint) -> ControlRect {
        self.geometry().marker(step(index), size(extent)).into()
    }

    pub fn caption(self, extent: LoomVectorPoint) -> ControlRect {
        self.geometry().caption(size(extent)).into()
    }

    pub fn title(self, index: isize, title: LoomVectorPoint, image: Option<LoomVectorPoint>, room: Option<LoomVectorPoint>) -> Title {
        let (title, image) = self.geometry().title(step(index), size(title), image.map(size), room.map(|p| (p.x, p.y)));
        Title { title: title.into(), image: image.map_or_else(ControlRect::default, Into::into) }
    }

    pub fn press_area(self) -> ControlRect {
        self.geometry().press_area().map_or(NOWHERE, Into::into)
    }

    pub fn step_rect(self, index: isize) -> ControlRect {
        self.geometry().step_rects().nth(step(index)).map_or(NOWHERE, Into::into)
    }
}

pub fn title_room(previous: ControlRect, title: ControlRect, image: Option<ControlRect>) -> LoomVectorPoint {
    let (x, y) = Geometry::title_room(previous.into(), (title.into(), image.map(Into::into)));
    LoomVectorPoint { x, y }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct State {
    current: isize,
    host_current: isize,
    count: isize,
    committed: isize,
    reported: isize,
    from: f64,
    to: f64,
    begin: f64,
    position: f64,
    until: f64,
    settles: bool,
    pressed: bool,
    lifted: bool,
    commits: bool,
    reports: bool,
    shown: bool,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Change {
    state: State,
    accepted: bool,
    changes: bool,
    from: f64,
    index: isize,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Pose {
    start: ControlRect,
    frame: ControlRect,
    lifted: bool,
}

impl From<&StepSlider> for State {
    fn from(s: &StepSlider) -> Self {
        let settle = s.settle.unwrap_or(Settle { from: 0., to: 0., begin: 0. });
        let (position, lifted) = s.press.unwrap_or_default();
        let (committed, until) = s.committed.unwrap_or_default();
        Self {
            current: s.current as isize,
            host_current: s.host_current as isize,
            count: s.count as isize,
            committed: committed as isize,
            reported: s.reported.unwrap_or_default() as isize,
            from: settle.from,
            to: settle.to,
            begin: settle.begin,
            position,
            until,
            settles: s.settle.is_some(),
            pressed: s.press.is_some(),
            lifted,
            commits: s.committed.is_some(),
            reports: s.reported.is_some(),
            shown: s.shown,
        }
    }
}

impl State {
    pub fn slider(self) -> StepSlider {
        StepSlider {
            current: step(self.current),
            settle: self.settles.then_some(Settle { from: self.from, to: self.to, begin: self.begin }),
            press: self.pressed.then_some((self.position, self.lifted)),
            committed: self.commits.then_some((step(self.committed), self.until)),
            reported: self.reports.then_some(self.reported as usize),
            host_current: step(self.host_current),
            count: step(self.count),
            shown: self.shown,
        }
    }

    pub fn rejected(self) -> Change {
        Change { state: self, ..Change::default() }
    }

    fn change(self, work: impl FnOnce(&mut StepSlider, &mut Change) -> bool) -> Change {
        let mut slider = self.slider();
        let mut change = Change::default();
        change.accepted = work(&mut slider, &mut change);
        change.state = State::from(&slider);
        change
    }

    fn counted(slider: &mut StepSlider, accepted: bool) -> bool {
        if accepted {
            slider.current = StepSlider::index(slider.target(), slider.count);
        }
        accepted
    }

    pub fn show(self, value: f64, count: isize, changed: bool, time: f64) -> Change {
        self.change(|s, _| s.show(value, step(count), changed, time))
    }

    pub fn press(self, track: Track, point: LoomVectorPoint, lifts: bool, reduce_motion: bool, time: f64) -> Change {
        self.change(|s, change| {
            let from = s.press(Point { x: point.x, y: point.y }, &track.geometry(), lifts, reduce_motion, time);
            change.from = from.unwrap_or_default();
            Self::counted(s, from.is_some())
        })
    }

    pub fn drag(self, track: Track, x: f64) -> Change {
        self.change(|s, _| {
            let moved = s.drag(x, &track.geometry());
            Self::counted(s, moved)
        })
    }

    pub fn release(self, reduce_motion: bool, time: f64) -> Change {
        self.change(|s, change| {
            let Some(release) = s.release(reduce_motion, time) else { return false };
            (change.from, change.index, change.changes) = (release.from, release.index as isize, release.changes);
            true
        })
    }

    pub fn cancel(self) -> Change {
        self.change(|s, _| s.cancel())
    }

    pub fn drop_commit(self) -> Change {
        self.change(|s, _| {
            s.drop_commit();
            true
        })
    }

    pub fn report(self, index: isize) -> Change {
        self.change(|s, _| {
            s.report(index as usize);
            true
        })
    }

    pub fn nudge(self, delta: isize) -> Change {
        self.change(|s, change| {
            let next = s.step(delta);
            change.index = next.unwrap_or_default() as isize;
            next.is_some()
        })
    }

    pub fn lens(self, installed: bool, reduce_motion: bool, enabled: bool) -> i8 {
        match self.slider().lens(installed, reduce_motion, || enabled) {
            Lens::Unchanged => 0,
            Lens::Remove => 1,
            Lens::Update => 2,
        }
    }

    pub fn pose(self, track: Track, previous: Option<ControlRect>) -> Pose {
        let pose = self.slider().lens_pose(&track.geometry(), previous.map(Into::into));
        Pose { start: pose.start.into(), frame: pose.frame.into(), lifted: pose.lifted }
    }
}

pub fn settled(from: f64, to: f64, begin: f64, time: f64) -> f64 {
    Settle { from, to, begin }.position(time)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(value: f64, count: isize) -> State {
        let change = State::default().show(value, count, false, 0.);
        assert!(change.accepted);
        change.state
    }

    fn at(track: Track, index: usize) -> LoomVectorPoint {
        let area = track.press_area();
        LoomVectorPoint { x: track.geometry().center(index), y: area.y + area.height / 2. }
    }

    #[test]
    fn a_new_state_is_an_untouched_slider() {
        let s = State::default().slider();
        assert_eq!((s.current, s.count, s.shown), (0, 0, false));
        assert!(s.settle.is_none() && s.press.is_none() && s.committed.is_none() && s.reported.is_none());
        assert!(!State::default().rejected().accepted);
    }

    #[test]
    fn a_state_keeps_every_part_of_the_slider_through_the_border() {
        let t = track(4, &[]);
        let pressed = shown(0., 4).press(t, at(t, 2), true, false, 10.);
        assert!(pressed.accepted);
        assert_eq!(pressed.from, 0.);
        let s = pressed.state;
        assert!(s.pressed && s.lifted && s.settles && !s.commits && !s.reports && s.shown);
        assert_eq!((s.current, s.host_current, s.count, s.position), (2, 0, 4, 2.));
        assert_eq!((s.from, s.to, s.begin), (0., 2., 10.));
        let again = State::from(&s.slider());
        assert_eq!((again.current, again.position, again.from, again.to, again.begin), (2, 2., 0., 2., 10.));
        let released = s.release(false, 11.);
        assert!(released.accepted && released.changes);
        assert_eq!((released.index, released.from), (2, 2.));
        assert!(released.state.commits && !released.state.pressed && !released.state.lifted);
        assert_eq!((released.state.committed, released.state.until), (2, 11. + 0.42 + 1.));
        assert!(released.state.slider().held_until() == Some(12.42));
    }

    #[test]
    fn a_press_outside_the_track_changes_nothing() {
        let t = track(4, &[]);
        let missed = shown(1., 4).press(t, LoomVectorPoint { x: 200., y: -40. }, true, false, 10.);
        assert!(!missed.accepted);
        assert!(!missed.state.pressed);
        assert_eq!(missed.state.current, 1);
        assert!(!shown(1., 4).drag(t, 100.).accepted);
        assert!(!shown(1., 4).release(false, 1.).accepted);
        assert!(!shown(1., 4).cancel().accepted);
    }

    #[test]
    fn a_drag_follows_the_pointer_and_a_cancel_returns_to_the_host_value() {
        let t = track(4, &[]);
        let pressed = shown(1., 4).press(t, at(t, 3), false, true, 10.).state;
        assert!(pressed.pressed && !pressed.lifted && !pressed.settles);
        let g = t.geometry();
        let dragged = pressed.drag(t, g.center(0) + g.per * 0.25);
        assert!(dragged.accepted);
        assert_eq!((dragged.state.position, dragged.state.current), (0.25, 0));
        let cancelled = dragged.state.cancel();
        assert!(cancelled.accepted);
        assert_eq!((cancelled.state.current, cancelled.state.pressed), (1, false));
    }

    #[test]
    fn a_press_and_a_drag_stop_at_the_last_step_the_state_was_shown() {
        let t = track(5, &[]);
        let pressed = shown(0., 3).press(t, at(t, 4), false, true, 10.);
        assert!(pressed.accepted);
        assert_eq!((pressed.state.position, pressed.state.current), (4., 2));
        let dragged = pressed.state.drag(t, t.geometry().center(3));
        assert!(dragged.accepted);
        assert_eq!((dragged.state.position, dragged.state.current), (3., 2));
        let wide = shown(0., 5).press(track(3, &[]), at(track(3, &[]), 2), false, true, 10.);
        assert_eq!((wide.state.position, wide.state.current), (2., 2));
    }

    #[test]
    fn a_report_and_a_dropped_commit_cross_the_border() {
        let t = track(4, &[]);
        let released = shown(0., 4).press(t, at(t, 2), false, true, 10.).state.release(true, 10.).state;
        assert!(released.commits);
        let dropped = released.drop_commit();
        assert!(dropped.accepted && !dropped.state.commits);
        let reported = released.report(2).state;
        assert!(reported.reports);
        assert_eq!(reported.reported, 2);
        assert_eq!(released.report(-1).state.slider().reported, Some(usize::MAX));
        assert_eq!(released.report(-1).state.reported, -1);
    }

    #[test]
    fn a_nudge_stops_at_both_ends() {
        let s = shown(2., 4);
        let up = s.nudge(1);
        assert!(up.accepted);
        assert_eq!((up.index, up.state.current), (3, 3));
        assert!(!up.state.nudge(1).accepted);
        let down = s.nudge(-9);
        assert_eq!((down.accepted, down.index), (true, 0));
        assert!(!State::default().nudge(1).accepted);
    }

    #[test]
    fn the_lens_follows_the_slider_rule() {
        let t = track(4, &[]);
        let idle = shown(0., 4);
        assert_eq!(idle.lens(false, false, true), 0);
        assert_eq!(idle.lens(true, true, true), 1);
        let pressed = idle.press(t, at(t, 2), true, false, 10.).state;
        assert_eq!(pressed.lens(false, false, true), 2);
        assert_eq!(pressed.lens(false, false, false), 1);
        let rest = t.geometry().thumb(2.);
        let pose = pressed.pose(t, None);
        assert!(pose.lifted);
        assert_eq!((pose.start.x, pose.start.width, pose.frame.width, pose.frame.height), (rest.x, 32., 46., 28.));
        let from = ControlRect { x: 1., y: 2., width: 3., height: 4. };
        assert_eq!(pressed.pose(t, Some(from)).start.x, 1.);
        assert_eq!(idle.pose(t, None).frame.width, 32.);
    }

    #[test]
    fn a_settle_is_read_with_its_curve() {
        assert_eq!(settled(1., 3., 10., 10.), 1.);
        assert!((settled(1., 3., 10., 10.35) - 3.).abs() < 1e-9);
        let s = Settle { from: 1., to: 3., begin: 10. };
        assert_eq!(settled(1., 3., 10., 10.1), s.position(10.1));
    }

    fn track(count: isize, markers: &[f64]) -> Track {
        let edges = Edges { leading: 16., trailing: 16., top: 8., bottom: 8. };
        Track::new(LoomVectorPoint { x: 400., y: 60. }, count, edges, false, markers, 2.)
    }

    #[test]
    fn a_track_keeps_every_number_of_its_geometry() {
        let t = track(4, &[10., 20.]);
        let g = t.geometry();
        let again = Geometry::new(
            Size { width: 400., height: 60. },
            4,
            Insets { top: 8., leading: 16., bottom: 8., trailing: 16. },
            false,
            &[10., 20.],
            2.,
        );
        assert_eq!((g.min_x, g.line_width, g.per, g.shift, g.start, g.end), (again.min_x, again.line_width, again.per, again.shift, again.start, again.end));
        assert_eq!(g.count, 4);
        for index in 0..4 {
            assert_eq!(g.square(index), again.square(index));
            assert_eq!(g.thumb(index as f64 + 0.25), again.thumb(index as f64 + 0.25));
        }
        assert_eq!(g.marker(1, Size { width: 20., height: 14. }), again.marker(1, Size { width: 20., height: 14. }));
        assert_eq!(g.caption(Size { width: 30., height: 14. }), again.caption(Size { width: 30., height: 14. }));
        assert_eq!(g.press_area(), again.press_area());
        assert!(t == track(4, &[10., 20.]));
        assert!(t != track(5, &[10., 20.]));
    }

    #[test]
    fn a_titled_track_keeps_its_shift_without_the_bottom_inset() {
        let edges = Edges { leading: 0., trailing: 0., top: 4., bottom: 10. };
        let t = Track::new(LoomVectorPoint { x: 300., y: 80. }, 3, edges, true, &[], 1.);
        assert_eq!(t.shift, 14.);
        assert_eq!(t.geometry().line().y, ((80f64 - 2.) / 2.).round() + 14.);
    }

    #[test]
    fn a_count_below_zero_is_an_empty_track() {
        let t = track(-3, &[]);
        assert_eq!(t.count, 0);
        let area = t.press_area();
        assert!(area.x.is_infinite() && area.y.is_infinite() && area.width == 0. && area.height == 0.);
        assert!(t.step_rect(0).x.is_infinite());
        assert_eq!(t.geometry().marks(), 0..0);
    }

    #[test]
    fn a_step_below_zero_reads_as_the_first_step() {
        let t = track(4, &[]);
        assert_eq!(step(-2), 0);
        assert_eq!(t.marker(-1, LoomVectorPoint { x: 10., y: 10. }).x, 16.);
        let rect = t.step_rect(3);
        assert_eq!((rect.width, rect.height), (20., 20.));
        assert!(t.step_rect(4).x.is_infinite());
    }

    #[test]
    fn a_title_without_room_gets_no_width_and_an_image_only_when_asked() {
        let t = track(4, &[]);
        let title = LoomVectorPoint { x: 60., y: 14. };
        let plain = t.title(1, title, None, None);
        assert_eq!(plain.title.width, 60.);
        assert_eq!((plain.image.width, plain.image.height), (0., 0.));
        let image = LoomVectorPoint { x: 16., y: 16. };
        let both = t.title(1, title, Some(image), None);
        assert_eq!(both.title.x, both.image.x + 18.);
        let none = t.title(1, title, Some(image), Some(LoomVectorPoint { x: 100., y: 120. }));
        assert_eq!((none.title.width, none.image.width, none.title.x), (0., 0., 120.));
    }

    #[test]
    fn the_room_ends_before_the_image_of_the_end_title_when_it_has_one() {
        let previous = ControlRect { x: 10., y: 0., width: 30., height: 14. };
        let title = ControlRect { x: 200., y: 0., width: 40., height: 14. };
        let image = ControlRect { x: 180., y: 0., width: 16., height: 16. };
        let plain = title_room(previous, title, None);
        assert_eq!((plain.x, plain.y), (44., 194.));
        assert_eq!(title_room(previous, title, Some(image)).y, 174.);
    }
}
