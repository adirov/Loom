use super::{
    Point,
    batch::{Controls, Input, Scene, TimedInput},
    chain::{Router, finite},
    scroll::ScrollPosition,
    stretch::{Stretch, edges, held, overscroll, reaches},
    wheel::{Axis, Phase},
};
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
    fn elastic(&self, instance: u32) -> Option<(ScrollPosition, Edges)> {
        let t = self.targets.get(instance as usize)?;
        let s = t.scroll?;
        let p = t.scroll_policy;
        let mirrored = s.horizontal && t.rtl;
        let track = edges(
            s.furthest,
            s.viewport,
            p.elastic_start,
            p.elastic_end,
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
            Input::CancelScroll => self.release_edge(scene, now),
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
                self.release_edge(scene, now);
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
        let Some((instance, (mut s, track))) = self
            .edge
            .as_ref()
            .filter(|edge| edge.glides)
            .and_then(|e| Some((e.instance, scene.elastic(e.instance)?)))
        else {
            return false;
        };
        if d.x == 0. && d.y == 0. {
            return true;
        }
        let policy = scene.targets[instance as usize].scroll_policy;
        let turned = s.horizontal && !policy.horizontal_only && d.y != 0.;
        let delta = if s.horizontal && !turned { d.x } else { d.y };
        let wanted = s.value - delta;
        s.settle(s.clamp(wanted));
        self.edge = None;
        self.wheel_pulled = (wanted - s.value).abs() > 1e-6;
        self.move_scroll(scene, instance, s);
        if self.wheel_pulled && !turned && !self.reduces_motion && stretches(s, track, delta) {
            let mut edge = Edge::new(instance, point, s, now);
            edge.stretch
                .settle(s.value, -delta * 60., track, scene.scale, now);
            self.edge = Some(edge);
        }
        true
    }

    fn pull_edge(&mut self, scene: &mut Scene<'_>, point: Point, d: Point, now: f64) -> bool {
        self.step_edge(scene, now);
        let Some((instance, is_held)) = self.edge.as_ref().map(|e| (e.instance, e.is_held()))
        else {
            return false;
        };
        let Some((s, _)) = scene.elastic(instance) else {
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
        let Some((instance, (s, track))) = found.and_then(|id| Some((id, scene.elastic(id)?)))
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
            .and_then(|e| scene.elastic(e.instance).map(|found| (e, found)))
        else {
            return;
        };
        edge.until = now + LONGEST_HOLD;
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

    pub(super) fn release_edge(&mut self, scene: &mut Scene<'_>, now: f64) {
        let Some(edge) = self.edge.as_mut().filter(|edge| edge.is_held()) else {
            return;
        };
        if self.reduces_motion {
            self.drop_edge(scene);
        } else if let Some((s, track)) = scene.elastic(edge.instance) {
            edge.stretch.settle(s.value, 0., track, scene.scale, now);
        }
    }

    fn step_edge(&mut self, scene: &mut Scene<'_>, now: f64) {
        let Some(edge) = &self.edge else { return };
        let found = scene
            .elastic(edge.instance)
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

    fn drop_edge(&mut self, scene: &mut Scene<'_>) {
        let Some(edge) = self.edge.take() else { return };
        if let Some((mut s, _)) = scene.elastic(edge.instance)
            && s.move_by(0.)
        {
            self.move_scroll(scene, edge.instance, s);
        }
    }
}
