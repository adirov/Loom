use super::{Frame, Item, Scene, Shape, layer::{drawn, whole_pixels}};
use gpui::{BorderStyle, Bounds, Corners, Pixels, Window, px, quad, rgba};
use std::{cell::{Cell, RefCell}, ops::Range};

const MARGIN: Pixels = px(2.);
const PART: u32 = 0x00c853ff;
const WHOLE: u32 = 0xff1744ff;

thread_local! {
    pub static SHOWS_DAMAGE: Cell<bool> = Cell::new(std::env::var_os("LOOM_GPUI_DAMAGE").is_some_and(|value| value == "1"));
    static PAINTED: RefCell<Vec<Range<usize>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn painted(items: &Range<usize>) {
    if SHOWS_DAMAGE.get() {
        PAINTED.with_borrow_mut(|painted| painted.push(items.clone()));
    }
}

pub(super) fn covered(item: &Item, scale: f32) -> Bounds<Pixels> {
    let clipped = |bounds: Bounds<Pixels>| bounds.intersect(&item.clip);
    match &item.shape {
        Shape::Text(..) => drawn(item).unwrap_or_default(),
        Shape::Glass(glass) => clipped(glass.effect.bounds.map(|side| px(side.as_f32() / scale))),
        Shape::Pattern(pattern) => clipped(pattern.bounds),
        Shape::Backdrop(backdrop) => clipped(backdrop.bounds),
        _ => drawn(item).unwrap_or(item.clip),
    }
}

fn place(item: &Item, viewport: &Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let painted = covered(item, scale);
    if painted.is_empty() { painted } else { whole_pixels(painted.dilate(MARGIN), scale).intersect(viewport) }
}

fn joined(places: impl IntoIterator<Item = Bounds<Pixels>>) -> Vec<Bounds<Pixels>> {
    let mut marks: Vec<Bounds<Pixels>> = Vec::new();
    for mut mark in places.into_iter().filter(|place| !place.is_empty()) {
        while let Some(at) = marks.iter().position(|other| other.intersects(&mark)) {
            mark = mark.union(&marks.swap_remove(at));
        }
        marks.push(mark);
    }
    marks
}

fn paint(marks: &[Bounds<Pixels>], color: u32, window: &mut Window) {
    let color = rgba(color);
    for mark in marks {
        window.paint_quad(quad(*mark, Corners::default(), color.opacity(0.12), MARGIN, color, BorderStyle::default()));
    }
}

impl Frame {
    pub(super) fn measure(&mut self, viewport: Bounds<Pixels>, scale: f32) {
        if SHOWS_DAMAGE.get() {
            self.places.extend(self.items.iter().map(|item| place(item, &viewport, scale)));
        }
    }
}

impl Scene {
    fn places(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let hidden = self.hidden();
        if hidden > 0 && range.end <= hidden {
            return Vec::new();
        }
        let range = range.start.max(hidden)..range.end;
        let own = |items: Range<usize>| self.frame.as_deref().and_then(|frame| frame.places.get(items)).unwrap_or_default();
        let (mut places, mut start) = (Vec::new(), range.start);
        for (items, look) in self.parts_in(&range) {
            places.extend_from_slice(own(start..items.start));
            places.extend(look.places(0..look.items().len()));
            start = items.end;
        }
        places.extend_from_slice(own(start..range.end));
        places
    }

    pub(super) fn places_outside(&self, kept: impl Iterator<Item = Range<usize>>) -> Vec<Bounds<Pixels>> {
        if !SHOWS_DAMAGE.get() {
            return Vec::new();
        }
        let mut start = 0;
        let mut gone = Vec::new();
        for items in kept.chain(std::iter::once(self.items().len()..0)) {
            gone.extend(self.places(start..items.start));
            start = items.end;
        }
        gone
    }

    pub(super) fn mark_parts(&self, still: usize, moving: impl Iterator<Item = Range<usize>>, left: &Cell<Vec<Bounds<Pixels>>>, window: &mut Window) {
        if !SHOWS_DAMAGE.get() {
            return;
        }
        let painted = PAINTED.take();
        let moved: Vec<_> = moving.flat_map(|items| self.places(items)).collect();
        let before = left.replace(moved.clone());
        if still > 0 && painted.iter().map(Range::len).sum::<usize>() == still {
            self.mark_whole(window);
        } else {
            let places = painted.into_iter().flat_map(|items| self.places(items));
            paint(&joined(places.chain(moved).chain(before)), PART, window);
        }
    }

    pub(super) fn mark_whole(&self, window: &mut Window) {
        if let Some(frame) = self.frame.as_deref().filter(|_| SHOWS_DAMAGE.get()) {
            paint(&[frame.viewport], WHOLE, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{
        media::tests::exclusive,
        stage::{begin, end, loom_text_paint, rect, reset},
        text::{self, loom_text_begin, loom_text_end, loom_text_free, loom_text_line, loom_text_span},
    };

    #[test]
    fn a_text_is_marked_where_it_was_also_after_it_is_freed() {
        let _guard = exclusive();
        reset();
        text::tests::install_bundled();
        SHOWS_DAMAGE.set(true);
        loom_text_begin();
        loom_text_span(c"typing".into(), c"IBM Plex Sans".into(), 14., 400., 0, 0xff, 0., 0.);
        loom_text_line(0, u32::MAX, false, 0, 0);
        let id = loom_text_end();
        let frame = || {
            begin(rect(0., 0., 400., 300.), 1.);
            loom_text_paint(id, 0, 100., 100., 1., 1., false, 0);
            end()
        };
        let shown = frame();
        loom_text_free(id);
        let place = shown.places(0..1)[0];
        assert!(place.contains(&gpui::point(px(110.), px(96.))) && place.size.width < px(120.) && place.size.height < px(80.), "{place:?}");
        assert!(frame().places(0..1)[0].is_empty());
        SHOWS_DAMAGE.set(false);
        assert!(frame().frame.as_deref().unwrap().places.is_empty());
        text::reset();
        reset();
    }

    #[test]
    fn marks_that_touch_become_one() {
        let places = [rect(0., 0., 10., 10.), rect(20., 0., 10., 10.), rect(50., 0., 0., 10.), rect(8., 2., 14., 4.), rect(100., 0., 5., 5.)];
        assert_eq!(joined(places), [rect(0., 0., 30., 10.), rect(100., 0., 5., 5.)]);
    }
}
