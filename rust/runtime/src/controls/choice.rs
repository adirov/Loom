use super::{
    Point,
    segments::{Segments, Style, Touch},
    step_slider::{self, Geometry, Lens, StepSlider},
    widgets::SegmentSelection,
};
use crate::{
    display::{ThumbLens, ThumbLook},
    identity::InstanceId,
    layout::{
        box_model::Size,
        page::{MARKERS, PageLayout, STEPS},
        style::flag,
        tree::Kind,
    },
    model::Value,
    session::{EvaluatedProperty, Session},
    values::Result,
};
use std::hash::{DefaultHasher, Hash, Hasher};

const APPLY_DELAY: f64 = 0.42;

#[derive(Clone, Debug)]
pub struct ChoiceInput {
    pub instance: u32,
    pub current: f64,
    shape: Shape,
}

#[derive(Clone, Debug)]
enum Shape {
    Titles {
        style: Style,
        widths: Vec<f64>,
        labels: u64,
        offset: f64,
    },
    Steps(Geometry),
}

impl ChoiceInput {
    pub(super) fn read(
        session: &Session<'_>,
        page: &PageLayout,
        instance: u32,
        element: u32,
        props: &[EvaluatedProperty],
    ) -> Result<Option<Self>> {
        let tree = &page.layout.tree;
        let node = tree.n(element);
        let widths = page.segment_widths.get(&element);
        let shape = if node.kind == Kind::Segments {
            let Some(((titles, rtl), widths)) = page.segment_titles(element).zip(widths) else {
                return Ok(None);
            };
            if widths.len() != titles.labels.len() {
                return Ok(None);
            }
            let mut labels = DefaultHasher::new();
            if titles.overlapping {
                titles.keys.hash(&mut labels);
                titles.labels.hash(&mut labels);
            }
            Shape::Titles {
                style: titles.style(node.frame, rtl),
                widths: widths.clone(),
                labels: labels.finish(),
                offset: 0.,
            }
        } else {
            let values = session.values();
            let read = |key| props.iter().rev().find(|p| p.key == key).map(|p| p.value);
            let markers = step_slider::markers(values, read(MARKERS).unwrap_or(Value::Null))?;
            let widths = widths.map_or(&[][..], Vec::as_slice);
            if markers.map_or(0, |m| m.len()) != widths.len() {
                return Ok(None);
            }
            let style = tree.style(element);
            Shape::Steps(Geometry::new(
                Size {
                    width: node.frame.width,
                    height: node.frame.height,
                },
                step_slider::options(values, read(STEPS).unwrap_or(Value::Null))?.len(),
                style.padding,
                style.has(flag::TITLED),
                widths,
                page.layout.scale,
            ))
        };
        Ok(Some(Self {
            instance,
            current: super::tracking::current(session, props),
            shape,
        }))
    }

    pub fn find(choices: &[Self], instance: u32) -> Option<&Self> {
        let index = choices
            .binary_search_by_key(&instance, |c| c.instance)
            .ok()?;
        choices.get(index)
    }

    pub(crate) fn scroll(&mut self, to: impl FnOnce(u32) -> f64) {
        if let Shape::Titles { offset, .. } = &mut self.shape {
            *offset = to(self.instance);
        }
    }

    pub(super) fn follow(&self, state: &mut Segments) {
        let Shape::Titles {
            style,
            widths,
            labels,
            ..
        } = &self.shape
        else {
            return;
        };
        let overlaps = style.overlapping;
        let index = SegmentSelection::index(self.current, widths.len(), overlaps);
        state.follow(Some(*labels), overlaps, index, widths.len());
        state.layout.set(*style, widths);
        let clears = SegmentSelection::allows_none(self.current, overlaps);
        state.apply(index, None, widths.len(), false, clears);
    }

    pub(super) fn press(&self, point: Point) -> Option<Segments> {
        let Shape::Titles { offset, .. } = self.shape else {
            return None;
        };
        let mut state = Segments::default();
        self.follow(&mut state);
        state.scroll_offset = offset;
        state.press(point).then(|| {
            state
        })
    }

    pub(super) fn drag(&self, state: &mut Segments, point: Point) {
        self.follow(state);
        state.touch(Touch::Drag(point));
    }

    pub(super) fn turns(&self, distance: f64) -> bool {
        let Shape::Titles { offset, .. } = self.shape else {
            return false;
        };
        let mut state = Segments::default();
        self.follow(&mut state);
        state.scroll_offset = offset;
        state.touch(Touch::Scroll(distance));
        state.scroll_offset != offset
    }

    pub(super) fn neighbour(&self, right: bool) -> Option<usize> {
        let Shape::Titles { style, widths, .. } = &self.shape else {
            return None;
        };
        let count = widths.len();
        let forward = right != style.rtl;
        match SegmentSelection::index(self.current, count, style.overlapping) {
            Some(i) if forward => (i + 1 < count).then_some(i + 1),
            Some(i) => i.checked_sub(1),
            None if forward => (count > 0).then_some(0),
            None => count.checked_sub(1),
        }
    }

    pub(super) fn overflow(&self) -> f64 {
        let mut state = Segments::default();
        self.follow(&mut state);
        state.layout.maximum
    }

    pub(super) fn title(&self, point: Point) -> Option<usize> {
        let state = self.press(point)?;
        let slots: Vec<_> = state.layout.slots(state.scroll_offset).collect();
        state.layout.hit(point.x, &slots)
    }

    pub fn over_step(&self, point: Point) -> bool {
        let Shape::Steps(geometry) = &self.shape else {
            return false;
        };
        geometry.step_rects().any(|r| {
            point.x >= r.x && point.x < r.x + r.width && point.y >= r.y && point.y < r.y + r.height
        })
    }
}

struct Thumb {
    id: InstanceId,
    state: StepSlider,
    waiting: Option<(usize, f64)>,
    lens: ThumbLens,
}

impl Thumb {
    fn move_lens(&mut self, geometry: &Geometry, from: Option<f64>, effects: Effects, time: f64) {
        let is_installed = self.lens.is_installed();
        match self.state.lens(is_installed, effects.calm, || effects.glass) {
            Lens::Unchanged => {}
            Lens::Remove => self.lens = ThumbLens::default(),
            Lens::Update => {
                let pose = self.state.lens_pose(geometry, from.map(|at| geometry.thumb(at)));
                self.lens.aim(pose, from.is_some(), time);
            }
        }
    }

    fn moving(&self, time: f64) -> bool {
        self.waiting.is_some()
            || self.state.held_until().is_some()
            || self.state.settle(time).is_some()
            || self.lens.is_installed()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Effects {
    pub calm: bool,
    pub glass: bool,
}

#[derive(Default)]
pub(super) struct Steps(Vec<Thumb>);

impl Steps {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn moving(&self, time: f64) -> bool {
        self.0.iter().any(|thumb| thumb.moving(time))
    }

    pub fn looks(&mut self, time: f64) -> Vec<(InstanceId, ThumbLook)> {
        let look = |thumb: &mut Thumb| ThumbLook {
            position: thumb.state.position(time),
            glass: thumb.lens.look(time),
        };
        self.0.iter_mut().map(|thumb| (thumb.id, look(thumb))).collect()
    }

    pub fn follow<'a>(
        &mut self,
        time: f64,
        effects: Effects,
        find: impl Fn(InstanceId, bool) -> Option<&'a ChoiceInput>,
    ) {
        self.0.retain_mut(|thumb| {
            let Some(choice) = find(thumb.id, thumb.state.tracking()) else {
                return false;
            };
            thumb.state.show(choice.current, choice.steps(), false, time);
            if let Shape::Steps(geometry) = &choice.shape
                && thumb.lens.is_installed()
            {
                thumb.move_lens(geometry, None, effects, time);
                thumb.lens.look(time);
            }
            thumb.state.tracking() || thumb.moving(time)
        });
    }

    pub fn press(&mut self, id: InstanceId, choice: &ChoiceInput, point: Point, effects: Effects, time: f64) -> bool {
        let Shape::Steps(geometry) = &choice.shape else {
            return false;
        };
        if !geometry.contains(point) {
            return false;
        }
        let index = self.0.iter().position(|t| t.id == id).unwrap_or_else(|| {
            let mut state = StepSlider::default();
            state.show(choice.current, geometry.count, false, time);
            self.0.push(Thumb {
                id,
                state,
                waiting: None,
                lens: ThumbLens::default(),
            });
            self.0.len() - 1
        });
        let thumb = &mut self.0[index];
        thumb.waiting = None;
        if let Some(from) = thumb.state.press(point, geometry, effects.glass, effects.calm, time) {
            thumb.move_lens(geometry, Some(from), effects, time);
        }
        true
    }

    pub fn drag(&mut self, id: InstanceId, choice: &ChoiceInput, point: Point, effects: Effects, time: f64) {
        if let Shape::Steps(geometry) = &choice.shape
            && let Some(thumb) = self.0.iter_mut().find(|t| t.id == id)
        {
            thumb.state.drag(point.x, geometry);
            thumb.move_lens(geometry, None, effects, time);
        }
    }

    pub fn release(&mut self, id: InstanceId, choice: Option<&ChoiceInput>, effects: Effects, time: f64) {
        self.0.retain_mut(|thumb| {
            if thumb.id != id {
                return true;
            }
            let release = thumb.state.release(effects.calm, time);
            if let Some(release) = release
                && let Some(ChoiceInput { shape: Shape::Steps(geometry), .. }) = choice
            {
                thumb.move_lens(geometry, Some(release.from), effects, time);
            }
            thumb.waiting = release.filter(|r| r.changes).map(|r| (r.index, time + APPLY_DELAY));
            thumb.moving(time)
        });
    }

    pub fn cancel(&mut self) {
        self.0.retain(|t| !t.state.tracking());
    }

    pub fn step(&mut self, id: InstanceId, direction: i32) -> Option<Option<usize>> {
        let at = self.0.iter().position(|t| t.id == id)?;
        let next = self.0[at].state.step(direction as isize);
        if next.is_some() {
            self.0.remove(at);
        }
        Some(next)
    }

    pub fn report(&mut self, time: f64, mut send: impl FnMut(InstanceId, usize)) {
        for thumb in &mut self.0 {
            if let Some((index, _)) = thumb.waiting.take_if(|w| w.1 <= time) {
                thumb.state.report(index);
                send(thumb.id, index);
            }
        }
    }
}

impl ChoiceInput {
    pub(super) fn steps(&self) -> usize {
        match &self.shape {
            Shape::Steps(geometry) => geometry.count,
            Shape::Titles { widths, .. } => widths.len(),
        }
    }
}

#[cfg(test)]
#[path = "choice_tests.rs"]
mod tests;
