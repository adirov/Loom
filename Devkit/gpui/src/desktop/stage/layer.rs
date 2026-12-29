use super::{Fill, Group, Item, LoomSpeck, Outline, PathStyleKey, Shape, Stage, Step, corners, group::MAX_DEPTH, loom_glass_supported, on_pixels, rect, soft, stage, text};
use crate::desktop::{blend::Blend, blur::REACH, media::Draw};
use gpui::{Bounds, CornerCurve, Corners, Edges, Hsla, Pixels, Point, point, px, size};
use safer_ffi::prelude::*;
use std::f32::consts::SQRT_2;

const MAX_COMPARED: usize = 32;
const EDGE_PIXELS: f32 = 2.;
const MAX_BEHIND: usize = 1024;
const SMOOTH_REACH: f32 = 1.6;
const OFF_GRID: f32 = 1. / 512.;
const LEAST_SPARED: f32 = 16_384.;

#[derive(Default)]
pub(super) struct Open {
    pub(super) fades: Vec<usize>,
    rounds: Vec<usize>,
}

impl Open {
    pub(super) fn clear(&mut self) {
        self.fades.clear();
        self.rounds.clear();
    }
}

struct Reach {
    drawn: Bounds<Pixels>,
    ink: Bounds<Pixels>,
}

pub(super) fn drawn(item: &Item) -> Option<Bounds<Pixels>> {
    reach(item).map(|reach| reach.drawn)
}

fn reach(item: &Item) -> Option<Reach> {
    let same = |bounds: Bounds<Pixels>| Some(Reach { drawn: bounds, ink: bounds });
    let Reach { drawn, ink } = match &item.shape {
        Shape::Quad(bounds, ..) | Shape::Blend(_, bounds, ..) => same(*bounds)?,
        Shape::Specks(specks) => same(specks.iter().map(LoomSpeck::bounds).reduce(|whole, speck| whole.union(&speck))?)?,
        Shape::Shadow(bounds, _, shadow) if shadow.inset => same(*bounds)?,
        Shape::Shadow(bounds, _, shadow) => same((*bounds + shadow.offset).dilate(shadow.spread_radius + shadow.blur_radius * REACH))?,
        Shape::Path(outline, _) => same(outline.area)?,
        Shape::Text(id, line, x, baseline, scale, ..) => {
            let block = text::block(*id)?;
            Reach { drawn: block.area(*line as usize, *x, *baseline, *scale)?, ink: block.ink(*line as usize, *x, *baseline, *scale)? }
        }
        Shape::Image(draw) => same(draw.bounds.intersect(&draw.image))?,
        Shape::Turned(turned) => same(turned.bounds())?,
        Shape::Masked(..) | Shape::Pattern(_) | Shape::Glass(_) | Shape::Backdrop(_) | Shape::Group(..) => return None,
    };
    Some(Reach { drawn: drawn.intersect(&item.clip), ink: ink.intersect(&item.clip) })
}

fn is_bordered(shape: &Shape) -> bool {
    matches!(shape, Shape::Quad(_, _, fill, border, color) if *border != Edges::default() && color.a > 0. && !matches!(fill, Fill::Solid(fill) if fill.a == 0.))
}

pub(super) fn covered(items: &[Item]) -> Option<(Bounds<Pixels>, bool)> {
    let (mut overlaps, mut whole, mut inks) = (false, None::<Bounds<Pixels>>, Vec::new());
    let mut meets = |ink: Bounds<Pixels>| {
        let met = inks.len() == MAX_COMPARED || inks.iter().any(|other: &Bounds<Pixels>| other.intersects(&ink));
        inks.push(ink);
        met
    };
    for item in items {
        if let Shape::Group(_, bounds) = &item.shape {
            overlaps = true;
            whole = Some(whole.map_or(*bounds, |whole| whole.union(bounds)));
            continue;
        }
        if matches!(item.shape, Shape::Text(..)) && reach(item).is_none() {
            continue;
        }
        let Reach { drawn, ink } = reach(item)?;
        if drawn.is_empty() {
            continue;
        }
        whole = Some(whole.map_or(drawn, |whole| whole.union(&drawn)));
        if !overlaps && !ink.is_empty() {
            overlaps = match &item.shape {
                Shape::Blend(..) => true,
                Shape::Specks(specks) => specks.iter().any(|speck| meets(speck.bounds().intersect(&item.clip))),
                shape => is_bordered(shape) || meets(ink),
            };
        }
    }
    whole.map(|whole| (whole, overlaps))
}

fn separate_text(items: &[Item]) -> Option<(usize, Bounds<Pixels>)> {
    let count = items.iter().take_while(|item| matches!(item.shape, Shape::Text(..))).count();
    if count == 0 || !matches!(items.get(count)?.shape, Shape::Group(Group::Keep { .. }, _)) {
        return None;
    }
    let (letters, false) = covered(&items[..count])? else { return None };
    let (rest, _) = covered(&items[count..])?;
    (!letters.intersects(&rest)).then_some((count, rest))
}

#[derive(Clone, Copy)]
struct Corner {
    square: Bounds<Pixels>,
    center: Point<Pixels>,
    radius: fn(&Corners<Pixels>) -> Pixels,
}

impl Corner {
    fn all(clip: &Bounds<Pixels>, radii: &Corners<Pixels>) -> impl Iterator<Item = Self> {
        let (clip, radii) = (*clip, *radii);
        let corners: [(bool, bool, fn(&Corners<Pixels>) -> Pixels); 4] =
            [(false, false, |c| c.top_left), (true, false, |c| c.top_right), (true, true, |c| c.bottom_right), (false, true, |c| c.bottom_left)];
        corners.into_iter().filter_map(move |(right, bottom, radius)| {
            let side = radius(&radii);
            let (x, left) = if right { (clip.right() - side, clip.right() - side) } else { (clip.left() + side, clip.left()) };
            let (y, top) = if bottom { (clip.bottom() - side, clip.bottom() - side) } else { (clip.top() + side, clip.top()) };
            (side > Pixels::ZERO).then(|| Self { square: Bounds::new(point(left, top), size(side, side)), center: point(x, y), radius })
        })
    }

    fn holds(&self, shape: &Shape, ink: &Bounds<Pixels>, edge: f32) -> bool {
        self.holds_box(ink, edge) || matches!(shape, Shape::Path(outline, _) if self.holds_outline(outline, edge))
    }

    fn holds_box(&self, ink: &Bounds<Pixels>, edge: f32) -> bool {
        let ink = ink.intersect(&self.square);
        let x = f32::from((self.center.x - ink.left()).max(ink.right() - self.center.x));
        let y = f32::from((self.center.y - ink.top()).max(ink.bottom() - self.center.y));
        x.hypot(y) <= f32::from(self.square.size.width) - edge
    }

    fn holds_outline(&self, outline: &Outline, edge: f32) -> bool {
        let (bounds, area, steps) = (&outline.bounds, &outline.area, &outline.contours.steps);
        let reach = match outline.contours.style {
            PathStyleKey::Fill(_) => SQRT_2,
            PathStyleKey::Stroke { width, join: 0, .. } => f32::from_bits(width) / 2. + f32::from((bounds.left() - area.left()).max(bounds.top() - area.top())),
            PathStyleKey::Stroke { width, .. } => (f32::from_bits(width) / 2. + 1.) * SQRT_2,
        };
        let limit = f32::from(self.square.size.width) - edge - reach;
        let (left, top) = (self.center.x > self.square.left(), self.center.y > self.square.top());
        let is_in = |x: f32, y: f32| {
            let (x, y) = (x - f32::from(self.center.x), y - f32::from(self.center.y));
            (if left { -x } else { x }).max(0.).hypot((if top { -y } else { y }).max(0.)) <= limit
        };
        steps.len() <= MAX_COMPARED && steps.iter().all(|step| match *step {
            Step::Move(x, y) | Step::Line(x, y) => is_in(x, y),
            Step::Cubic([a, b, c, d, x, y]) => is_in(a, b) && is_in(c, d) && is_in(x, y),
            Step::Close => true,
        })
    }

    fn rounds(&self, draw: &Draw, slack: f32) -> bool {
        let seen = draw.bounds.intersect(&draw.image);
        let radius = f32::from((self.radius)(&draw.radii).min(seen.size.width.min(seen.size.height) / 2.));
        let x = f32::from(if self.center.x > self.square.left() { self.center.x - seen.left() } else { seen.right() - self.center.x });
        let y = f32::from(if self.center.y > self.square.top() { self.center.y - seen.top() } else { seen.bottom() - self.center.y });
        let (limit, distance) = (f32::from(self.square.size.width) + slack, (x - radius).max(0.).hypot((y - radius).max(0.)));
        radius > 0. && x.max(y) <= limit && (distance == 0. || distance + radius <= limit)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Round {
    pub(super) clip: Bounds<Pixels>,
    pub(super) radii: Corners<Pixels>,
    pub(super) curve: CornerCurve,
}

impl Round {
    pub(super) fn reaches(&self, area: &Bounds<Pixels>) -> bool {
        Corner::all(&self.clip, &self.radii).any(|corner| corner.square.intersects(area))
    }

    pub(super) fn cuts(&self, item: &Item, scale: f32) -> bool {
        sticks_out(item, &self.clip, &self.radii, self.curve, scale.max(1.))
    }

    fn cuts_any(&self, items: &[Item], scale: f32) -> bool {
        let scale = scale.max(1.);
        let mut active = [None; 4];
        let mut count = 0usize;
        for corner in Corner::all(&self.clip, &self.radii) {
            active[count] = Some(corner);
            count += 1;
        }
        if count == 0 {
            return false;
        }
        let edge = EDGE_PIXELS / scale;
        items.iter().any(|item| {
            let ink = match &item.shape {
                Shape::Quad(..) | Shape::Specks(_) | Shape::Blend(..) | Shape::Backdrop(_) | Shape::Pattern(_) | Shape::Group(..) => return false,
                Shape::Turned(turned) if !turned.clips.is_empty() => return false,
                Shape::Text(id, line, x, baseline, text_scale, ..) => {
                    text::ink(*id, *line as usize, *x, *baseline, *text_scale).map(|ink| ink.intersect(&item.clip))
                }
                Shape::Glass(glass) => glass.painted(scale).map(|painted| painted.intersect(&item.clip)),
                _ => reach(item).map(|reach| reach.ink),
            };
            let Some(ink) = ink else { return false };
            active[..count].iter().flatten().any(|corner| {
                corner.square.intersects(&ink)
                    && !(self.curve == CornerCurve::Circular && corner.holds(&item.shape, &ink, edge))
                    && !(self.curve == CornerCurve::Circular && matches!(&item.shape, Shape::Image(draw) if corner.rounds(draw, edge / 4.)))
            })
        })
    }
}

fn sticks_out(item: &Item, clip: &Bounds<Pixels>, radii: &Corners<Pixels>, curve: CornerCurve, scale: f32) -> bool {
    let ink = match &item.shape {
        Shape::Quad(..) | Shape::Specks(_) | Shape::Blend(..) | Shape::Backdrop(_) | Shape::Pattern(_) | Shape::Group(..) => return false,
        Shape::Turned(turned) if !turned.clips.is_empty() => return false,
        Shape::Text(id, line, x, baseline, text_scale, ..) => {
            text::ink(*id, *line as usize, *x, *baseline, *text_scale).map(|ink| ink.intersect(&item.clip))
        }
        Shape::Glass(glass) => glass.painted(scale).map(|painted| painted.intersect(&item.clip)),
        _ => reach(item).map(|reach| reach.ink),
    };
    let Some(ink) = ink else { return false };
    let edge = EDGE_PIXELS / scale;
    Corner::all(clip, radii).any(|corner| {
        corner.square.intersects(&ink)
            && !(curve == CornerCurve::Circular && corner.holds(&item.shape, &ink, edge))
            && !(curve == CornerCurve::Circular && matches!(&item.shape, Shape::Image(draw) if corner.rounds(draw, edge / 4.)))
    })
}

pub(super) fn touches(item: &Item, area: &Bounds<Pixels>) -> bool {
    reach(item).map_or(item.clip, |reach| reach.drawn).intersects(area)
}

pub(super) fn whole_pixels(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let start = bounds.origin.map(|v| px((f32::from(v) * scale + 0.001).floor() / scale));
    let end = bounds.bottom_right().map(|v| px((f32::from(v) * scale - 0.001).ceil() / scale));
    Bounds::from_corners(start, end)
}

pub(super) fn reads_below(item: &Item) -> bool {
    matches!(item.shape, Shape::Blend(..) | Shape::Group(Group::Mix(..) | Group::Erase | Group::Outside, _))
}

fn plain_color(item: &Item, area: &Bounds<Pixels>) -> Option<Hsla> {
    let Shape::Quad(bounds, radii, Fill::Solid(color), border, _) = &item.shape else { return None };
    let holds = bounds.intersect(&item.clip).intersect(area) == *area;
    (holds && color.a >= 1. && *radii == Corners::default() && *border == Edges::default()).then_some(*color)
}

pub(super) fn is_on_grid(bounds: &Bounds<Pixels>, scale: f32) -> bool {
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].into_iter().map(|edge| f32::from(edge) * scale).all(|edge| (edge - edge.round()).abs() < OFF_GRID)
}

fn bands(clip: Bounds<Pixels>, radii: &Corners<Pixels>, curve: CornerCurve, scale: f32) -> Vec<Bounds<Pixels>> {
    let reach = if curve == CornerCurve::Circular { 1. } else { SMOOTH_REACH };
    let [top, bottom] = [radii.top_left.max(radii.top_right), radii.bottom_left.max(radii.bottom_right)].map(|radius| radius * reach);
    let spared = f32::from(clip.size.width) * f32::from(clip.size.height - top - bottom) * scale * scale;
    if spared < LEAST_SPARED || !is_on_grid(&clip, scale) {
        return vec![clip];
    }
    let band = |from: Pixels, height: Pixels| Bounds::new(point(clip.left(), from), size(clip.size.width, height));
    [band(clip.top(), top), band(clip.bottom() - bottom, bottom)].into_iter().filter(|band| !band.is_empty()).collect()
}

fn placed(group: Group, bounds: Bounds<Pixels>) -> Item {
    Item { clip: bounds, shape: Shape::Group(group, bounds), curve: CornerCurve::Circular }
}

fn sheet(area: Bounds<Pixels>, fill: Fill) -> Item {
    let shape = Shape::Quad(area, Corners::default(), fill, Edges::default(), Hsla::transparent_black());
    Item { clip: area, shape, curve: CornerCurve::Circular }
}

impl Stage {
    pub(super) fn depth(&self) -> usize {
        self.layering.fades.len() + self.layering.rounds.len() + self.groups.len()
    }

    fn keep(&mut self, start: usize, clears: bool, bounds: Bounds<Pixels>) {
        self.frame.items.insert(start, placed(Group::Keep { clears }, bounds));
        self.layers.shift(start);
    }

    pub(super) fn blurs_in_effects(&self) -> bool {
        loom_glass_supported() && !self.layers.is_open() && !self.layers.is_in_panel() && self.depth() < MAX_DEPTH
    }

    pub(super) fn soften(&mut self, start: usize, place: Bounds<Pixels>, sigma: f32) -> bool {
        let Some(region) = self.region(place) else { return false };
        self.keep(start, true, region);
        self.frame.items.push(placed(Group::Blur(sigma), region));
        true
    }

    pub(super) fn open_fade(&mut self) -> bool {
        let opens = self.depth() < MAX_DEPTH;
        if opens {
            self.layering.fades.push(self.frame.items.len());
        }
        opens
    }

    pub(super) fn close(&mut self, opacity: f32, records_fade: bool, outer: usize, group: impl FnOnce(bool) -> Option<Group>) -> bool {
        let Some(start) = self.layering.fades.pop() else { return false };
        let is_valid = opacity > 0. && opacity <= 1.;
        if start >= self.frame.items.len() {
            return is_valid;
        }
        let mixes = self.layers.mixes(start);
        let covered = if is_valid { covered(&self.frame.items[start..]) } else { None };
        let placing = covered.and_then(|(whole, overlaps)| Some((group(overlaps || mixes)?, self.region(whole)?)));
        let Some((group, region)) = placing else {
            self.frame.items.truncate(start);
            self.layers.forget(start);
            return false;
        };
        let area = whole_pixels(region, self.scale.max(1.));
        if let Group::Over(opacity) = group
            && let Some(color) = self.plain(start, &area, outer)
        {
            let color = Hsla { a: 1. - opacity, ..color };
            let fill = if records_fade {
                Fill::FadeSheet { color, children: (self.frame.items.len() - start) as u32 }
            } else {
                Fill::Solid(color)
            };
            self.frame.items.push(sheet(area, fill));
            return true;
        }
        if !self.keeps_groups() && !(matches!(group, Group::Mix(..)) && self.layers.is_open()) {
            let is_done = match group {
                Group::Mix(blend, opacity) => soft::mix_below(self, start, region, blend, opacity),
                _ => soft::flatten(self, start, None, &[], opacity),
            };
            if !is_done {
                self.frame.items.truncate(start);
                self.layers.forget(start);
            }
            return is_done;
        }
        let (start, region) = if let Group::Over(alpha) = group
            && !records_fade && !mixes
            && let Some((count, rest)) = separate_text(&self.frame.items[start..])
            && let Some(region) = self.region(rest)
        {
            for item in &mut self.frame.items[start..start + count] {
                if let Shape::Text(_, _, _, _, _, _, opacity, _) = &mut item.shape {
                    *opacity *= alpha;
                }
            }
            (start + count, region)
        } else {
            (start, region)
        };
        self.keep(start, true, region);
        self.frame.items.push(placed(group, region));
        true
    }

    fn plain(&mut self, start: usize, area: &Bounds<Pixels>, outer: usize) -> Option<Hsla> {
        let (behind, faded) = self.frame.items.split_at(start);
        if faded.iter().any(reads_below) {
            return None;
        }
        let first = self.layering.fades.iter().take(outer).last().copied().max(self.layers.start()).unwrap_or(0);
        let at = first + behind.get(first..)?.iter().enumerate().rev().take(MAX_BEHIND).find(|(_, item)| touches(item, area))?.0;
        let color = plain_color(&behind[at], area).filter(|_| !self.parts.any_after(at))?;
        self.replay.look_behind(at);
        Some(color)
    }

    fn region(&mut self, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let margin = px(1. / self.scale.max(1.));
        let (clip, whole) = (self.clips.last()?, on_pixels(bounds.dilate(margin), self.scale.max(1.)));
        self.replay.cut(&whole, clip);
        let region = whole.intersect(clip);
        (!region.is_empty()).then_some(region)
    }
}

#[ffi_export]
pub fn loom_fade_begin() -> bool {
    stage(Stage::open_fade)
}

#[ffi_export]
pub fn loom_fade_end(opacity: f32) -> bool {
    fade_end(opacity, false, false)
}

pub(super) fn fade_end(opacity: f32, records_fade: bool, hosted: bool) -> bool {
    stage(|s| s.close(opacity, records_fade, usize::MAX, |overlaps| (overlaps || hosted).then_some(Group::Over(opacity))))
}

#[ffi_export]
pub fn loom_mix_end(mode: u32, linear: bool, opacity: f32) -> bool {
    stage(|s| {
        let blend = Blend::new(mode, linear);
        s.close(opacity, false, usize::MAX, |_| blend.map(|blend| Group::Mix(blend, opacity)))
    })
}

#[ffi_export]
pub fn loom_cross_end(progress: f32) -> bool {
    stage(|s| {
        let Some((new, old)) = s.layering.fades.pop().zip(s.layering.fades.pop()) else { return false };
        let (is_valid, end) = (progress > 0. && progress <= 1., s.frame.items.len());
        if old >= end {
            return is_valid;
        }
        let covered = if is_valid && old < new && new < end { covered(&s.frame.items[old..]) } else { None };
        let is_done = covered.and_then(|(whole, _)| s.region(whole)).is_some_and(|region| {
            let area = whole_pixels(region, s.scale.max(1.));
            let ground = if s.keeps_groups() { s.plain(old, &area, usize::MAX) } else { None };
            if let Some(color) = ground {
                s.frame.items.insert(new, sheet(area, Fill::Solid(color)));
                s.layers.shift(new);
                s.keep(new, false, region);
                s.frame.items.push(placed(Group::Over(progress), region));
                return true;
            }
            s.keep(new, true, region);
            s.keep(old, true, region);
            s.frame.items.push(placed(Group::Cross(progress), region));
            s.keeps_groups() || soft::is_quick(&area, s.scale) && soft::flatten(s, old, None, &[], 1.)
        });
        if !is_done {
            s.frame.items.truncate(old);
            s.layers.forget(old);
        }
        is_done
    })
}

#[ffi_export]
pub fn loom_round_begin() {
    stage(|s| {
        let start = s.frame.items.len();
        s.layering.rounds.push(start);
    });
}

#[ffi_export]
pub fn loom_round_end(x: f32, y: f32, w: f32, h: f32, a: f32, b: f32, c: f32, d: f32, smooth: bool) {
    finish_round(rect(x, y, w, h), corners(a, b, c, d), smooth);
}

pub(super) fn finish_round(clip: Bounds<Pixels>, radii: Corners<Pixels>, smooth: bool) -> Option<Round> {
    stage(|s| {
        let start = s.layering.rounds.pop()?;
        let curve = if smooth { CornerCurve::Continuous } else { CornerCurve::Circular };
        Round { clip, radii, curve }.apply(s, start)
    })
}

impl Round {
    pub(super) fn bake(self, s: &mut Stage, start: usize) {
        if self.cuts_any(&s.frame.items[start..], s.scale) {
            s.clips.push(soft::boundless());
            soft::cut_corners(s, start, self.clip, soft::sides(&self.radii));
            s.clips.pop();
        }
    }

    pub(super) fn apply(self, s: &mut Stage, start: usize) -> Option<Self> {
        s.round_arcs(start, &self);
        if s.depth() >= MAX_DEPTH || !self.cuts_any(&s.frame.items[start.min(s.frame.items.len())..], s.scale) {
            s.parts.round(start, self);
            return Some(self);
        }
        let Self { clip, radii, curve } = self;
        if !s.keeps_groups() {
            match soft::cut_corners(s, start, clip, soft::sides(&radii)) {
                Some(middle) => s.parts.keep_within(start, &middle),
                None => s.parts.lose(start),
            }
            return None;
        }
        s.parts.lose(start);
        let bands = if s.layers.start().is_some() { vec![clip] } else { bands(clip, &radii, curve, s.scale) };
        let black = Fill::Solid(Hsla { h: 0., s: 0., l: 0., a: 1. });
        for band in bands {
            let Some(region) = s.region(band) else { continue };
            s.keep(start, false, region);
            let shape = Item { clip: region, shape: Shape::Quad(clip, radii, black, Edges::default(), Hsla::transparent_black()), curve };
            s.frame.items.extend([placed(Group::Keep { clears: true }, region), shape, placed(Group::Mask, region)]);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_4;
    use tiny_skia::{FillRule, Mask, Paint, PathBuilder, Pixmap, Transform};
    use super::super::{STAGE, begin, image, loom_blend, loom_clip_pop, loom_clip_push, loom_gradient, loom_gradient_stop, loom_group_begin, loom_group_end, loom_path_begin, loom_path_close, loom_path_cubic, loom_path_dash, loom_path_fill, loom_path_line, loom_path_miter, loom_path_move, loom_path_stroke, part::{loom_part_begin, loom_part_end}, loom_quad, loom_specks, reset};
    use super::super::soft::{loom_blur_begin, loom_blur_end};
    #[cfg(feature = "capture")]
    use crate::desktop::glass::loom_glass;
    use crate::desktop::{glass::set_window_effects, media::tests::{dummy_image, exclusive}};

    fn start() {
        begin(rect(0., 0., 400., 400.), 1.);
        set_window_effects(true);
    }

    fn square(x: f32, y: f32) {
        loom_quad(x, y, 40., 40., 0., 0., 0., 0., 0xff0000ff, 0., 0);
    }

    fn softened(gap: f32, sigma: f32) -> Vec<&'static str> {
        start();
        square(0., 0.);
        loom_blur_begin();
        square(100., 100.);
        square(100. + gap, 120.);
        assert!(loom_blur_end(sigma));
        STAGE.with_borrow(|s| s.frame.items.iter().map(|item| match item.shape {
            Shape::Group(Group::Keep { clears: true }, _) => "keep",
            Shape::Group(Group::Blur(_), _) => "blur",
            Shape::Image(_) => "picture",
            _ => "content",
        }).collect())
    }

    #[test]
    fn content_that_changed_is_blurred_by_the_graphics_card() {
        let _guard = exclusive();
        reset();
        let (moving, still) = (["content", "keep", "content", "content", "blur"], ["content", "picture"]);
        assert_eq!(softened(20., 4.), still);
        assert_eq!(softened(20., 5.), moving);
        assert_eq!(softened(21., 5.), moving);
        assert_eq!(softened(21., 5.), moving);
        start();
        assert_eq!(softened(21., 5.), still);
        assert_eq!(softened(21., 5.), still);
        start();
        set_window_effects(false);
        loom_blur_begin();
        square(130., 100.);
        assert!(loom_blur_end(4.));
        assert!(STAGE.with_borrow(|s| matches!(s.frame.items[..], [Item { shape: Shape::Image(_), .. }])));
        set_window_effects(true);
    }

    fn block(x: f32, y: f32) {
        block_of(x, y, 40.);
    }

    fn block_of(x: f32, y: f32, side: f32) {
        loom_path_begin();
        loom_path_move(x, y);
        for (x, y) in [(x + side, y), (x + side, y + side), (x, y + side)] {
            loom_path_line(x, y);
        }
        loom_path_close();
        loom_path_fill(0x00ff00ff, false);
    }

    const PATH_MARGIN: f32 = 1.;
    const ROUNDS: usize = 2000;

    fn is_cut(scale: f32, radii: [f32; 4], smooth: bool, (x, y): (f32, f32), side: f32) -> bool {
        reset();
        begin(rect(0., 0., 400., 400.), scale);
        set_window_effects(true);
        loom_clip_push(100., 100., 100., 80.);
        loom_round_begin();
        block_of(x, y, side);
        let [a, b, c, d] = radii;
        loom_round_end(100., 100., 100., 80., a, b, c, d, smooth);
        !groups().is_empty()
    }

    fn groups() -> Vec<(usize, Group, Bounds<Pixels>)> {
        STAGE.with_borrow(|s| {
            s.frame.items.iter().enumerate().filter_map(|(i, item)| if let Shape::Group(group, bounds) = item.shape { Some((i, group, bounds)) } else { None }).collect()
        })
    }

    fn count() -> usize {
        STAGE.with_borrow(|s| s.frame.items.len())
    }

    fn ring(x: f32, y: f32, radius: f32, width: f32) {
        loom_path_begin();
        loom_path_move(x + radius, y);
        for i in 0..8 {
            let point = |turn: f32, reach: f32| ((turn * FRAC_PI_4).cos() * radius - (turn * FRAC_PI_4).sin() * reach, (turn * FRAC_PI_4).sin() * radius + (turn * FRAC_PI_4).cos() * reach);
            let (from, reach) = (i as f32, radius * 4. / 3. * (FRAC_PI_4 / 4.).tan());
            let (a, b, end) = (point(from, reach), point(from + 1., -reach), point(from + 1., 0.));
            loom_path_cubic(x + a.0, y + a.1, x + b.0, y + b.1, x + end.0, y + end.1);
        }
        loom_path_stroke(0x00ff00ff, width, 1, 1);
    }

    #[test]
    fn a_ring_in_the_last_row_of_a_card_moves_alone() {
        extern "C" fn again(_: u32, _: f64) -> f64 {
            0.
        }
        let _guard = exclusive();
        for scale in [1., 1.25, 1.5, 2.] {
            reset();
            begin(rect(0., 0., 400., 400.), scale);
            set_window_effects(true);
            loom_round_begin();
            loom_part_begin();
            ring(132.5, 153.5, 20.5, 2.);
            assert!(loom_part_end(0., again) > 0);
            loom_round_end(100., 100., 300., 80., 20., 20., 20., 20., false);
            assert!(groups().is_empty());
            assert_eq!(STAGE.with_borrow_mut(|s| s.end_parts().len()), 1);
        }
        reset();
    }

    #[test]
    fn a_path_that_is_not_cut_leaves_the_corners_free() {
        let _guard = exclusive();
        let mut seed = 1_u32;
        let mut random = |most: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % (most * 8)) as f32 / 8.
        };
        let mut wholes = [0; 4];
        for round in 0..ROUNDS {
            let (scale, radii) = ([1., 1.25, 1.5, 2.][round % 4], [random(24), random(24), random(24), random(24)]);
            let (kind, width, cap, join) = (round / 4 % 4, 1. + random(6), random(3) as u32, random(3) as u32);
            reset();
            begin(rect(0., 0., 64., 64.), scale);
            set_window_effects(true);
            loom_clip_push(8., 8., 48., 48.);
            loom_round_begin();
            if kind == 0 {
                ring(12. + random(40), 12. + random(40), 2. + random(22), width);
            } else {
                loom_path_begin();
                loom_path_miter([4., 10., 40.][round / 16 % 3]);
                if kind == 2 {
                    loom_path_dash(1. + random(6));
                }
                loom_path_move(12. + random(40), 12. + random(40));
                for _ in 0..1 + round / 48 % 3 {
                    loom_path_line(12. + random(40), 12. + random(40));
                    loom_path_cubic(12. + random(40), 12. + random(40), 12. + random(40), 12. + random(40), 12. + random(40), 12. + random(40));
                }
                if kind == 3 { loom_path_fill(0x00ff00ff, round % 3 == 0) } else { loom_path_stroke(0x00ff00ff, width, cap, join) }
            }
            loom_round_end(8., 8., 48., 48., radii[0], radii[1], radii[2], radii[3], false);
            if !groups().is_empty() {
                continue;
            }
            let Some(contours) = STAGE.with_borrow(|s| s.frame.items.first().map(|item| if let Shape::Path(outline, _) = &item.shape { outline.contours.clone() } else { panic!() })) else { continue };
            let Some(mut path) = soft::outline(&contours.steps) else { continue };
            if let PathStyleKey::Stroke { width, cap, join, miter } = contours.style {
                let Some(stroke) = path.stroke(&soft::stroke(f32::from_bits(width), f32::from_bits(miter), cap, join, &contours.dash, 0.), scale) else { continue };
                path = stroke;
            }
            let side = (64. * scale) as u32;
            let map = |radii: [f32; 4]| {
                let (mut clip, mut mask, mut map) = (PathBuilder::new(), Mask::new(side, side).unwrap(), Pixmap::new(side, side).unwrap());
                soft::rounded(&mut clip, [8., 8., 56., 56.], radii);
                mask.fill_path(&clip.finish().unwrap(), FillRule::Winding, true, Transform::from_scale(scale, scale));
                map.fill_path(&path, &Paint::default(), FillRule::Winding, Transform::from_scale(scale, scale), Some(&mask));
                map
            };
            assert!(map(radii) == map([0.; 4]), "round {round}: {radii:?} at {scale}");
            wholes[kind] += 1;
        }
        assert!(wholes.iter().all(|&count| count > ROUNDS / 100), "{wholes:?}");
        reset();
    }

    #[test]
    fn only_overlapping_parts_fade_as_one_picture() {
        let _guard = exclusive();
        reset();
        start();
        square(200., 200.);
        for (second, opacity) in [(50., 0.5), (30., 0.), (30., f32::NAN), (30., 2.)] {
            assert!(loom_fade_begin());
            square(10., 10.);
            square(second, 10.);
            assert!(!loom_fade_end(opacity));
            assert_eq!(count(), 1);
        }
        assert!(loom_fade_begin());
        square(10., 10.);
        square(30., 20.);
        assert!(loom_fade_end(0.5));
        let area = rect(9., 9., 62., 52.);
        assert_eq!(groups(), [(1, Group::Keep { clears: true }, area), (4, Group::Over(0.5), area)]);
        assert!(!loom_fade_end(0.5));
        reset();
    }

    fn page(x: f32, y: f32, w: f32, h: f32) {
        loom_quad(x, y, w, h, 0., 0., 0., 0., 0x203040ff, 0., 0);
    }

    fn fade_pair() {
        assert!(loom_fade_begin());
        square(10., 10.);
        square(30., 20.);
        assert!(loom_fade_end(0.75));
    }

    fn keeps_a_group(behind: impl FnOnce()) -> bool {
        reset();
        start();
        behind();
        let before = groups().len();
        fade_pair();
        groups().len() == before + 2
    }

    #[test]
    fn a_fade_over_one_plain_color_is_covered_by_that_color() {
        let _guard = exclusive();
        reset();
        start();
        page(0., 0., 400., 400.);
        square(200., 200.);
        fade_pair();
        assert_eq!((count(), groups().len()), (5, 0));
        STAGE.with_borrow(|s| {
            let item = s.frame.items.last().unwrap();
            let area = rect(9., 9., 62., 52.);
            let Shape::Quad(bounds, _, Fill::Solid(color), ..) = item.shape else { panic!() };
            let Shape::Quad(_, _, Fill::Solid(page), ..) = s.frame.items[0].shape else { panic!() };
            assert_eq!((item.clip, bounds, color), (area, area, Hsla { a: 0.25, ..page }));
        });
        reset();
    }

    #[test]
    fn a_fade_over_anything_else_keeps_its_group() {
        let _guard = exclusive();
        let whole = || page(0., 0., 400., 400.);
        assert!(!keeps_a_group(whole));
        assert!(!keeps_a_group(|| page(9., 9., 62., 52.)));
        assert!(keeps_a_group(|| {}));
        assert!(keeps_a_group(|| page(0., 0., 400., 60.)));
        assert!(keeps_a_group(|| page(9.5, 0., 400., 400.)));
        assert!(keeps_a_group(|| loom_quad(0., 0., 400., 400., 8., 0., 0., 0., 0x203040ff, 0., 0)));
        assert!(keeps_a_group(|| loom_quad(0., 0., 400., 400., 0., 0., 0., 0., 0x203040fe, 0., 0)));
        assert!(keeps_a_group(|| loom_quad(0., 0., 400., 400., 0., 0., 0., 0., 0x203040ff, 1., 0xffffffff)));
        assert!(keeps_a_group(|| {
            loom_gradient(90.);
            loom_gradient_stop(0., 0xff0000ff);
            loom_gradient_stop(1., 0x0000ffff);
            whole();
        }));
        assert!(keeps_a_group(|| {
            loom_clip_push(0., 0., 400., 60.);
            whole();
            loom_clip_pop();
        }));
        assert!(keeps_a_group(|| {
            whole();
            block(60., 50.);
        }));
        assert!(keeps_a_group(|| {
            whole();
            loom_blend(1, false);
            square(60., 50.);
        }));
        assert!(keeps_a_group(|| {
            page(0., 0., 400., 30.);
            fade_pair();
        }));
        reset();
        start();
        whole();
        assert!(loom_fade_begin());
        square(10., 10.);
        assert!(loom_group_begin(10., 10., 30., 30., true));
        square(20., 20.);
        loom_group_end(2, 1.);
        assert!(loom_fade_end(0.5));
        assert!(matches!(groups().last(), Some((_, Group::Over(0.5), _))));
        reset();
    }

    #[test]
    fn a_fade_does_not_look_behind_the_layer_that_holds_it() {
        let _guard = exclusive();
        for is_inside in [false, true] {
            let blur: (fn(), fn()) = (|| loom_blur_begin(), || assert!(!loom_blur_end(0.)));
            let fade: (fn(), fn()) = (|| assert!(loom_fade_begin()), || assert!(loom_fade_end(0.5)));
            for (begin, end) in [blur, fade] {
                reset();
                start();
                page(0., 0., 400., 400.);
                begin();
                if is_inside {
                    page(0., 0., 400., 400.);
                }
                fade_pair();
                assert_eq!(groups().is_empty(), is_inside);
                end();
            }
        }
        reset();
    }

    #[test]
    fn a_border_and_a_blend_each_fade_with_their_fill() {
        let _guard = exclusive();
        reset();
        start();
        assert!(loom_fade_begin());
        loom_quad(10., 10., 40., 40., 0., 0., 0., 0., 0xff0000ff, 2., 0xffffffff);
        assert!(loom_fade_end(0.5));
        assert_eq!(groups().len(), 2);
        assert!(loom_fade_begin());
        square(10., 10.);
        loom_blend(1, false);
        square(10., 10.);
        assert!(loom_fade_end(0.5));
        assert_eq!(groups().len(), 4);
        assert!(loom_fade_begin());
        assert!(loom_fade_end(0.5));
        reset();
    }

    #[test]
    fn a_mix_accepts_a_view_without_overlaps_and_another_mix() {
        let _guard = exclusive();
        reset();
        start();
        assert!(loom_fade_begin());
        block(10., 10.);
        assert!(loom_mix_end(1, false, 1.));
        let mix = Group::Mix(Blend::new(1, false).unwrap(), 1.);
        assert_eq!(groups().iter().map(|group| group.1).collect::<Vec<_>>(), [Group::Keep { clears: true }, mix]);
        for (mode, opacity) in [(0, 1.), (1, 0.)] {
            assert!(loom_fade_begin());
            square(10., 10.);
            assert!(!loom_mix_end(mode, false, opacity));
        }
        assert!(loom_fade_begin());
        assert!(loom_fade_begin());
        square(10., 10.);
        assert!(loom_mix_end(1, false, 1.));
        assert!(loom_mix_end(17, false, 0.5));
        let outer = Group::Mix(Blend::new(17, false).unwrap(), 0.5);
        let keep = Group::Keep { clears: true };
        let inside = rect(9., 9., 42., 42.);
        let outside = rect(8., 8., 44., 44.);
        assert_eq!(&groups()[2..], [(3, keep, outside), (4, keep, inside), (6, mix, inside), (7, outer, outside)]);
        reset();
    }

    #[test]
    fn a_round_clip_cuts_only_what_reaches_a_corner() {
        let _guard = exclusive();
        reset();
        start();
        let clipped = |x: f32, y: f32| {
            loom_clip_push(100., 100., 100., 80.);
            loom_round_begin();
            block(x, y);
            loom_round_end(100., 100., 100., 80., 20., 0., 0., 0., false);
            loom_clip_pop();
        };
        clipped(130., 100.);
        clipped(170., 150.);
        loom_round_begin();
        square(100., 100.);
        loom_round_end(100., 100., 100., 80., 20., 0., 0., 0., false);
        assert_eq!((count(), groups().len()), (3, 0));
        clipped(90., 90.);
        let area = rect(100., 100., 100., 80.);
        assert_eq!(groups(), [(3, Group::Keep { clears: false }, area), (5, Group::Keep { clears: true }, area), (7, Group::Mask, area)]);
        STAGE.with_borrow(|s| assert!(s.layering.rounds.is_empty() && s.layering.fades.is_empty()));
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_round_clip_cuts_glass_only_at_the_corners_it_paints() {
        let _guard = exclusive();
        for (radii, cuts) in [([20., 0., 0., 0.], true), ([0., 0., 20., 0.], false)] {
            reset();
            begin(rect(0., 0., 400., 400.), 2.);
            loom_clip_push(0., 0., 100., 80.);
            loom_round_begin();
            assert!(loom_glass(crate::glass::tests::shift_program(120, 0.).as_slice().into()));
            loom_round_end(0., 0., 100., 80., radii[0], radii[1], radii[2], radii[3], false);
            assert_eq!(groups().len(), if cuts { 3 } else { 0 });
        }
        reset();
    }

    #[test]
    fn a_picture_needs_no_cut_only_when_its_own_corners_cover_the_corners_of_the_clip() {
        let _guard = exclusive();
        let clip = rect(100., 100., 80., 80.);
        for scale in [1., 2.] {
            for (name, bounds, radii, cuts) in [
                ("the same circle", clip, [40.; 4], false),
                ("square", clip, [0.; 4], true),
                ("a smaller radius", clip, [10.; 4], true),
                ("a larger radius on one corner", clip, [80., 40., 40., 40.], false),
                ("a third of the circle with the radius that fits", rect(100., 100., 80., 26.), [13., 13., 0., 0.], true),
                ("a third of the circle with the full radius", rect(100., 100., 80., 26.), [40., 40., 0., 0.], true),
                ("half of the circle", rect(100., 100., 80., 40.), [40., 40., 0., 0.], true),
                ("the lower third", rect(100., 154., 80., 26.), [0., 0., 13., 13.], true),
                ("a circle inside a border", rect(104., 104., 72., 72.), [36.; 4], false),
                ("the middle", rect(130., 130., 20., 20.), [0.; 4], false),
            ] {
                reset();
                begin(rect(0., 0., 400., 400.), scale);
                set_window_effects(true);
                loom_clip_push(100., 100., 80., 80.);
                loom_round_begin();
                let [a, b, c, d] = radii;
                image(Draw::fitted(bounds, corners(a, b, c, d), dummy_image(2, 2)));
                loom_round_end(100., 100., 80., 80., 40., 40., 40., 40., false);
                assert_eq!(!groups().is_empty(), cuts, "{name} at {scale}");
            }
        }
        reset();
    }

    #[test]
    fn a_picture_with_circular_corners_is_cut_by_a_continuous_clip() {
        let _guard = exclusive();
        let clip = rect(0., 0., 200., 200.);
        let radii = corners(40., 40., 40., 40.);
        let data = dummy_image(2, 2);
        for (smooth, cuts) in [(false, false), (true, true)] {
            reset();
            begin(clip, 1.);
            set_window_effects(true);
            loom_clip_push(0., 0., 200., 200.);
            loom_round_begin();
            image(Draw::fitted(clip, radii, data.clone()));
            let curve = if smooth { CornerCurve::Continuous } else { CornerCurve::Circular };
            STAGE.with_borrow(|s| assert_eq!(sticks_out(s.frame.items.last().unwrap(), &clip, &radii, curve, 1.), cuts, "{smooth}"));
            loom_round_end(0., 0., 200., 200., 40., 40., 40., 40., smooth);
            assert_eq!(!groups().is_empty(), cuts, "{smooth}");
        }
        reset();
    }

    #[test]
    fn a_part_inside_the_curve_of_a_corner_needs_no_cut() {
        let _guard = exclusive();
        let radii = [40., 30., 20., 10.];
        let corners = [(100., 100., 1., 1., 40.), (200., 100., -1., 1., 30.), (200., 180., -1., -1., 20.), (100., 180., 1., -1., 10.)];
        for scale in [1., 2.] {
            for (x, y, right, down, radius) in corners {
                let (mut kept, mut cut) = (0, 0);
                for i in 0..80 {
                    let (across, along) = ((i % 9) as f32 * radius / 8., (i / 9) as f32 * radius / 8.);
                    let side = 3.;
                    let place = |edge: f32, way: f32, gap: f32| if way > 0. { edge + gap } else { edge - gap - side };
                    let at = (place(x, right, across), place(y, down, along));
                    if is_cut(scale, radii, false, at, side) {
                        cut += 1;
                        assert!(across.max(along) < radius + PATH_MARGIN);
                        continue;
                    }
                    kept += 1;
                    let half = 0.5 / scale;
                    let depth = |gap: f32| (radius - gap + half).max(0.);
                    let inside = across >= radius || along >= radius || depth(across).hypot(depth(along)) <= radius - half;
                    assert!(inside, "{radius} {across} {along} {scale}");
                }
                assert!(kept > 0 && cut > 0, "{radius} {kept} {cut}");
            }
        }
        reset();
    }

    #[test]
    fn a_picture_without_room_for_its_corner_is_cut() {
        let _guard = exclusive();
        let data = soft::bitmap(1, 1, vec![255; 4]).unwrap();
        let is_cut = |[x, y, w, h]: [f32; 4], radius: f32| {
            reset();
            start();
            loom_clip_push(100., 100., 100., 80.);
            loom_round_begin();
            let place = rect(x, y, w, h);
            super::super::image(Draw { bounds: place, image: place, radii: corners(0., radius, 0., 0.), opacity: 1., data: data.clone() });
            loom_round_end(100., 100., 100., 80., 0., 20., 0., 0., false);
            loom_clip_pop();
            !groups().is_empty()
        };
        for (place, radius, expected) in [
            ([100., 100., 100., 80.], 20., false),
            ([160., 100., 40., 80.], 20., false),
            ([161., 100., 39., 80.], 20., false),
            ([170., 100., 30., 80.], 20., true),
            ([194., 100., 6., 80.], 20., true),
            ([100., 100., 100., 6.], 20., true),
            ([140., 100., 60., 60.], 100., false),
            ([152., 104., 44., 44.], 22., false),
            ([150., 101., 49., 49.], 6., true),
            ([100., 80., 110., 80.], 8., true),
            ([110., 100., 120., 120.], 60., true),
            ([100., 100., 100., 80.], 0., true),
            ([110., 130., 90., 50.], 0., false),
        ] {
            assert_eq!(is_cut(place, radius), expected, "{place:?} {radius}");
        }
        reset();
    }

    #[test]
    fn a_part_near_the_curve_is_cut_by_pixels_and_by_the_kind_of_curve() {
        let _guard = exclusive();
        let radii = [40.; 4];
        let near = (113. + PATH_MARGIN, 113. + PATH_MARGIN);
        assert!(is_cut(1., radii, false, near, 5.));
        assert!(!is_cut(2., radii, false, near, 5.));
        let deep = (120., 120.);
        assert!(!is_cut(1., radii, false, deep, 5.));
        assert!(is_cut(1., radii, true, deep, 5.));
        reset();
    }

    fn cut_bands(clip: [f32; 4], radii: [f32; 4], smooth: bool, scale: f32, captured: bool) -> Vec<Bounds<Pixels>> {
        reset();
        begin(rect(0., 0., 400., 400.), scale);
        set_window_effects(true);
        if captured {
            loom_blur_begin();
        }
        let ([x, y, w, h], [a, b, c, d]) = (clip, radii);
        loom_clip_push(x, y, w, h);
        loom_round_begin();
        block_of(x, y, w);
        loom_round_end(x, y, w, h, a, b, c, d, smooth);
        let groups = groups();
        let count = groups.len() / 3;
        assert!(groups[..count].iter().all(|(_, group, _)| *group == Group::Keep { clears: false }));
        let (kept, cut) = (groups[..count].iter().rev(), groups[count..].as_chunks::<2>().0);
        assert_eq!(cut.len(), count);
        kept.zip(cut).map(|(kept, [content, mask])| {
            assert_eq!((content.1, mask.1), (Group::Keep { clears: true }, Group::Mask));
            assert!(kept.2 == content.2 && kept.2 == mask.2);
            mask.2
        }).collect()
    }

    #[test]
    fn a_large_view_is_cut_only_in_the_rows_of_its_corners() {
        let _guard = exclusive();
        let clip = [100., 50., 200., 300.];
        let whole = vec![rect(100., 50., 200., 300.)];
        let top = rect(100., 50., 200., 31.);
        assert_eq!(cut_bands(clip, [30., 20., 0., 0.], false, 1., false), [top]);
        assert_eq!(cut_bands(clip, [0., 30., 0., 40.], false, 1., false), [top, rect(100., 309., 200., 41.)]);
        assert_eq!(cut_bands(clip, [30., 20., 0., 0.], false, 2., false), [rect(100., 50., 200., 30.5)]);
        assert_eq!(cut_bands(clip, [30., 20., 0., 0.], true, 1., false), [rect(100., 50., 200., 49.)]);
        assert_eq!(cut_bands(clip, [30., 20., 0., 0.], false, 1., true), whole);
        assert_eq!(cut_bands(clip, [150.; 4], false, 1., false), whole);
        assert_eq!(cut_bands([100., 50., 60., 80.], [20.; 4], false, 1., false), [rect(100., 50., 60., 80.)]);
        assert_eq!(cut_bands([100.25, 50., 200., 300.], [30.; 4], false, 1., false).len(), 1);
        assert_eq!(cut_bands([100.5, 50., 200., 300.], [30.; 4], false, 2., false).len(), 2);
        reset();
    }

    #[test]
    fn specks_overlap_like_single_quads() {
        let _guard = exclusive();
        let row = |count: usize, step: f32| (0..count).map(|i| LoomSpeck { x: 5. + i as f32 * step, y: 7., w: 1., h: 1., color: 0xffffffff }).collect::<Vec<_>>();
        for (specks, meet) in [(row(2, 3.), false), (row(2, 0.5), true), (row(MAX_COMPARED, 3.), false), (row(MAX_COMPARED + 1, 3.), true)] {
            let whole = |record: &dyn Fn()| {
                reset();
                start();
                record();
                STAGE.with_borrow(|s| covered(&s.frame.items).filter(|covered| covered.1).map(|covered| covered.0))
            };
            let single = whole(&|| for s in &specks {
                loom_quad(s.x, s.y, s.w, s.h, 0., 0., 0., 0., s.color, 0., 0);
            });
            assert_eq!(single.is_some(), meet);
            assert_eq!(whole(&|| loom_specks(specks.as_slice().into())), single);
        }
        reset();
    }

    #[test]
    fn a_cross_fade_keeps_both_pictures_in_the_area_that_they_cover() {
        let _guard = exclusive();
        reset();
        start();
        let pictures = |old: (f32, f32), new: (f32, f32)| {
            assert!(loom_fade_begin());
            square(old.0, old.1);
            assert!(loom_fade_begin());
            square(new.0, new.1);
        };
        square(300., 300.);
        pictures((10., 10.), (30., 20.));
        assert!(loom_cross_end(0.25));
        let (region, kept) = (rect(9., 9., 62., 52.), Group::Keep { clears: true });
        assert_eq!(groups(), [(1, kept, region), (3, kept, region), (5, Group::Cross(0.25), region)]);
        let drawn = count();
        for progress in [0., -0.5, 1.5, f32::NAN] {
            pictures((10., 10.), (30., 20.));
            assert!(!loom_cross_end(progress));
            assert_eq!(count(), drawn, "{progress}");
        }
        for has_old in [true, false] {
            assert!(loom_fade_begin());
            if has_old { square(10., 10.) }
            assert!(loom_fade_begin());
            if !has_old { square(10., 10.) }
            assert!(!loom_cross_end(0.5));
            assert_eq!(count(), drawn, "{has_old}");
        }
        assert!(loom_fade_begin() && loom_fade_begin());
        assert!(loom_cross_end(0.5));
        pictures((500., 10.), (10., 500.));
        assert!(loom_cross_end(0.5));
        assert_eq!(count(), drawn);
        assert!(!loom_cross_end(0.5));

        reset();
        start();
        loom_quad(0., 0., 200., 200., 0., 0., 0., 0., 0x204060ff, 0., 0);
        pictures((10., 10.), (30., 20.));
        assert!(loom_cross_end(0.25));
        assert_eq!(groups(), [(2, Group::Keep { clears: false }, region), (5, Group::Over(0.25), region)]);
        assert_eq!(STAGE.with_borrow(|s| plain_color(&s.frame.items[3], &region)), Some(gpui::rgba(0x204060ff).into()));
        reset();
    }

    #[test]
    fn without_effects_only_a_small_cross_fade_is_mixed() {
        let _guard = exclusive();
        for (side, is_mixed) in [(200., true), (400., false)] {
            reset();
            begin(rect(0., 0., 400., 400.), 2.);
            set_window_effects(false);
            loom_fade_begin();
            loom_quad(0., 0., side, side, 0., 0., 0., 0., 0xff0000ff, 0., 0);
            loom_fade_begin();
            loom_quad(0., 0., side, side, 0., 0., 0., 0., 0x0000ffff, 0., 0);
            assert_eq!((loom_cross_end(0.5), count()), (is_mixed, usize::from(is_mixed)));
        }
        set_window_effects(true);
        reset();
    }

    #[test]
    fn nested_layers_stop_at_the_deepest_level() {
        let _guard = exclusive();
        reset();
        start();
        for _ in 0..MAX_DEPTH {
            assert!(loom_fade_begin());
        }
        assert!(!loom_fade_begin());
        loom_blend(1, false);
        square(10., 10.);
        for _ in 1..MAX_DEPTH {
            assert!(loom_mix_end(1, true, 1.));
        }
        assert!(!loom_mix_end(0, true, 1.));
        assert_eq!(count(), 0);
        assert!(!loom_fade_end(1.));
        assert!(loom_fade_begin());
        square(20., 20.);
        assert!(loom_mix_end(2, false, 1.));
        assert_eq!(groups().len(), 2);
        reset();
    }
}

#[cfg(all(test, feature = "capture"))]
mod shots {
    use super::*;
    use super::super::{STAGE, loom_blend, loom_clip_pop, loom_clip_push, loom_group_begin, loom_group_end, loom_group_next, loom_path_begin, loom_path_close, loom_path_fill, loom_path_line, loom_path_move, loom_quad, loom_smooth_corners, loom_text_paint};
    use super::super::soft::{loom_reveal_begin, loom_reveal_end, loom_turn_begin, loom_turn_end};
    use crate::desktop::{blend::capture::{near, quad, shot, shot_at}, glass::loom_glass, text::{loom_text_begin, loom_text_end, loom_text_line, loom_text_span}};
    use std::cell::Cell;

    fn card(badge: Option<f32>) {
        quad(0., 0., 60., 0xffffffff);
        loom_round_begin();
        loom_quad(10., 10., 40., 40., 16., 16., 16., 16., 0x3060c0ff, 0., 0);
        if let Some(place) = badge {
            loom_path_begin();
            loom_path_move(place, place);
            for (x, y) in [(place + 6., place), (place + 6., place + 6.), (place, place + 6.)] {
                loom_path_line(x, y);
            }
            loom_path_close();
            loom_path_fill(0xffff00ff, false);
        }
        loom_round_end(10., 10., 40., 40., 16., 16., 16., 16., false);
    }

    #[test]
    fn a_badge_inside_the_curve_leaves_the_edge_of_its_card_alone() {
        let plain = shot("card", 60., || card(None));
        for (name, place, badged) in [("deep", 24., shot("deep", 60., || card(Some(24.)))), ("near", 18., shot("near", 60., || card(Some(18.))))] {
            for (x, y, pixel) in badged.enumerate_pixels() {
                let covers = |at: u32| (place * 2. ..(place + 6.) * 2.).contains(&(at as f32));
                let expected = if covers(x) && covers(y) { [255, 255, 0, 255] } else { plain.get_pixel(x, y).0 };
                assert_eq!(pixel.0, expected, "{name} {x} {y}");
            }
        }
        let outside = shot("outside", 60., || card(Some(10.)));
        near(&outside, 10., 10., 0xffffff, 0).unwrap();
        near(&outside, 15.5, 15.5, 0xffff00, 0).unwrap();
    }

    thread_local! {
        static LOOK: Cell<(bool, u32, f32)> = const { Cell::new((false, 0, 0.)) };
    }

    fn faded_words() {
        let (is_whole, behind, opacity) = LOOK.get();
        let height = if is_whole { 60. } else { 30. };
        for top in (0..60).step_by(height as usize) {
            loom_quad(0., top as f32, 60., height, 0., 0., 0., 0., behind, 0., 0);
        }
        loom_text_begin();
        loom_text_span(c"Words".into(), c".SystemUIFont".into(), 14., 400., 0, 0x102030ff, 0., 0.);
        loom_text_line(0, 5, false, 0, 0);
        let words = loom_text_end();
        assert!(words != 0 && loom_fade_begin());
        loom_quad(6.25, 6.5, 44., 44., 9., 9., 9., 9., 0xf0c040ff, 1.5, 0x903010ff);
        loom_quad(30., 24., 26., 26., 13., 13., 13., 13., 0x2060e080, 0., 0);
        loom_text_paint(words, 0, 8., 28., 1., 1., false, 0);
        loom_text_paint(words, 0, 8., 56., 1., 1., false, 0);
        assert!(loom_fade_end(opacity));
        let is_grouped = STAGE.with_borrow(|s| s.frame.items.iter().any(|item| matches!(item.shape, Shape::Group(..))));
        assert_eq!(is_grouped, !is_whole);
    }

    #[test]
    fn a_fade_over_a_plain_color_looks_the_same_without_a_group() {
        for behind in [0xffffffff, 0x000000ff, 0x1c5a9eff] {
            for opacity in [0.03, 0.35, 0.7, 0.98] {
                let [plain, grouped] = [true, false].map(|is_whole| {
                    LOOK.set((is_whole, behind, opacity));
                    shot("fade", 60., faded_words)
                });
                let most = plain.pixels().zip(grouped.pixels()).flat_map(|(a, b)| a.0.into_iter().zip(b.0)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
                assert!(most <= 1, "{behind:08x} {opacity} {most}");
                assert!(plain.pixels().any(|pixel| pixel != plain.get_pixel(0, 0)));
            }
        }
    }

    #[test]
    fn a_cross_fade_is_the_mix_of_both_pictures() {
        fn crossed() {
            assert!(loom_fade_begin());
            quad(4., 4., 32., 0xff0000ff);
            quad(4., 4., 8., 0x00ff0080);
            assert!(loom_fade_begin());
            quad(20., 4., 32., 0xffffffff);
            assert!(loom_cross_end(0.25));
        }
        fn on_one_ground() {
            quad(0., 0., 60., 0x204060ff);
            crossed();
        }
        fn on_two_grounds() {
            quad(0., 0., 60., 0x204060ff);
            quad(0., 0., 30., 0x204060ff);
            crossed();
        }
        fn without_effects() {
            crate::desktop::glass::set_window_effects(false);
            on_one_ground();
        }
        for (name, draw) in [("one-ground", on_one_ground as fn()), ("two-grounds", on_two_grounds), ("software", without_effects)] {
            let shot = shot(name, 60., draw);
            for (x, y, color) in [(56., 30., 0x204060), (8., 8., 0x687018), (14., 14., 0xc71018), (28., 14., 0xff4040), (44., 14., 0x587088)] {
                near(&shot, x, y, color, 2).unwrap();
            }
        }
    }

    fn clipped_fade(edge: f32) {
        quad(0., 0., 60., 0x1c5a9eff);
        loom_clip_push(edge, edge, 30., 30.);
        assert!(loom_fade_begin());
        quad(5., 5., 50., 0xff2020ff);
        quad(9., 9., 20., 0x20ff20ff);
        assert!(loom_fade_end(0.004));
        loom_clip_pop();
    }

    #[test]
    fn a_fade_covers_a_clip_that_ends_between_two_pixels() {
        fn turned() {
            quad(0., 0., 60., 0x1c5a9eff);
            assert!(loom_turn_begin());
            clipped_fade(11.3);
            assert!(loom_turn_end(0., 1., -1., 0., 60., 0., 1.));
        }
        let scenes: [(f32, fn()); 5] = [(1., || clipped_fade(10.5)), (1.25, || clipped_fade(11.)), (1.5, || clipped_fade(11.)), (2., || clipped_fade(10.75)), (2., turned)];
        for (index, (scale, draw)) in scenes.into_iter().enumerate() {
            let shot = shot_at("clipped", 60., scale, draw);
            let page = image::Rgba([0x1c, 0x5a, 0x9e, 0xff]);
            let most = shot.pixels().flat_map(|pixel| pixel.0.into_iter().zip(page.0)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            assert!(most <= 2, "{index} {most}");
        }
    }

    const SHEET: [f32; 4] = [10., 20., 130., 120.];

    fn leaf(points: [(f32, f32); 3], color: u32) {
        loom_path_begin();
        loom_path_move(points[0].0, points[0].1);
        for (x, y) in &points[1..] {
            loom_path_line(*x, *y);
        }
        loom_path_close();
        loom_path_fill(color, false);
    }

    fn below() {
        for i in 0..8 {
            quad(i as f32 * 19., i as f32 * 19., 40., [0xffcc00ff, 0x2090e0ff, 0xffffffff][i % 3]);
        }
    }

    fn sheet(radii: [f32; 4]) {
        let ([x, y, w, h], [a, b, c, d]) = (SHEET, radii);
        loom_quad(x, y, w, h, a, b, c, d, 0xf0f0f0ff, 0., 0);
        leaf([(x, y), (x + w, y), (x, y + h)], 0xd03060c0);
        leaf([(x + w, y + h), (x + 40., y + h), (x + w, y + 30.)], 0x30a06080);
        assert!(loom_fade_begin());
        quad(x + 20., y + 40., 40., 0x00a0ffff);
        quad(x - 5., y + 50., 40., 0xff8000ff);
        assert!(loom_fade_end(0.5));
        loom_quad(x + w - 30., y, 30., h, 0., 0., 0., 0., 0x00000040, 1., 0x000000ff);
    }

    fn in_rows(radii: [f32; 4], smooth: bool) {
        let ([x, y, w, h], [a, b, c, d]) = (SHEET, radii);
        below();
        loom_clip_push(x, y, w, h);
        loom_round_begin();
        sheet(radii);
        loom_round_end(x, y, w, h, a, b, c, d, smooth);
        loom_clip_pop();
        quad(70., 5., 30., 0x8000ff80);
    }

    fn at_once(radii: [f32; 4], smooth: bool) {
        let ([x, y, w, h], [a, b, c, d]) = (SHEET, radii);
        below();
        assert!(loom_group_begin(x, y, w, h, false));
        sheet(radii);
        loom_group_next();
        loom_smooth_corners(smooth);
        loom_quad(x, y, w, h, a, b, c, d, 0x000000ff, 0., 0);
        loom_group_end(0, 1.);
        quad(70., 5., 30., 0x8000ff80);
    }

    #[test]
    fn a_mask_with_continuous_corners_has_the_outline_of_such_a_view() {
        fn view(w: f32, h: f32, radius: f32) {
            quad(0., 0., 80., 0xffffffff);
            loom_smooth_corners(true);
            loom_quad(10., 10., w, h, radius, radius, radius, radius, 0x000000ff, 0., 0);
        }
        fn mask(w: f32, h: f32, radius: f32, smooth: bool) {
            quad(0., 0., 80., 0xffffffff);
            loom_reveal_begin();
            quad(0., 0., 80., 0x000000ff);
            loom_smooth_corners(smooth);
            assert!(loom_reveal_end(w, h, radius, false, 1., 0., 0., 1., 10., 10.));
        }
        let shots = [
            (shot("smooth", 80., || view(60., 60., 16.)), shot("masked", 80., || mask(60., 60., 16., true)), shot("round", 80., || mask(60., 60., 16., false))),
            (shot("smooth-low", 80., || view(60., 40., 16.)), shot("masked-low", 80., || mask(60., 40., 16., true)), shot("round-low", 80., || mask(60., 40., 16., false))),
            (shot("smooth-tight", 80., || view(60., 50., 20.)), shot("masked-tight", 80., || mask(60., 50., 20., true)), shot("round-tight", 80., || mask(60., 50., 20., false))),
        ];
        for (view, mask, round) in shots {
            let far = |other: &image::RgbaImage| view.pixels().zip(other.pixels()).map(|(a, b)| a.0[0].abs_diff(b.0[0])).max().unwrap();
            assert!(far(&mask) < 60 && far(&round) > 90, "{} {}", far(&mask), far(&round));
        }
    }

    #[test]
    fn rows_of_corners_are_cut_like_the_whole_view() {
        let pairs: [(fn(), fn()); 4] = [
            (|| in_rows([24.; 4], false), || at_once([24.; 4], false)),
            (|| in_rows([30., 12., 0., 0.], false), || at_once([30., 12., 0., 0.], false)),
            (|| in_rows([0., 0., 9.5, 21.25], false), || at_once([0., 0., 9.5, 21.25], false)),
            (|| in_rows([22., 0., 14., 0.], true), || at_once([22., 0., 14., 0.], true)),
        ];
        for (index, (rows, whole)) in pairs.into_iter().enumerate() {
            let (rows, whole) = (shot("rows", 150., rows), shot("whole", 150., whole));
            let different = rows.enumerate_pixels().zip(whole.pixels()).filter(|((.., a), b)| a != b).map(|((x, y, a), b)| (x, y, a.0, b.0));
            assert_eq!(different.take(3).collect::<Vec<_>>(), [], "{index}");
        }
    }

    #[test]
    fn adjacent_mixes_keep_their_own_backdrops_and_clips() {
        fn draw() {
            quad(0., 0., 60., 0x0000ffff);
            for (x, linear) in [(5., false), (35., true)] {
                assert!(loom_fade_begin());
                loom_clip_push(x, 10., 20., 30.);
                quad(x, 10., 30., 0x3366ccff);
                loom_blend(1, linear);
                quad(x + 5., 15., 25., 0x808080ff);
                loom_clip_pop();
                assert!(loom_mix_end(17, false, 1.));
            }
        }
        for scale in [1., 1.5, 2.] {
            let mixed = shot_at("adjacent", 60., scale, draw);
            let at = |x| mixed.get_pixel((x * scale) as u32, (20. * scale) as u32).0;
            for (x, expected) in [(7., [51, 102, 255, 255]), (17., [26, 51, 255, 255]), (30., [0, 0, 255, 255]), (47., [20, 47, 255, 255]), (57., [0, 0, 255, 255])] {
                assert!(at(x).into_iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1), "{scale} {x} {:?}", at(x));
            }
        }
    }

    #[test]
    fn a_faded_blend_reads_only_its_group_even_over_a_plain_color() {
        fn fade(grouped: bool) {
            quad(0., 0., 60., 0x0000ffff);
            assert!(loom_fade_begin());
            quad(5., 5., 25., 0xffff00ff);
            if grouped {
                assert!(loom_fade_begin());
                quad(15., 15., 35., 0xff000080);
                assert!(loom_mix_end(1, false, 1.));
            } else {
                loom_blend(1, false);
                quad(15., 15., 35., 0xff000080);
            }
            assert!(loom_fade_end(0.5));
        }
        for draw in [(|| fade(false)) as fn(), || fade(true)] {
            let faded = shot("isolated", 60., draw);
            near(&faded, 10., 10., 0x808080, 1).unwrap();
            near(&faded, 20., 20., 0x804080, 1).unwrap();
            near(&faded, 40., 40., 0x4000bf, 1).unwrap();
        }
    }

    #[test]
    fn glass_ends_at_the_curve_of_a_round_clip() {
        let shot = shot("round-glass", 60., || {
            loom_quad(0., 0., 30., 60., 0., 0., 0., 0., 0xff0000ff, 0., 0);
            loom_quad(30., 0., 30., 60., 0., 0., 0., 0., 0x0000ffff, 0., 0);
            loom_clip_push(4., 4., 50., 50.);
            loom_round_begin();
            assert!(loom_glass(crate::glass::tests::shift_program(120, 60.).as_slice().into()));
            loom_round_end(4., 4., 50., 50., 20., 0., 0., 0., false);
            loom_clip_pop();
        });
        for (x, y, color) in [(2., 30., 0xff0000), (5., 5., 0xff0000), (8., 8., 0xff0000), (12., 12., 0x0000ff), (5., 30., 0x0000ff), (5., 53., 0x0000ff), (5., 56., 0xff0000)] {
            near(&shot, x, y, color, 1).unwrap();
        }
    }

    #[test]
    fn a_view_is_mixed_like_a_box() {
        fn base() {
            quad(0., 0., 60., 0xffcc00ff);
        }
        let boxed = shot("mixed-box", 60., || {
            base();
            loom_blend(1, true);
            quad(10., 10., 40., 0x00a0ff80);
        });
        let whole = shot("mixed-view", 60., || {
            base();
            assert!(loom_fade_begin());
            quad(10., 10., 40., 0xff0000ff);
            quad(10., 10., 40., 0x00a0ffff);
            assert!(loom_mix_end(1, true, 128. / 255.));
        });
        let most = boxed.pixels().zip(whole.pixels()).flat_map(|(a, b)| a.0.into_iter().zip(b.0)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
        assert!(most <= 3, "{most}");
        near(&whole, 5., 5., 0xffcc00, 1).unwrap();
    }

    #[test]
    fn a_faded_view_hides_what_its_parts_cover_under_a_round_clip() {
        let shot = shot("layers", 60., || {
            quad(0., 0., 60., 0xffffffff);
            loom_round_begin();
            assert!(loom_fade_begin());
            quad(10., 10., 30., 0xff0000ff);
            loom_path_begin();
            loom_path_move(20., 20.);
            for (x, y) in [(50., 20.), (50., 50.), (20., 50.)] {
                loom_path_line(x, y);
            }
            loom_path_close();
            loom_path_fill(0x0000ffff, false);
            assert!(loom_fade_end(0.5));
            loom_quad(0., 0., 5., 5., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
            loom_round_end(10., 10., 40., 40., 0., 0., 20., 0., false);
        });
        for (x, y, color) in [(12., 12., 0xff8080), (30., 30., 0x8080ff), (48., 30., 0x8080ff), (49., 49., 0xffffff), (5., 30., 0xffffff), (2., 2., 0x00ff00)] {
            near(&shot, x, y, color, 2).unwrap();
        }
    }
}
