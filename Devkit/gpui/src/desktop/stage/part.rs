use super::{Frame, Item, Scene, Shape, Stage, Stop, layer::{self, Round}, stage};
use crate::desktop::window::{ask, due, staged_at};
use gpui::{Bounds, Pixels};
use safer_ffi::prelude::*;
use std::{
    mem::{replace, take},
    ops::Range,
    rc::Rc,
};

#[derive(Clone)]
pub(super) struct Part {
    number: u32,
    draw: extern "C" fn(u32, f64) -> f64,
    clip: Bounds<Pixels>,
    rounds: Vec<Round>,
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

    pub(super) fn lose(&mut self, start: usize) {
        self.drawn.extract_if(.., |part| part.items.start >= start).for_each(|part| ask(part.wait));
    }
}

impl Stage {
    fn holds(&self, part: &Part, items: &[Item]) -> bool {
        items.iter().all(|item| {
            matches!(item.shape, Shape::Quad(..) | Shape::Path(..) | Shape::Image(_) | Shape::Specks(_))
                && layer::drawn(item).is_none_or(|area| !self.layers.reads(&area))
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
    fn play(&mut self, time: f64) -> bool {
        let kept = stage(|s| {
            s.start(self.clip);
            s.parts.open = Some(0);
            take(&mut s.frame)
        });
        self.wait = (self.draw)(self.number, time - staged_at());
        let (frame, holds) = stage(|s| {
            s.parts.open = None;
            s.layers.forget(0);
            let frame = replace(&mut s.frame, kept);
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
        let is_alone = s.is_painting && !s.parts.is_open() && s.layering.fades.is_empty() && s.groups.is_empty() && !s.layers.is_open() && s.blend.is_none() && s.stops.is_empty();
        s.parts.open = is_alone.then_some(s.frame.items.len());
    });
}

#[ffi_export]
pub fn loom_part_end(wait: f64, draw: extern "C" fn(u32, f64) -> f64) -> u32 {
    stage(|s| {
        let clip = s.clips.last().copied().filter(|clip| (0. ..f64::INFINITY).contains(&wait) && !clip.is_empty());
        let (Some(start), Some(clip)) = (s.parts.open.take(), clip) else { return 0 };
        s.parts.last = s.parts.last.checked_add(1).unwrap_or(1);
        let ((due, follows), items) = (due(staged_at(), wait), start..s.frame.items.len());
        s.parts.drawn.push(Part { number: s.parts.last, draw, clip, rounds: Vec::new(), items, shown: None, wait, due, follows });
        s.parts.last
    })
}
