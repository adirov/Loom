use super::{
    Point,
    batch::{Change, Controls, Input, Scene, TimedInput},
    choice::ChoiceInput,
    chain::{Router, finite},
    scroll::ScrollPosition,
    stretch::{Stretch, bounce_speed, edges, held, overscroll, reaches},
    wheel::{Axis, Phase},
};
use crate::identity::InstanceId;
use loom_motion::Edges;

// The recorded answers of the unit tests come from Swift on Linux.
const LONGEST_HOLD: f64 = if cfg!(any(target_os = "linux", test)) {
    2.
} else {
    Router::TIMEOUT
};
const SMALLEST_PULL: f64 = 0.01;

pub(super) struct Edge {
    pub instance: u32,
    glides: bool,
    point: Point,
    seen: Point,
    until: f64,
    placed: (f64, f64),
    stretch: Stretch,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Glide {
    pub owner: Option<InstanceId>,
    since: Option<f64>,
}

impl Edge {
    fn new(instance: u32, point: Point, s: ScrollPosition, now: f64) -> Self {
        Self {
            instance,
            glides: false,
            point,
            seen: point,
            until: now,
            placed: (s.value, 0.),
            stretch: Stretch::default(),
        }
    }

    fn is_held(&self) -> bool {
        self.stretch.settling.is_none()
    }

    fn is_placed(&self, s: ScrollPosition) -> bool {
        let over = overscroll(s.value, s.furthest);
        (over - self.placed.1).abs() < 0.5 && (over != 0. || s.value == self.placed.0)
    }
}

fn axis(s: ScrollPosition) -> Axis {
    if s.horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    }
}

fn stretches(s: ScrollPosition, track: Edges, delta: f64) -> bool {
    let at_edge = if delta > 0. {
        s.value <= 0.
    } else {
        s.value >= s.furthest
    };
    at_edge && reaches(track, s.value - delta)
}

fn distance(x: f64, y: f64) -> Point {
    Point {
        x: finite(x),
        y: finite(y),
    }
}

impl Scene<'_> {
    fn elastic(&self, instance: u32, bounces: bool) -> Option<(ScrollPosition, Edges)> {
        let t = self.targets.get(instance as usize)?;
        let s = t.scroll?;
        let p = t.scroll_policy;
        let mirrored = s.horizontal && t.rtl;
        let track = edges(
            s.furthest,
            s.viewport,
            bounces && p.elastic_start,
            bounces && p.elastic_end,
            mirrored,
            true,
        );
        Some((s, track))
    }
}

impl Controls {
    pub(super) fn follow_edge(
        &mut self,
        scene: &mut Scene<'_>,
        input: &mut TimedInput<'_>,
    ) -> bool {
        let now = input.time;
        if let Input::Wheel {
            point,
            phase: Phase::None,
            momentum: Phase::None,
            ..
        } = input.event
            && let Some(edge) = &mut self.edge
            && std::mem::replace(&mut edge.seen, point) != point
            && edge.point != point
        {
            self.release_edge(scene, now);
        }
        match input.event {
            Input::ReportSteps => self.step_edge(scene, now),
            Input::Hover { point, .. } | Input::MovePress { point, .. }
                if self.edge.as_ref().is_some_and(|edge| edge.point != point) =>
            {
                self.release_edge(scene, now);
            }
            Input::CancelScroll => {
                self.release_edge(scene, now);
            }
            Input::Wheel {
                point,
                dx,
                dy,
                phase,
                momentum: Phase::None,
                precise: true,
                ..
            } => {
                let pulls = match phase {
                    Phase::Cancelled => false,
                    Phase::Ended => dx != 0. || dy != 0.,
                    _ => true,
                };
                let taken = pulls && self.pull_edge(scene, point, distance(dx, dy), now);
                if pulls {
                    self.end_glide(taken);
                }
                if !matches!(phase, Phase::Ended | Phase::Cancelled) {
                    return taken;
                }
                // Fingers that lift from a held edge take the lift, however little the pull shows.
                if self.release_edge(scene, now)
                    && phase == Phase::Ended
                    && (dx, dy) == (0., 0.)
                    && !self.changes.contains(&Change::Consumed)
                {
                    self.changes.push(Change::Consumed);
                }
                if taken && let Input::Wheel { dx, dy, .. } = &mut input.event {
                    (*dx, *dy) = (0., 0.);
                }
            }
            Input::Wheel {
                point,
                dx,
                dy,
                momentum,
                ..
            } if momentum != Phase::None => {
                return self.glide_edge(scene, point, distance(dx, dy), now);
            }
            Input::Wheel { .. } => self.end_glide(false),
            _ => (),
        }
        false
    }

    fn end_glide(&mut self, pulled: bool) {
        self.wheel_pulled = pulled;
        if let Some(edge) = &mut self.edge {
            edge.glides = false;
        }
    }

    fn glide_edge(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) -> bool {
        if self.wheel_pulled {
            return true;
        }
        let Some(instance) = self
            .edge
            .as_ref()
            .filter(|edge| edge.glides && scene.elastic(edge.instance, !self.host_stops_bounce).is_some())
            .map(|edge| edge.instance)
        else {
            return false;
        };
        if d.x != 0. || d.y != 0. {
            self.glide_scroll(scene, instance, point, d, now);
        }
        true
    }

    pub(crate) fn glide_owner(&self) -> Option<InstanceId> {
        self.glide?.owner
    }

    pub(super) fn glide(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) {
        let Some((id, at)) = self.glide_owner()
            .filter(|_| d.x != 0. || d.y != 0.)
            .and_then(|id| Some((id, scene.targets.iter().position(|t| t.identity == id)?)))
        else {
            return self.stop_glide();
        };
        let instance = at as u32;
        if let Some(titles) = ChoiceInput::find(scene.choices, instance) {
            if !titles.turns(d.x) {
                return self.stop_glide();
            }
            self.scroll_titles(scene, id, d.x);
            self.changes.push(Change::Consumed);
        } else if self
            .walk
            .local_point(&scene.tree, scene.root, instance, point)
            .is_some()
        {
            self.glide_scroll(scene, instance, point, d, now);
        } else {
            self.stop_glide();
        }
    }

    pub(crate) fn holds_edge(&self, instance: u32) -> bool {
        self.edge.as_ref().is_some_and(|edge| edge.instance == instance)
    }

    pub(crate) fn stop_glide(&mut self) {
        if let Some(glide) = &mut self.glide {
            *glide = Glide::default();
            if let Some(edge) = &mut self.edge {
                edge.glides = false;
            }
        }
    }

    fn glide_scroll(
        &mut self,
        scene: &mut Scene<'_>,
        instance: u32,
        point: Point,
        d: Point,
        now: f64,
    ) {
        let Some((mut s, track)) = scene.elastic(instance, !self.host_stops_bounce) else {
            return self.stop_glide();
        };
        let policy = scene.targets[instance as usize].scroll_policy;
        let turned = s.horizontal && !policy.horizontal_only && d.y != 0.;
        let delta = if s.horizontal && !turned { d.x } else { d.y };
        let wanted = s.value - delta;
        s.settle(s.clamp(wanted));
        if self.edge.as_ref().is_some_and(|edge| edge.instance == instance) {
            self.edge = None;
        }
        self.wheel_pulled = (wanted - s.value).abs() > 1e-6;
        self.move_scroll(scene, instance, s);
        let last = self.glide.and_then(|glide| glide.since);
        if !self.wheel_pulled {
            if let Some(glide) = &mut self.glide {
                glide.since = Some(now);
            }
            self.changes.push(Change::Consumed);
            return;
        }
        self.stop_glide();
        if !turned && !self.reduces_motion && stretches(s, track, delta) {
            self.drop_edge(scene);
            let mut edge = Edge::new(instance, point, s, now);
            let speed = bounce_speed(delta, now, last.unwrap_or(f64::NAN));
            edge.stretch.settle(s.value, speed, track, scene.scale, now);
            self.edge = Some(edge);
        }
    }

    fn pull_edge(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) -> bool {
        self.step_edge(scene, now);
        let Some((instance, is_held)) = self.edge.as_ref().map(|e| (e.instance, e.is_held()))
        else {
            return false;
        };
        let Some((s, _)) = scene.elastic(instance, !self.host_stops_bounce) else {
            return false;
        };
        let (along, across) = if s.horizontal { (d.x, d.y) } else { (d.y, d.x) };
        if !is_held
            && (along.abs() <= across.abs()
                || self.wheel_router.claimed(now)
                || self.hit(scene, point, |id, _| id == instance).is_none())
        {
            return false;
        }
        let id = scene.targets[instance as usize].identity;
        self.wheel_router.hold(axis(s), id, now);
        self.hold_edge(scene, along, now);
        let moved = scene.targets[instance as usize].scroll;
        if moved.is_some_and(|m| m.value != s.value && overscroll(m.value, m.furthest) == 0.) {
            self.edge = None;
        }
        true
    }

    pub(super) fn stretch_edge(
        &mut self,
        scene: &mut Scene<'_>,
        point: Point,
        delta: f64,
        along: Axis,
        owner: Option<u32>,
        now: f64,
    ) {
        if delta.abs() <= SMALLEST_PULL {
            return;
        }
        let found = owner.or_else(|| {
            self.hit(scene, point, |_, t| {
                !t.scroll_policy.pager
                    && t.scroll
                        .is_some_and(|s| s.furthest > 0. && axis(s) == along)
            })
            .or_else(|| {
                self.hit(scene, point, |_, t| {
                    let p = t.scroll_policy;
                    along == Axis::Vertical
                        && t.scroll.is_some_and(|s| !s.horizontal)
                        && (p.elastic_start || p.elastic_end)
                })
            })
            .map(|h| h.instance)
        });
        let Some((instance, (s, track))) = found.and_then(|id| Some((id, scene.elastic(id, !self.host_stops_bounce)?)))
        else {
            return;
        };
        if axis(s) != along || !stretches(s, track, delta) {
            return;
        }
        self.drop_edge(scene);
        self.edge = Some(Edge {
            glides: owner.is_some(),
            ..Edge::new(instance, point, s, now)
        });
        self.wheel_pulled = owner.is_none();
        self.hold_edge(scene, delta, now);
    }

    fn hold_edge(&mut self, scene: &mut Scene<'_>, delta: f64, now: f64) {
        let Some((edge, (s, track))) = self
            .edge
            .as_mut()
            .and_then(|e| scene.elastic(e.instance, !self.host_stops_bounce).map(|found| (e, found)))
        else {
            return;
        };
        edge.until = now
            + if self.host_rests {
                Router::TIMEOUT
            } else {
                LONGEST_HOLD
            };
        let offset = edge.stretch.pull(s.value, delta, track, scene.scale);
        self.place_edge(scene, s, offset);
    }

    fn place_edge(&mut self, scene: &mut Scene<'_>, mut s: ScrollPosition, offset: f64) {
        let Some(edge) = &mut self.edge else { return };
        edge.placed = (offset, overscroll(offset, s.furthest));
        if offset != s.value {
            let instance = edge.instance;
            s.settle(offset);
            self.move_scroll(scene, instance, s);
        }
    }

    /// Whether a held edge let go: the lift is then taken, even where the pull is too small to show.
    pub(super) fn release_edge(&mut self, scene: &mut Scene<'_>, now: f64) -> bool {
        // The fingers that lift tell how fast they were moving, once.
        let lifted = std::mem::take(&mut self.lift_speed);
        let Some(edge) = self.edge.as_mut().filter(|edge| edge.is_held()) else {
            return false;
        };
        if self.reduces_motion {
            self.drop_edge(scene);
        } else if let Some((s, track)) = scene.elastic(edge.instance, !self.host_stops_bounce) {
            let speed = if s.horizontal { lifted.x } else { lifted.y };
            edge.stretch.settle(s.value, speed, track, scene.scale, now);
        }
        true
    }

    fn step_edge(&mut self, scene: &mut Scene<'_>, now: f64) {
        let Some(edge) = &self.edge else { return };
        let found = scene.elastic(edge.instance, !self.host_stops_bounce)
            .filter(|(s, track)| edge.is_placed(*s) && held(*track, s.value) == s.value);
        let seen = self
            .walk
            .local_point(&scene.tree, scene.root, edge.instance, edge.point)
            .is_some();
        let Some((s, track)) = found.filter(|_| seen) else {
            return self.drop_edge(scene);
        };
        if edge.is_held() && now >= edge.until {
            self.release_edge(scene, now);
        }
        let Some(edge) = self.edge.as_mut().filter(|edge| !edge.is_held()) else {
            return;
        };
        edge.stretch.follow(track, overscroll(s.value, s.furthest));
        let Some(offset) = edge.stretch.settled_offset(now) else {
            return self.drop_edge(scene);
        };
        let rests = edge.is_held();
        self.place_edge(scene, s, offset);
        if rests {
            self.drop_edge(scene);
        }
    }

    pub(super) fn drop_edge(&mut self, scene: &mut Scene<'_>) {
        let Some(edge) = self.edge.take() else { return };
        if let Some((mut s, _)) = scene.elastic(edge.instance, !self.host_stops_bounce)
            && s.move_by(0.)
        {
            self.move_scroll(scene, edge.instance, s);
        }
    }
}
