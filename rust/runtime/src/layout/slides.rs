use super::{
    box_model::Size,
    flights::Moment,
    page::{PageLayout, TextHost},
    tree::{Kind, Tree, bit},
};
use crate::{
    controls::paging::SETTLE_DURATION,
    display::{Display, Grid, Stage},
    identity::InstanceId,
    session::Session,
    values::Result,
};
use loom_motion::{Curve, REVEAL_DURATION, clamped, slide_curve};

struct Slide {
    target: f64,
    distance: f64,
    start: f64,
    curve: Curve,
}

impl Slide {
    fn position(&self, time: f64, target: f64) -> Option<f64> {
        let elapsed = time - self.start;
        (elapsed >= 0. && elapsed < self.curve.duration)
            .then(|| target + self.distance * (1. - self.curve.progress(elapsed)))
    }

    fn place(&self, tree: &mut Tree, e: u32, moment: Moment) -> bool {
        let pager = tree.is_pager(e);
        let target = if pager { tree.pager_rest(e) } else { self.target };
        let (width, rtl) = (tree.n(e).frame.width, tree.n(e).has(bit::RTL));
        let position = self.position(moment.now, target).filter(|_| !moment.reduces_motion);
        let state = tree.own_scroll(e);
        state.offset.x = clamped(position.unwrap_or(target), (state.content.width - width).max(0.));
        if pager {
            state.pager_offset = if rtl { state.offset.x - target } else { target - state.offset.x };
            if position.is_none() {
                state.pager_keep = -1;
            }
        }
        position.is_some()
    }
}

fn strip(page: &PageLayout, id: InstanceId) -> Option<u32> {
    let tree = &page.layout.tree;
    page.live(id).filter(|&e| tree.n(e).kind == Kind::HScroll && tree.scroll(e).is_some())
}

#[derive(Default)]
pub struct Slides {
    strips: Vec<(InstanceId, Option<Slide>)>,
}

impl Slides {
    pub fn moving(&self) -> bool {
        self.strips.iter().any(|(_, slide)| slide.is_some())
    }

    pub(crate) fn motion(&self, page: &mut PageLayout, e: u32) -> Option<(f64, f64, f64, Curve)> {
        let id = page.identity(e);
        let slide = self.strips.iter().find(|(strip, _)| *strip == id)?.1.as_ref()?;
        let tree = &mut page.layout.tree;
        let target = if tree.is_pager(e) { tree.pager_rest(e) } else { slide.target };
        Some((tree.offset(e).x, target + slide.distance, target, slide.curve))
    }

    pub fn targets(&self, page: &mut PageLayout) -> Vec<(u32, f64)> {
        let sliding = self.strips.iter().filter_map(|(id, slide)| Some((id, slide.as_ref()?.target)));
        sliding
            .filter_map(|(id, target)| {
                let e = page.live(*id)?;
                let tree = &mut page.layout.tree;
                Some((e, if tree.is_pager(e) { tree.pager_rest(e) } else { target }))
            })
            .collect()
    }

    pub fn stop(&mut self, id: InstanceId) {
        for (strip, slide) in &mut self.strips {
            if *strip == id {
                *slide = None;
            }
        }
    }

    pub fn step(&mut self, page: &mut PageLayout, moment: Moment) {
        for (id, slide) in &mut self.strips {
            let Some(active) = slide else { continue };
            let Some(e) = strip(page, *id) else { continue };
            let moment = Moment { reduces_motion: moment.reduces_motion || page.is_out_of_sight(e), ..moment };
            let tree = &mut page.layout.tree;
            if !tree.own_scroll(e).reveal_from.is_nan() || !active.place(tree, e, moment) {
                *slide = None;
            }
        }
    }

    pub fn start(
        &mut self,
        page: &mut PageLayout,
        session: &mut Session<'_>,
        host: &mut impl TextHost,
        viewport: Size,
        moment: Moment,
    ) -> Result<()> {
        let mut started = false;
        for (id, slide) in &mut self.strips {
            let Some(e) = strip(page, *id) else { continue };
            let tree = &mut page.layout.tree;
            let (pager, width) = (tree.is_pager(e), tree.n(e).frame.width);
            let state = tree.own_scroll(e);
            let from = std::mem::replace(&mut state.reveal_from, f64::NAN);
            if from.is_finite() {
                let target = state.offset.x;
                let distance = clamped(from, (state.content.width - width).max(0.)) - target;
                let begun = Slide {
                    target,
                    distance,
                    start: moment.now,
                    curve: slide_curve(if pager { SETTLE_DURATION } else { REVEAL_DURATION }),
                };
                *slide = (distance != 0. && begun.place(tree, e, moment)).then_some(begun);
                if pager && slide.is_none() {
                    tree.own_scroll(e).pager_keep = -1;
                }
                started |= slide.is_some();
            }
        }
        if started {
            session.project(|session| page.show_again(session, host, viewport))?;
        }
        Ok(())
    }

    pub fn display(
        &mut self,
        page: &mut PageLayout,
        stage: Stage,
        viewport: Size,
        grid: Grid,
        display: &mut Display,
    ) -> bool {
        let changed = page.display_at(stage, viewport, grid, display);
        if changed {
            if display.flat_dirty
                && self.strips.is_empty()
                && display.drawing().is_none_or(|scene| scene.hscrolls.is_empty())
            {
                return true;
            }
            let prior = std::mem::take(&mut self.strips);
            let mut active: crate::hashing::Map<_, _> = prior
                .into_iter()
                .filter_map(|(id, slide)| slide.map(|s| (id, s)))
                .collect();
            let mut track = |page: &mut PageLayout, e: u32| {
                let id = page.identity(e);
                if let Some(state) = page.layout.tree.scroll(e)
                    && !state.reveal_from.is_nan()
                {
                    page.layout.tree.own_scroll(e).reveal_from = f64::NAN;
                }
                self.strips.push((id, active.remove(&id)));
            };
            if display.flat_dirty {
                if let Some(scene) = display.drawing() {
                    for &e in &scene.hscrolls {
                        track(page, e);
                    }
                }
            } else {
                for layer in &display.layers {
                    if page.layout.tree.n(layer.element).kind == Kind::HScroll {
                        track(page, layer.element);
                    }
                }
            }
            let unseen = active.into_iter().filter(|(id, _)| page.live(*id).is_some_and(|e| page.layout.tree.scroll(e).is_some()));
            self.strips.extend(unseen.map(|(id, slide)| (id, Some(slide))));
        }
        changed
    }
}

impl Tree {
    pub(crate) fn pager_rest(&mut self, e: u32) -> f64 {
        let width = (self.n(e).frame.width - self.style(e).padding.horizontal()).max(0.);
        let count = self.laid(e).len();
        let selected = self.selected_page(e);
        let index = if self.n(e).has(bit::RTL) {
            count.saturating_sub(1).saturating_sub(selected)
        } else {
            selected
        };
        index as f64 * width
    }

    pub(crate) fn follow_pager(&mut self, e: u32, from: f64) -> bool {
        let rest = self.pager_rest(e);
        let is_mirrored = self.n(e).has(bit::RTL);
        let (count, selected) = (self.laid(e).len(), self.selected_page(e));
        let state = self.own_scroll(e);
        let turned = state.pager_offset != 0.;
        state.pager_offset = if is_mirrored { state.offset.x - rest } else { rest - state.offset.x };
        if state.pager_offset == 0. {
            if turned {
                state.reveal_from = from;
            }
            return false;
        }
        let neighbor = if state.pager_offset > 0. { selected.checked_sub(1) } else { Some(selected + 1).filter(|&page| page < count) };
        let keep = neighbor.map_or(-1, |page| page as i32);
        std::mem::replace(&mut state.pager_keep, keep) != keep
    }

    pub(crate) fn attached_slides(&self, e: u32) -> Option<([u32; 2], usize)> {
        if !self.is_pager(e) || !self.n(e).has(bit::LAID) {
            return None;
        }
        let pages = self.n(e).laid;
        let state = self.scroll(e)?;
        let selected = usize::try_from(state.pager_shown).ok()?;
        if selected >= pages.len() {
            return None;
        }
        let keep = state.pager_keep as usize;
        let page = self.id(pages, selected);
        if keep >= pages.len() || keep == selected {
            return Some(([page, page], 1));
        }
        Some((
            [
                self.id(pages, keep.min(selected)),
                self.id(pages, keep.max(selected)),
            ],
            2,
        ))
    }

    /// Whether `e` is on a slide of a pager that Swift has not attached.
    /// It paints nothing there, so nothing on the slide has started to turn.
    pub(crate) fn is_off_slide(&self, e: u32) -> bool {
        let mut node = e;
        while let Some(host) = self.host(node) {
            if self.is_pager(host) {
                match self.attached_slides(host) {
                    Some((slides, count)) if slides[..count].contains(&node) => {}
                    _ => return true,
                }
            }
            node = host;
        }
        false
    }

    pub(crate) fn ink_in_range(
        &self,
        e: u32,
        frame: crate::model::Frame,
        clip: crate::model::Frame,
    ) -> bool {
        ink_margin(self.n(e).kind, frame).is_some_and(|margin| {
            let bounds = widened(frame, margin);
            bounds.x <= clip.x + clip.width
                && bounds.x + bounds.width >= clip.x
                && bounds.y <= clip.y + clip.height
                && bounds.y + bounds.height >= clip.y
        })
    }
}

const FARTHEST_INK: f64 = 60.;

pub(crate) fn ink_margin(kind: Kind, frame: crate::model::Frame) -> Option<f64> {
    match kind {
        Kind::Media => Some(FARTHEST_INK),
        Kind::Image => Some(frame.width.max(frame.height).min(FARTHEST_INK)),
        Kind::Text => Some((frame.height / 4.).min(FARTHEST_INK)),
        _ => None,
    }
}

fn widened(frame: crate::model::Frame, by: f64) -> crate::model::Frame {
    crate::model::Frame {
        x: frame.x - by,
        y: frame.y - by,
        width: frame.width + 2. * by,
        height: frame.height + 2. * by,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_jump_does_not_mount_the_intervening_host() {
        let mut tree = Tree::default();
        let mut style = super::super::style::LayoutStyle::default();
        style.set_flag(super::super::style::flag::PAGER, true);
        let pager = tree.create(Kind::HScroll, style);
        let group = tree.create(Kind::ForEach, Default::default());
        let slides = [0; 3].map(|_| tree.create(Kind::Media, Default::default()));
        tree.set_children(group, &slides);
        tree.set_children(pager, &[group]);
        tree.laid(pager);
        let state = tree.own_scroll(pager);
        state.pager_shown = 2;
        state.pager_keep = 0;
        assert_eq!(
            tree.attached_slides(pager),
            Some(([slides[0], slides[2]], 2))
        );
        let edge = crate::model::Frame {
            x: 300.,
            y: 0.,
            width: 300.,
            height: 180.,
        };
        let clip = crate::model::Frame { x: 0., ..edge };
        assert!(tree.ink_in_range(slides[2], edge, clip));
        assert!(!tree.ink_in_range(slides[2], crate::model::Frame { x: 361., ..edge }, clip));
        tree.own_scroll(pager).pager_keep = -1;
        let (ids, count) = tree.attached_slides(pager).unwrap();
        assert_eq!(&ids[..count], &slides[2..]);
    }

    #[test]
    fn a_view_on_a_slide_that_is_not_attached_is_off_the_slide_through_transparent_wrappers() {
        let mut tree = Tree::default();
        let mut style = super::super::style::LayoutStyle::default();
        style.set_flag(super::super::style::flag::PAGER, true);
        let pager = tree.create(Kind::HScroll, style);
        let group = tree.create(Kind::ForEach, Default::default());
        let slides = [0; 3].map(|_| tree.create(Kind::ZStack, Default::default()));
        let wrapper = tree.create(Kind::Conditional, Default::default());
        let rings = [0; 3].map(|_| tree.create(Kind::InfiniteProgress, Default::default()));
        tree.set_children(group, &slides);
        tree.set_children(pager, &[group]);
        tree.set_children(wrapper, &[rings[2]]);
        tree.set_children(slides[0], &[rings[0]]);
        tree.set_children(slides[1], &[rings[1]]);
        tree.set_children(slides[2], &[wrapper]);
        tree.laid(pager);
        tree.own_scroll(pager).pager_shown = 0;
        tree.own_scroll(pager).pager_keep = -1;
        assert_eq!(rings.map(|ring| tree.is_off_slide(ring)), [false, true, true]);
        tree.own_scroll(pager).pager_shown = 2;
        tree.own_scroll(pager).pager_keep = 0;
        assert_eq!(rings.map(|ring| tree.is_off_slide(ring)), [false, true, false]);
        let alone = tree.create(Kind::InfiniteProgress, Default::default());
        assert!(!tree.is_off_slide(alone));
    }

    #[test]
    fn a_hosted_row_is_prepared_within_the_painter_margin() {
        let mut tree = Tree::default();
        let row = tree.create(Kind::Media, Default::default());
        let clip = crate::model::Frame {
            x: 0.,
            y: 44.,
            width: 320.,
            height: 200.,
        };
        assert!(tree.ink_in_range(row, crate::model::Frame { y: 304., ..clip }, clip));
        assert!(!tree.ink_in_range(row, crate::model::Frame { y: 305., ..clip }, clip));
    }

    #[test]
    fn a_text_is_drawn_while_its_tall_letters_can_still_show() {
        let mut tree = Tree::default();
        let [text, rect] = [Kind::Text, Kind::Rect].map(|kind| tree.create(kind, Default::default()));
        let clip = crate::model::Frame {
            x: 0.,
            y: 0.,
            width: 320.,
            height: 200.,
        };
        let line = |y| crate::model::Frame { y, height: 16., ..clip };
        for y in [-20., 200., 204.] {
            assert!(tree.ink_in_range(text, line(y), clip));
            assert!(!tree.ink_in_range(rect, line(y), clip));
        }
        assert!(!tree.ink_in_range(text, line(-21.), clip));
        assert!(!tree.ink_in_range(text, line(205.), clip));
        let block = crate::model::Frame { y: 261., height: 900., ..clip };
        assert!(!tree.ink_in_range(text, block, clip));
    }

    #[test]
    fn page_travel_tracks_its_rest_until_landing() {
        let slide = Slide {
            start: 0.,
            target: 600.,
            distance: -300.,
            curve: slide_curve(SETTLE_DURATION),
        };
        assert_eq!(slide.position(0., 600.), Some(300.));
        let halfway = slide.position(0.2, 600.).unwrap();
        assert!(halfway > 300. && halfway < 600.);
        assert_eq!(slide.position(0.2, 620.), Some(halfway + 20.));
        assert_eq!(slide.position(SETTLE_DURATION, 600.), None);
    }
}
