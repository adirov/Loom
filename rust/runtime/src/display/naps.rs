use std::ops::Range;

use super::Scene;
use super::keyframes::{Channel, Keyframes};
use super::list::{EVERYWHERE, NOWHERE, around, framed, joined, moved, widened};
use super::motion::Stage;
use crate::layout::page::PageLayout;
use crate::layout::style::flag;
use crate::layout::tree::{Kind, NIL, bit};
use crate::model::Frame;

#[derive(Clone, Copy)]
struct Nap {
    element: u32,
    first: u32,
    end: u32,
    inner: u32,
}

#[derive(Default)]
struct Round {
    movers: Vec<u32>,
    naps: Vec<Nap>,
    listened: bool,
}

impl Round {
    fn outermost(&self, naps: Range<usize>) -> usize {
        std::iter::successors(naps.end.checked_sub(1), |&at| (self.naps[at].inner as usize).checked_sub(1)).take_while(|&at| at >= naps.start).count()
    }
}

#[derive(Default)]
pub(crate) struct Naps {
    now: Round,
    last: Round,
    key: Option<[u64; 4]>,
    time: f64,
    listens: bool,
    skips: bool,
    pub skipped: usize,
}

pub(super) struct Visit {
    nap: Nap,
    commands: usize,
    wake: Option<f64>,
}

impl Naps {
    pub fn visit(&mut self, e: u32) {
        self.now.movers.push(e);
    }

    pub fn count(&self) -> [u32; 2] {
        [self.now.movers.len() as u32, self.now.naps.len() as u32]
    }

    pub fn goes_on(&self) -> bool {
        self.last.listened || !self.now.listened
    }

    pub fn close(&mut self) {
        self.listens = false;
    }
}

impl PageLayout {
    pub(super) fn begin_naps(&mut self, stage: Option<Stage>) {
        let stage = stage.filter(|_| {
            let movers = &self.movers;
            !movers.motions.is_empty() && movers.clocks.is_empty() && !movers.lending && movers.updates.is_quiet() && !self.flies()
        });
        let key = stage.map(|stage| {
            let pause = match stage.pause_loops {
                super::motion::PauseLoops::FollowWindow => u64::from(!stage.active),
                super::motion::PauseLoops::None => 2,
                super::motion::PauseLoops::All => 3,
                super::motion::PauseLoops::Below(root) => 4 | (u64::from(root) << 3),
            };
            [self.stamp()[0], self.theme.generation(), self.pictures as u64, u64::from(stage.reduces_motion) | (pause << 1) | (u64::from(stage.rests) << 63)]
        });
        let time = stage.map_or(f64::INFINITY, |stage| stage.time);
        let naps = &mut self.movers.naps;
        std::mem::swap(&mut naps.now, &mut naps.last);
        naps.now.movers.clear();
        naps.now.naps.clear();
        naps.skips = key.is_some() && naps.key == key && naps.time <= time;
        (naps.key, naps.time, naps.listens) = (key, time, key.is_some());
        naps.now.listened = naps.listens;
        naps.skipped = 0;
    }

    pub(super) fn still(&self, e: u32, sides: [f32; 4], mut still: [f32; 4]) -> [f32; 4] {
        let node = self.layout.tree.n(e);
        let effects = self.effects.get(&e);
        let transparent = node.kind.transparent();
        let unbounded = effects.is_some_and(|fx| {
            fx.physics().is_some() || fx.scroll_path().is_some() || fx.matrix().is_some() || fx.cube().is_some() || fx.replicas().is_some_and(|copies| copies.count > 1)
                || fx.motions.as_ref().and_then(|m| m.keyframes.as_ref()).is_some_and(|keys| {
                    keys.turns() || fx.original_size && keys.path.is_some()
                })
        });
        let strays = self.poses.get(&e).is_some_and(|pose| {
            pose.rotation % 180.0 != 0.0 || self.layout.right_to_left && pose.offset[0] != 0.0
        });
        if unbounded || strays || self.movers.covers(e) {
            return EVERYWHERE;
        }
        if !transparent {
            still = widened(still, effects.map_or(0.0, |effects| effects.spread()));
            let keys = effects.and_then(|fx| fx.motions.as_ref()?.keyframes.as_ref());
            if let Some(keys) = keys.filter(|keys| keys.repeats()) {
                still = self.cycle_bounds(e, still, keys);
            } else if let Some(pose) = self.posed(e, node.frame) {
                still = joined(still, around(pose.bounds(framed(still))));
            }
        }
        let still = widened(joined(sides, still), 1.0);
        if still.iter().all(|side| side.is_finite()) { still } else { EVERYWHERE }
    }

    fn cycle_bounds(&self, e: u32, still: [f32; 4], keys: &Keyframes) -> [f32; 4] {
        let frame = self.layer(e, self.layout.tree.n(e).frame);
        let turn = self.turn(e);
        let mut scale = turn.scale.map(f64::abs);
        let mut offset = turn.offset.map(f64::abs);
        let mut rotates = turn.angle != 0.;
        let mut resize = 0.;
        let mut grow = self.effects.get(&e).and_then(|fx| fx.shadow).map_or(0., |shadow| {
            let [x, y] = shadow.offset.map(f64::abs);
            x.max(y) + 3. * shadow.radius.abs()
        });
        for (channel, peak) in keys.peaks() {
            match channel {
                Channel::Scale => scale = [peak; 2],
                Channel::ScaleX => scale[0] = peak,
                Channel::ScaleY => scale[1] = peak,
                Channel::X => offset[0] = peak,
                Channel::Y => offset[1] = peak,
                Channel::Rotation => rotates = true,
                Channel::Blur => grow += 3. * peak,
                Channel::LineWidth => grow += peak,
                Channel::Width => resize += peak.max(frame.width),
                Channel::Height => resize += peak.max(frame.height),
                _ => {}
            }
        }
        let center = self.pivot(e, frame);
        let sides = widened(still, grow + resize).map(f64::from);
        let mut radius = [0, 1].map(|i| (center[i] - sides[i]).max(sides[i + 2] - center[i]));
        if rotates {
            radius = [radius[0].hypot(radius[1]); 2];
        }
        let [lo_x, hi_x] = if !rotates && scale[0] == 1.0 && turn.scale[0] == 1.0 {
            [sides[0] - offset[0] - resize, sides[2] + offset[0] + resize]
        } else {
            let dx = radius[0] * scale[0] + offset[0] + resize;
            [center[0] - dx, center[0] + dx]
        };
        let [lo_y, hi_y] = if !rotates && scale[1] == 1.0 && turn.scale[1] == 1.0 {
            [sides[1] - offset[1] - resize, sides[3] + offset[1] + resize]
        } else {
            let dy = radius[1] * scale[1] + offset[1] + resize;
            [center[1] - dy, center[1] + dy]
        };
        joined(
            still,
            around(Frame {
                x: lo_x,
                y: lo_y,
                width: (hi_x - lo_x).max(0.0),
                height: (hi_y - lo_y).max(0.0),
            }),
        )
    }

    pub(super) fn cycle_is_far(&self, e: u32, clip: Frame, origin: [f64; 2]) -> bool {
        let reach = self.reaches[e as usize];
        if reach.still == EVERYWHERE {
            return false;
        }
        if self.is_far(e, clip, origin) {
            return true;
        }
        if self
            .layout
            .tree
            .children(e)
            .iter()
            .any(|&child| self.layout.tree.n(child).has(bit::ROAMS))
        {
            return false;
        }
        let Some(fx) = self.effects.get(&e) else { return false };
        let Some(keys) = fx.motions.as_ref().and_then(|m| m.keyframes.as_ref()) else { return false };
        let sides = if outside(reach.sides, clip, origin) {
            reach.sides
        } else {
            let Some(mut exact) = self.scene_sides(e, 0) else { return false };
            let frame = self.layout.tree.n(e).frame;
            if (frame.width <= 0.0 || frame.height <= 0.0)
                && (keys.animates_size()
                    || fx.path().is_some()
                    || fx.shadow.is_some()
                    || fx.plain_shadow > 0.0)
            {
                exact = joined(exact, around(frame));
            }
            if exact == NOWHERE {
                return true;
            }
            if !outside(exact, clip, origin) {
                return false;
            }
            exact
        };
        let spread = if fx.plain_shadow > 0.0
            || fx.shader().is_some()
            || fx.glass().is_some()
            || fx.emitter().is_some()
            || fx.dust().is_some()
        {
            fx.spread()
        } else {
            3. * fx.blur + fx.morphology().map_or(0., |m| m.radius.abs() + 3. * m.blur)
        };
        outside(self.cycle_bounds(e, widened(sides, spread), keys), clip, origin)
    }

    fn scene_sides(&self, e: u32, depth: usize) -> Option<[f32; 4]> {
        if depth >= 32 {
            return None;
        }
        let node = self.layout.tree.n(e);
        let (kind, frame, count) = (node.kind, node.frame, node.kids.len());
        if self.layout.tree.style(e).has(flag::HIDDEN) {
            return Some(NOWHERE);
        }
        let transparent = kind.transparent();
        let effects = self.effects.get(&e);
        if depth > 0
            && (node.has(bit::ROAMS)
                || self.movers.covers(e)
                || self.entrances.affects_reach(e)
                || self.matching.arriving_frame(e).is_some()
                || self.row_flight(e).is_some()
                || effects.is_some_and(|fx| {
                    fx.roams()
                        || fx.matrix().is_some()
                        || fx.physics().is_some()
                        || fx.path().is_some()
                        || fx.tilt().is_some()
                        || fx.replicas().is_some_and(|r| r.count > 1)
                }))
        {
            return None;
        }
        let mut sides = if transparent || frame.width <= 0.0 || frame.height <= 0.0 {
            NOWHERE
        } else {
            let margin = crate::layout::slides::ink_margin(kind, frame);
            margin.map_or(around(frame), |margin| widened(around(frame), margin))
        };
        let scrolls = matches!(kind, Kind::Scroll | Kind::HScroll);
        if !scrolls
            && kind != Kind::Scene3D
            && !(self.paints[e as usize].clips && self.clips_children(e, kind))
        {
            let by = if transparent { [0.0; 2] } else { [frame.x, frame.y] };
            for at in 0..count {
                let child = self.layout.tree.children(e)[at];
                let inner = self.scene_sides(child, depth + 1)?;
                sides = joined(sides, moved(inner, by));
            }
        }
        if !transparent && sides != NOWHERE && depth > 0 {
            if let Some(effects) = effects {
                sides = widened(sides, effects.spread());
            }
            if let Some(pose) = self.posed(e, self.layer(e, frame)) {
                sides = around(pose.bounds(framed(sides)));
            }
        }
        Some(sides)
    }

    fn is_far(&self, e: u32, clip: Frame, origin: [f64; 2]) -> bool {
        outside(self.reaches[e as usize].still, clip, origin)
    }

    fn naps_on(&mut self, e: u32) -> bool {
        let naps = &self.movers.naps;
        let at = self.reaches[e as usize].nap;
        let Some(&nap) = naps.last.naps.get(at as usize).filter(|nap| naps.skips && nap.element == e) else {
            return false;
        };
        self.sleep_on([nap.first, nap.inner], [nap.end, at + 1]);
        true
    }

    pub(super) fn sleep_on(&mut self, from: [u32; 2], to: [u32; 2]) {
        let movers = &mut self.movers;
        let (naps, paint) = (&mut movers.naps, movers.paint);
        let base = naps.count();
        let [seen, slept] = [0, 1].map(|i| from[i] as usize..to[i] as usize);
        for &mover in &naps.last.movers[seen] {
            if let Some(motion) = movers.motions.get_mut(&mover) {
                movers.painted += usize::from(motion.stamp(paint));
                movers.runs += usize::from(motion.playing().is_some());
            }
            naps.now.movers.push(mover);
        }
        for kept in &naps.last.naps[slept.clone()] {
            self.reaches[kept.element as usize].nap = naps.now.naps.len() as u32;
            naps.now.naps.push(Nap {
                first: kept.first - from[0] + base[0],
                end: kept.end - from[0] + base[0],
                inner: kept.inner - from[1] + base[1],
                ..*kept
            });
        }
        naps.skipped += if naps.skips { naps.last.outermost(slept) } else { 0 };
        debug_assert!(self.sleeps_rightly(base[0] as usize), "a part changed while it was skipped");
    }

    fn sleeps_rightly(&self, first: usize) -> bool {
        self.movers.naps.now.movers[first..].iter().all(|&e| {
            let kind = self.layout.tree.n(e).kind;
            let effects = self.effects.get(&e).cloned().unwrap_or_default();
            let frame = self.layer(e, self.layout.tree.n(e).frame);
            let model = self.model(e, kind, &self.paints[e as usize], &effects, frame);
            let motion = self.movers.motions.get(&e);
            motion.is_some_and(|motion| {
                (!motion.lent || effects.motions.is_some()) && motion.rests_at(&model, &self.traits(e, kind))
            })
        })
    }

    #[inline(always)]
    pub(super) fn prepare_nap(&mut self, e: u32) -> bool {
        if self.movers.naps.listens && self.movers.lag == 0.0 && self.movers.tail == 0.0 {
            let node = self.layout.tree.n(e);
            if !node.has(bit::REACHED) && !self.layout.tree.style(e).has(flag::HIDDEN) {
                self.reached(e, 0);
            }
            const MOVES: u16 = bit::REACHED | bit::ROAMS;
            return self.layout.tree.n(e).bits & MOVES == MOVES;
        }
        false
    }

    #[inline(always)]
    pub(super) fn may_nap(&self, e: u32) -> bool {
        const MOVES: u16 = bit::REACHED | bit::ROAMS;
        self.movers.naps.listens
            && self.movers.lag == 0.0
            && self.movers.tail == 0.0
            && self.layout.tree.n(e).bits & MOVES == MOVES
    }

    pub(super) fn far_visit(&mut self, e: u32, clip: Frame, origin: [f64; 2], into: &mut Scene) -> Option<Option<Visit>> {
        if !self.is_far(e, clip, origin) {
            return None;
        }
        if self.naps_on(e) {
            return Some(None);
        }
        let round = &self.movers.naps.now;
        let (first, inner) = (round.movers.len() as u32, round.naps.len() as u32);
        Some(Some(Visit {
            nap: Nap { element: e, first, end: first, inner },
            commands: into.commands.len(),
            wake: into.wake.take(),
        }))
    }

    pub(super) fn end_visit(&mut self, e: u32, visit: Visit, into: &mut Scene) {
        let rests = into.wake.is_none()
            && into.is_complete()
            && into.commands.len() == visit.commands;
        into.wake = match (into.wake, visit.wake) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let round = &mut self.movers.naps.now;
        self.reaches[e as usize].nap = if rests { round.naps.len() as u32 } else { NIL };
        if rests {
            round.naps.push(Nap { end: round.movers.len() as u32, ..visit.nap });
        }
    }
}

fn outside(sides: [f32; 4], clip: Frame, origin: [f64; 2]) -> bool {
    let [left, top, right, bottom] = sides.map(f64::from);
    let [x, y] = [clip.x - origin[0], clip.y - origin[1]];
    right < x || bottom < y || left > x + clip.width || top > y + clip.height
}

#[cfg(test)]
#[path = "naps_tests.rs"]
mod tests;
