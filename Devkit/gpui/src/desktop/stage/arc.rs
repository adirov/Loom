use super::{Fill, Item, LoomPathPlace, Outline, PathStyleKey, Scene, Shape, Stage, cycle::depth_after, layer::{self, Round}, outline, part::Draw, stage};
use crate::desktop::window::{ask, staged_at};
use gpui::{Pixels, Point, hsla};
use loom_render::{drawing::Endless, scene_strokes::placed_points};

#[derive(Clone, Copy)]
pub(super) struct Pending {
    path: Endless,
    offset: [f64; 2],
    place: LoomPathPlace,
}

#[derive(Clone)]
pub(super) struct Arc {
    pub(super) item: usize,
    key: u64,
    drawn: Pending,
    by: Point<Pixels>,
    style: PathStyleKey,
    fill: Fill,
    is_cut: bool,
}

impl Arc {
    pub(super) fn play(&self, time: f64) -> f64 {
        stage(|s| {
            if let Some(shape) = s.arc_shape(self, time) {
                s.push(None, shape);
            }
        });
        Endless::EVERY
    }

    fn outline(&self, s: &mut Stage, verbs: &[u8], points: &[[f64; 2]]) -> Option<Outline> {
        let Pending { offset, place, .. } = self.drawn;
        s.steps.clear();
        s.dash.clear();
        s.name = None;
        s.trace(verbs, &placed_points(points, offset), place);
        let (x, y) = (f32::from(self.by.x), f32::from(self.by.y));
        s.steps.iter_mut().for_each(|step| *step = step.moved(x, y));
        outline(s, self.style)
    }

    fn whole(&self, s: &mut Stage) -> Option<Item> {
        let path = self.drawn.path.whole()?;
        let shape = Shape::Path(self.outline(s, &path.verbs, &path.points)?, self.fill);
        let Item { clip, curve, .. } = *s.frame.items.get(self.item)?;
        Some(Item { clip, shape, curve })
    }
}

impl Stage {
    pub(super) fn begin_arc(&mut self, path: Endless, offset: [f64; 2], place: LoomPathPlace) -> bool {
        let is_seen = self.visible_clip(None).is_some();
        self.arc = is_seen.then_some(Pending { path, offset, place });
        is_seen
    }

    pub(super) fn keep_arc(&mut self, item: usize, key: u64, style: PathStyleKey, fill: Fill) {
        #[cfg(test)]
        if super::cycle::REFUSES.get() {
            return;
        }
        let is_free = !self.parts.is_open() && !self.layers.is_open() && self.blend.is_none() && self.stops.is_empty();
        if is_free && matches!(fill, Fill::Solid(_)) && self.frame.items.len() > item && let Some(drawn) = self.arc.take() {
            self.frame.arcs.push(Arc { item, key, drawn, by: Point::default(), style, fill, is_cut: false });
        }
    }

    fn arc_shape(&mut self, arc: &Arc, time: f64) -> Option<Shape> {
        let path = arc.drawn.path.path(time)?;
        let path = arc.outline(self, &path.verbs, &path.points)?;
        self.layers.record(self.keeps_steps(&path.area), self.frame.items.len(), &path.contours);
        Some(Shape::Path(path, arc.fill))
    }

    pub(super) fn arc_or_clear(&mut self, arc: &Arc, old: &Outline, by: Point<Pixels>) -> Option<Shape> {
        let arc = Arc { by, ..arc.clone() };
        self.arc_shape(&arc, staged_at()).or_else(|| self.placed_path(old, &Fill::Solid(hsla(0., 0., 0., 0.)), by, &[]))
    }

    pub(super) fn put_arcs(&mut self, scene: &Scene, by: Point<Pixels>) {
        let (first, is_free) = (self.frame.items.len() - scene.items().len(), self.can_play());
        for arc in scene.arcs() {
            let item = first + arc.item;
            let clip = self.frame.items[item].clip;
            if clip.is_empty() {
                continue;
            }
            if is_free {
                self.add_part(Draw::Arc(Arc { by, item, ..arc.clone() }), clip, item..item + 1, Endless::EVERY);
            } else {
                ask(Endless::EVERY);
            }
        }
    }

    pub(super) fn round_arcs(&mut self, start: usize, round: &Round) {
        for at in 0..self.frame.arcs.len() {
            let arc = self.frame.arcs[at].clone();
            if arc.item >= start && arc.whole(self).is_none_or(|whole| round.cuts(&whole, self.scale)) {
                self.frame.arcs[at].is_cut = true;
            }
        }
    }

    pub(super) fn end_arcs(&mut self) {
        self.arc = None;
        if (0..self.frame.arcs.len()).all(|at| self.arc_plays(at)) {
            return;
        }
        self.frame.arcs.clear();
        self.frame.cycles.clear();
    }

    fn arc_plays(&mut self, at: usize) -> bool {
        let arc = self.frame.arcs[at].clone();
        let items = &self.frame.items;
        let is_there = matches!(items.get(arc.item), Some(Item { shape: Shape::Path(outline, _), .. }) if outline.key == arc.key);
        is_there
            && !arc.is_cut
            && depth_after(&items[..arc.item], 0) == 0
            && arc.whole(self).is_some_and(|whole| layer::drawn(&whole).is_none_or(|area| !self.layers.reads_item(arc.item, &area)))
    }
}

impl Scene {
    pub(super) fn arcs(&self) -> &[Arc] {
        self.frame.as_deref().map_or(&[], |frame| frame.arcs.as_slice())
    }
}
