use super::{arc::Arc, Frame, Item, Scene, Shape, Stage, Stop, layer::{self, Round}, stage};
use crate::desktop::window::{ask, due, staged_at};
use gpui::{Bounds, Pixels};
use safer_ffi::prelude::*;
use std::{
    iter,
    mem::{replace, take},
    ops::Range,
    rc::Rc,
};

#[derive(Clone)]
pub(super) enum Draw {
    Host(extern "C" fn(u32, f64) -> f64),
    Arc(Arc),
    #[cfg(feature = "desktop")]
    Scene(SceneStep),
}

#[cfg(feature = "desktop")]
#[derive(Clone)]
pub(super) struct SceneStep {
    handle: u64,
    index: usize,
    time: f64,
    draw: crate::desktop::media::Draw,
}

#[cfg(feature = "desktop")]
impl SceneStep {
    fn next(&self, elapsed: f64) -> Option<(crate::desktop::media::Draw, f64)> {
        let (texture, wait) = crate::desktop::window::step_scene(self.handle, self.index, self.time + elapsed)?;
        let data = crate::desktop::media::still(texture)?;
        Some((crate::desktop::media::Draw { data, ..self.draw.clone() }, wait))
    }
}

#[cfg(feature = "desktop")]
impl Stage {
    pub(super) fn put_scene(&mut self, start: usize, handle: u64, index: usize, texture: u32, time: f64, wait: f64) {
        if !self.can_play() || !crate::desktop::window::plays_scenes() { return; }
        let Some(data) = crate::desktop::media::still(texture) else { return };
        let Some((at, draw, clip)) = self.frame.items.iter().enumerate().skip(start).find_map(|(at, item)| {
            if let Shape::Image(d) = &item.shape && std::sync::Arc::ptr_eq(&d.data, &data) && !item.clip.is_empty()
                && !self.parts.drawn.iter().any(|part| part.items.contains(&at)) {
                Some((at, d.clone(), item.clip))
            } else { None }
        }) else { return };
        let step = SceneStep { handle, index, time, draw };
        let position = self.parts.drawn.partition_point(|part| part.items.start < at);
        self.add_part(Draw::Scene(step), clip, at..at + 1, wait);
        self.parts.drawn[position..].rotate_right(1);
    }
}

#[cfg(all(feature = "capture", feature = "desktop"))]
pub(crate) fn scene_count(handle: u64) -> usize {
    stage(|stage| stage.parts.drawn.iter().filter(|part| matches!(&part.draw, Draw::Scene(s) if s.handle == handle)).count())
}

#[cfg(all(feature = "capture", feature = "desktop"))]
pub(crate) fn scene_tick(handle: u64, index: usize, elapsed: f64) -> Option<f64> {
    let (step, at) = stage(|s| s.parts.drawn.iter().filter_map(|p| match &p.draw {
        Draw::Scene(step) if step.handle == handle => Some((step.clone(), p.items.start)),
        _ => None,
    }).nth(index))?;
    let (draw, wait) = step.next(elapsed)?;
    stage(|s| {
        s.frame.items.get_mut(at)?.shape = Shape::Image(draw);
        Some(wait)
    })
}

#[derive(Clone)]
pub(super) struct Part {
    number: u32,
    draw: Draw,
    clip: Bounds<Pixels>,
    rounds: Vec<Round>,
    room: Option<Bounds<Pixels>>,
    above: Vec<Bounds<Pixels>>,
    pub(super) items: Range<usize>,
    shown: Option<Scene>,
    wait: f64,
    due: f64,
    follows: bool,
}

#[derive(Default)]
pub(super) struct Parts {
    open: Option<usize>,
    drawn: Vec<Part>,
    last: u32,
}

impl Parts {
    pub(super) fn begin(&mut self) {
        self.open = None;
        self.drawn.clear();
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn any_after(&self, item: usize) -> bool {
        self.drawn.iter().any(|part| part.items.start > item)
    }

    pub(super) fn round(&mut self, start: usize, round: Round) {
        self.drawn.iter_mut().filter(|part| part.items.start >= start).for_each(|part| part.rounds.push(round));
    }

    pub(super) fn after(&self, start: usize) -> &[Part] {
        &self.drawn[self.drawn.partition_point(|part| part.items.start < start)..]
    }

    pub(super) fn keep(&mut self, start: usize, kept: Vec<Part>) {
        let first = self.drawn.len() - self.after(start).len();
        self.drawn.drain(first..).filter(|part| kept.iter().all(|kept| kept.number != part.number)).for_each(|part| ask(part.wait));
        self.drawn.extend(kept);
    }

    pub(super) fn keep_within(&mut self, start: usize, room: &Bounds<Pixels>) {
        self.drawn.iter_mut().filter(|part| part.items.start >= start).for_each(|part| *part = part.limited(room, iter::empty()));
    }

    pub(super) fn lose(&mut self, start: usize) {
        self.drawn.extract_if(.., |part| part.items.start >= start).for_each(|part| ask(part.wait));
    }
}

impl Stage {
    pub(super) fn can_play(&self) -> bool {
        let is_masked = !self.keeps_groups() && matches!(&self.groups[..], [open] if open.kept == 1);
        self.is_painting && !self.parts.is_open() && self.layering.fades.is_empty() && (self.groups.is_empty() || is_masked) && !self.layers.is_open() && self.blend.is_none() && self.stops.is_empty()
    }

    pub(super) fn add_part(&mut self, draw: Draw, clip: Bounds<Pixels>, items: Range<usize>, wait: f64) -> u32 {
        self.parts.last = self.parts.last.checked_add(1).unwrap_or(1);
        let (due, follows) = due(staged_at(), wait);
        self.parts.drawn.push(Part { number: self.parts.last, draw, clip, rounds: Vec::new(), room: None, above: Vec::new(), items, shown: None, wait, due, follows });
        self.parts.last
    }

    pub(super) fn holds(&self, part: &Part, items: &[Item]) -> bool {
        items.iter().all(|item| {
            matches!(item.shape, Shape::Quad(..) | Shape::Path(..) | Shape::Image(_) | Shape::Specks(_))
                && layer::drawn(item).is_none_or(|area| !self.layers.reads_item(part.items.start, &area) && part.has_room(layer::whole_pixels(area, self.scale)))
                && !part.rounds.iter().any(|round| round.cuts(item, self.scale))
        })
    }

    pub(super) fn end_parts(&mut self) -> Vec<Part> {
        let mut parts = take(&mut self.parts.drawn);
        let is_lost = |part: &mut Part| !self.frame.items.get(part.items.clone()).is_some_and(|items| self.holds(part, items));
        parts.extract_if(.., is_lost).for_each(|part| ask(part.wait));
        parts
    }
}

impl Part {
    pub(super) fn limited(&self, room: &Bounds<Pixels>, above: impl IntoIterator<Item = Bounds<Pixels>>) -> Self {
        let mut part = self.clone();
        part.room = Some(part.room.map_or(*room, |old| old.intersect(room)));
        part.above.extend(above);
        part
    }

    fn has_room(&self, area: Bounds<Pixels>) -> bool {
        area.is_empty() || self.room.is_none_or(|room| area.is_contained_within(&room)) && !self.above.iter().any(|other| other.intersects(&area))
    }

    fn play(&mut self, time: f64) -> bool {
        let kept = stage(|s| {
            s.start(self.clip);
            s.parts.open = Some(0);
            take(&mut s.frame)
        });
        self.wait = match &self.draw {
            Draw::Host(draw) => draw(self.number, time - staged_at()),
            Draw::Arc(arc) => arc.play(time),
            #[cfg(feature = "desktop")]
            Draw::Scene(step) => {
                if let Some((draw, wait)) = step.next(time - staged_at()) {
                    super::image(draw);
                    wait
                } else {
                    -1.
                }
            }
        };
        let (frame, holds) = stage(|s| {
            s.parts.open = None;
            s.layers.forget(0);
            let mut frame = replace(&mut s.frame, kept);
            frame.measure(self.clip, s.scale);
            let holds = self.wait >= 0. && s.holds(self, &frame.items);
            (frame, holds)
        });
        self.shown = Some(Scene::of(frame));
        (self.due, self.follows) = due(time, self.wait);
        holds
    }
}

impl Scene {
    fn of(frame: Frame) -> Self {
        let mut scene = Self::default();
        scene.frame = Some(Rc::new(frame));
        scene
    }

    pub(super) fn parts_in(&self, range: &Range<usize>) -> impl Iterator<Item = (&Range<usize>, &Self)> {
        let is_in = |part: &&Part| part.items.start >= range.start && part.items.end <= range.end;
        self.parts.iter().filter(is_in).filter_map(|part| Some((&part.items, part.shown.as_ref()?)))
    }

    pub fn has_parts(&self) -> bool {
        !self.parts.is_empty()
    }

    pub(super) fn parts_alike(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len() && self.parts.iter().zip(&other.parts).all(|(a, b)| a.items == b.items && self.look(a) == other.look(b))
    }

    fn look<'a>(&'a self, part: &'a Part) -> (&'a [Item], &'a [Stop]) {
        part.shown.as_ref().map_or_else(|| (&self.items()[part.items.clone()], self.stops()), |shown| (shown.items(), shown.stops()))
    }

    pub(super) fn next_part(&self, follows: bool) -> Option<f64> {
        self.parts.iter().filter(|part| part.follows == follows && part.due.is_finite()).map(|part| part.due).reduce(f64::min)
    }

    pub fn next_look(&self) -> Option<f64> {
        self.next_part(true)
    }

    pub fn step(&self, time: f64) -> Option<Self> {
        let mut scene = self.clone();
        scene.time = time;
        scene.parts.iter_mut().filter(|part| part.due <= time).all(|part| part.play(time)).then_some(scene)
    }
}

#[ffi_export]
pub fn loom_part_begin() {
    stage(|s| {
        s.parts.open = s.can_play().then_some(s.frame.items.len());
    });
}

#[ffi_export]
pub fn loom_part_end(wait: f64, draw: extern "C" fn(u32, f64) -> f64) -> u32 {
    stage(|s| {
        let clip = s.clips.last().copied().filter(|clip| (0. ..f64::INFINITY).contains(&wait) && !clip.is_empty());
        let (Some(start), Some(clip)) = (s.parts.open.take(), clip) else { return 0 };
        s.add_part(Draw::Host(draw), clip, start..s.frame.items.len(), wait)
    })
}
