use super::super::{
    Contours, Frame as Recorded, LoomPathPlace, Outline, PathStyleKey, Step, loom_path_begin, loom_path_trace, outline, path_key, replay,
};
use super::{
    Batch, Error, Frame, Input, Item, RuntimeFrame, Scene, Shape, runtime_batch, scene_batch::Sweep, soft, stage,
};
use loom_render::{drawing, geometry::{Affine, Edges}, motion::element_transition::Pose, turns::even};
use std::{ops::Range, rc::Rc};

#[derive(Clone)]
pub(super) struct Lens {
    pub style: drawing::GlassStyle,
    pub tint: Option<drawing::Rgba>,
    pub frame: Frame,
    pub radius: f64,
    pub stretch: [f64; 2],
    pub viewport: Frame,
    pub scale: f64,
    pub zoom: f64,
    pub active: bool,
    pub alpha: f64,
    pub path: Option<std::sync::Arc<str>>,
    pub union: Option<Rc<Union>>,
    pub press: Option<loom_render::scene_lens::PressState>,
}

pub(super) struct Union {
    pub start: usize,
    pub spacing: f64,
    pub style: drawing::GlassStyle,
    pub panes: Vec<Pane>,
}

pub(super) struct Pane {
    pub commands: Range<usize>,
    pub frame: Frame,
    pub radius: f64,
    pub stretch: [f64; 2],
    pub path: Option<std::sync::Arc<str>>,
}

impl Union {
    fn leaves_with(&self, scene: &drawing::Scene, source: &drawing::ExitSource) -> bool {
        let is_whole = |range: &Range<usize>| {
            let is_held = range.contains(&self.start);
            self.panes.iter().all(|pane| (range.start < pane.commands.end && pane.commands.start < range.end) == is_held)
        };
        let mut ranges = source.scales.iter().map(|(range, _)| range)
            .chain(source.fades.iter().map(|(range, _)| range))
            .chain(scene.exits.fades.iter().map(|(range, _)| range).filter(|range| source.start <= range.start && range.end <= source.end))
            .chain(source.colors.iter().map(|(range, _)| range))
            .chain(source.matched.iter().map(|(range, _)| range));
        source.start <= self.start
            && self.panes.iter().all(|pane| pane.commands.end <= source.end)
            && ranges.all(|range| is_whole(range))
    }

    fn slides(&self, scene: &drawing::Scene, source: &drawing::ExitSource) -> Vec<Option<Slide>> {
        let motion = &scene.exits.slides;
        let slide = |pane: &Pane| {
            let part = pane.commands.clone().find_map(|at| motion.find(source.slides.clone(), at))?;
            Some(Slide { motion: motion.clone(), part, since: scene.exits.time, grows: false, stays: false })
        };
        self.panes.iter().map(slide).collect()
    }
}

struct Kept {
    at: usize,
    lens: Rc<Lens>,
    slides: Vec<Option<Slide>>,
}

fn lenses(batch: &Batch<'_>, base: usize, scene: &drawing::Scene, source: &drawing::ExitSource, items: Range<usize>) -> Vec<Kept> {
    let leaves = |lens: &Lens| lens.union.as_ref().is_none_or(|union| union.leaves_with(scene, source));
    stage(|s| {
        let shown = s.frame.items.get(items.clone()).unwrap_or_default();
        items.clone().zip(shown).filter_map(|(at, item)| {
            let Shape::Glass(glass) = &item.shape else { return None };
            let (_, lens) = batch.lenses[base..].iter().find(|(effect, lens)| Rc::ptr_eq(effect, &glass.effect) && leaves(lens))?;
            let slides = lens.union.as_ref().map_or_else(Vec::new, |union| union.slides(scene, source));
            Some(Kept { at, lens: lens.clone(), slides })
        }).collect()
    })
}

fn joined<'a>(all: impl IntoIterator<Item = &'a Joined>, scene: &drawing::Scene, source: &drawing::ExitSource) -> Vec<Rc<Lens>> {
    let leaves_alone = |(at, _, union): &&Joined| {
        (source.start..source.end).contains(at) && !union.as_ref().is_some_and(|union| union.leaves_with(scene, source))
    };
    all.into_iter().filter(leaves_alone).map(|(_, lens, _)| lens.clone()).collect()
}

pub(super) type Joined = (usize, Rc<Lens>, Option<Rc<Union>>);

impl Lens {
    pub(super) fn program(&self, factor: f64) -> Option<Vec<u8>> {
        self.program_at(factor, 1., |_| [0.; 2])
    }

    fn program_at(&self, factor: f64, scale: f64, by: impl Fn(usize) -> [f64; 2]) -> Option<Vec<u8>> {
        let zoom = self.zoom * scale;
        let zoom = if (zoom - 1.).abs() < 1e-6 { 1. } else { zoom };
        if !zoom.is_finite() || zoom <= 1e-3 {
            return None;
        }
        let place = |frame: Frame, [x, y]: [f64; 2]| Frame {
            x: (frame.x * self.zoom * scale + x) / zoom,
            y: (frame.y * self.zoom * scale + y) / zoom,
            ..frame
        };
        if let Some(union) = self.union.as_ref().filter(|union| union.panes.len() > 1) {
            let panels: Vec<_> = union.panes.iter().enumerate()
                .map(|(index, pane)| loom_render::scene_lens::Panel { frame: place(pane.frame, by(index)), radius: pane.radius, stretch: pane.stretch, path: pane.path.as_deref() })
                .collect();
            return loom_render::scene_lens::group_program(
                self.style.shared(union.style), self.tint, &panels, union.spacing, self.viewport, self.scale, zoom, self.active, self.alpha * factor,
            );
        }
        loom_render::scene_lens::pressed_program(
            self.style,
            self.tint,
            place(self.frame, by(0)),
            self.radius,
            self.stretch,
            self.viewport,
            self.scale,
            zoom,
            self.active,
            self.alpha * factor,
            self.path.as_deref(),
            self.press,
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct Wave {
    pub id: u64,
    pub layer: usize,
    pub offset: [f64; 2],
    pub t: loom_render::geometry::Affine,
    pub key: u64,
}

impl Wave {
    fn outline(&self, scene: &drawing::Scene, path: u32) -> Option<Outline> {
        let trace = super::scene_batch::build_trace(scene.outline(path)?, self.offset)?;
        let t = self.t;
        loom_path_begin();
        let place = LoomPathPlace { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty };
        loom_path_trace(trace.verbs.as_slice().into(), trace.points.as_slice().into(), place);
        stage(|s| outline(s, PathStyleKey::Fill(false)))
    }
}

#[derive(Clone)]
pub(super) struct Arrival {
    pub rounds: Vec<super::layer::Round>,
    pub motion: loom_render::motion::element_transition::Moving,
    pub record: Rc<Recorded>,
    pub alpha: f64,
    pub sheets: usize,
}

impl Arrival {
    fn replay(&self, s: &mut super::Stage, time: f64, opacity: f64, scale: f64, by: [f64; 2]) -> Result<(), Error> {
        let frame = &mut s.frame;
        let start = frame.items.len();
        use crate::desktop::group::Group;
        let alpha = self.motion.pose(time).opacity * self.alpha * opacity;
        if alpha <= 0.001 {
            return Ok(());
        }
        let place = |v: f32, axis: usize| (f64::from(v) * scale + by[axis]) as f32;
        let items = &self.record.items;
        let grouped = matches!(items.last().map(|i| &i.shape), Some(Shape::Group(Group::Over(_), _)));
        for (i, item) in items.iter().enumerate() {
            let mut shape = copy_shape(&item.shape, &self.record, frame, 0, Default::default(), 1.)?;
            if !grouped {
                adjust_opacity(&mut shape, &mut frame.stops, alpha);
            } else if i + 1 == items.len() && let Shape::Group(Group::Over(a), _) = &mut shape {
                *a = alpha as f32;
            }
            stretch(&mut shape, scale, place);
            frame.items.push(Item { shape, clip: stretched(&item.clip, scale, place), curve: item.curve });
        }
        for mut round in self.rounds.iter().copied() {
            round.clip = stretched(&round.clip, scale, place);
            round.radii *= scale as f32;
            round.apply(s, start);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Whole {
    pub items: Range<usize>,
    pub quad: super::Quad,
    pub opacity: f64,
    pub depth: usize,
    pub round: Option<loom_render::clip::RoundedRect>,
    pub clips: (usize, Option<gpui::Bounds<gpui::Pixels>>),
    pub opened: Option<Rc<Opened>>,
    pub look: u64,
    pub ramp: Option<Rc<Ramp>>,
    pub inner: Option<gpui::Bounds<gpui::Pixels>>,
}

pub(super) struct Opened {
    pub level: usize,
    pub area: gpui::Bounds<gpui::Pixels>,
    pub outer: Option<Rc<Opened>>,
}

pub(super) type Ramp = (f32, Vec<(f32, gpui::Hsla)>);

pub(super) fn places(items: &[Item]) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    for item in items {
        let Shape::Quad(bounds, _, fill, ..) = &item.shape else { return None };
        std::mem::discriminant(fill).hash(&mut hash);
        for bounds in [bounds, &item.clip] {
            sides(bounds).map(f32::to_bits).hash(&mut hash);
        }
    }
    (!items.is_empty()).then(|| hash.finish())
}

pub(super) fn look(items: &[Item]) -> Option<u64> {
    use super::super::Fill;
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    for item in items {
        let Shape::Quad(bounds, radii, Fill::Solid(fill), edges, border) = &item.shape else { return None };
        for bounds in [bounds, &item.clip] {
            [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(|v| f32::from(v).to_bits()).hash(&mut hash);
        }
        [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left, edges.left].map(|v| f32::from(v).to_bits()).hash(&mut hash);
        [fill, border].map(|color| [color.h, color.s, color.l, color.a].map(f32::to_bits)).hash(&mut hash);
    }
    (!items.is_empty()).then(|| hash.finish())
}

fn wholes(batch: &Batch<'_>, held: Range<usize>, sweeps: &[(Range<usize>, Rc<Sweep>)], items: Range<usize>) -> Vec<Whole> {
    let round = batch.innermost();
    let mut wholes: Vec<_> = stage(|s| {
        let clips = (s.clips.len(), s.clips.last().copied());
        let is_drawn = |whole: &&Whole| {
            whole.depth == batch.depth && whole.round == round && items.start <= whole.items.start && whole.items.end <= items.end
                && sweeps.iter().all(|(swept, _)| whole.items.end <= swept.start || swept.end <= whole.items.start)
                && s.frame.items.get(whole.items.clone()).and_then(look) == Some(whole.look)
        };
        batch.wholes.get(held).unwrap_or_default().iter().rev().filter(is_drawn).filter_map(|whole| {
            let mut inner = None;
            if whole.clips != clips {
                let mut opened = whole.opened.as_ref();
                for level in (clips.0 + 1..=whole.clips.0).rev() {
                    let clip = opened.filter(|clip| clip.level == level)?;
                    inner = Some(inner.map_or(clip.area, |inner: gpui::Bounds<_>| inner.intersect(&clip.area)));
                    opened = clip.outer.as_ref();
                }
                inner?;
            }
            let [x, y, width, height] = super::placement(whole.quad.shape.frame);
            let bounds = super::rect(x, y, width, height);
            let inner = inner.filter(|clip| clip.intersect(&bounds) != bounds);
            Some(Whole { inner, ..whole.clone() })
        }).collect()
    });
    wholes.sort_by_key(|whole| whole.items.start);
    wholes.dedup_by_key(|whole| whole.items.start);
    wholes
}

fn exacts(batch: &Batch<'_>, held: Range<usize>) -> Vec<(Range<usize>, Frame)> {
    batch.wholes.get(held).unwrap_or_default().iter().filter(|whole| whole.round.is_some() && whole.ramp.is_none()).map(|whole| (whole.items.clone(), whole.quad.shape.frame)).collect()
}

fn gradient_start(held: usize, extra: usize) -> Result<u32, Error> {
    if held.saturating_add(extra) > 1 << 20 {
        return Err(Error::Limit);
    }
    Ok(held as u32)
}

fn recut(batch: &mut Batch<'_>, s: &mut super::Stage, item: &Item, around: &[super::layer::Round], is_apart: bool) -> Result<bool, Error> {
    let is_reached = matches!(&item.shape, Shape::Quad(bounds, ..) if around.iter().any(|round| round.reaches(&bounds.intersect(&item.clip))));
    if is_reached { cut_anew(batch, s, item, around, is_apart) } else { Ok(false) }
}

fn cut_anew(batch: &mut Batch<'_>, s: &mut super::Stage, item: &Item, around: &[super::layer::Round], is_apart: bool) -> Result<bool, Error> {
    use super::super::Fill;
    let Shape::Quad(bounds, radii, fill, edges, border) = &item.shape else { return Ok(false) };
    if matches!(fill, Fill::FadeSheet { .. }) {
        return Ok(false);
    }
    let scale = f64::from(s.scale);
    let boxed = |bounds: &gpui::Bounds<gpui::Pixels>, radii: &gpui::Corners<gpui::Pixels>, curve: gpui::CornerCurve| super::BoxShape {
        frame: Frame { x: f32::from(bounds.origin.x).into(), y: f32::from(bounds.origin.y).into(), width: f32::from(bounds.size.width).into(), height: f32::from(bounds.size.height).into() },
        radii: [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left].map(f32::from),
        smooth: curve == gpui::CornerCurve::Continuous,
    };
    const INSIDE: u32 = 0xffffffff;
    const LINE: u32 = 0x000000ff;
    let quad = super::Quad { shape: boxed(bounds, radii, item.curve), color: INSIDE, border: edges.top.into(), border_color: LINE, gradient: None };
    let whole = loom_render::clip::RoundedRect::pixels(quad.shape, scale).rect;
    let (clips, depth, start) = (batch.clips, batch.depth, s.frame.items.len());
    let base = if is_apart { 0 } else { depth };
    if base + around.len() > clips.len() {
        return Err(Error::Limit);
    }
    batch.depth = base;
    for round in around {
        batch.clips[batch.depth] = loom_render::clip::RoundedRect::pixels(boxed(&round.clip, &round.radii, round.curve), scale);
        batch.depth += 1;
    }
    s.clips.push(item.clip);
    let drawn = batch.quad(s, quad, 1.);
    s.clips.pop();
    (batch.clips, batch.depth) = (clips, depth);
    drawn?;
    let frame = &mut s.frame;
    for piece in &mut frame.items[start..] {
        let Shape::Quad(place, radii, old, _, old_line) = &mut piece.shape else { continue };
        *old_line = *border;
        *old = match (&*old, fill) {
            (Fill::Solid(old), _) if u32::from(gpui::Rgba::from(*old)) == LINE => Fill::Solid(*border),
            (_, &Fill::Gradient { angle, start, len }) => {
                let place = loom_render::clip::RoundedRect::pixels(boxed(place, radii, item.curve), scale).rect;
                let [from, size] = whole.rebase(place, angle.into());
                let first = gradient_start(frame.stops.len(), usize::from(len))?;
                let stops = start as usize..start as usize + usize::from(len);
                if stops.end > frame.stops.len() {
                    return Err(Error::Index);
                }
                for at in stops {
                    let (stop, color) = frame.stops[at];
                    frame.stops.push(((from + f64::from(stop) * size) as f32, color));
                }
                Fill::Gradient { angle, start: first, len }
            }
            _ => *fill,
        };
    }
    Ok(true)
}

impl Whole {
    fn is_drawn(&self, s: &super::Stage) -> bool {
        let items = s.frame.items.get(self.items.clone());
        items.and_then(if self.ramp.is_some() { places } else { look }) == Some(self.look)
    }

    fn shape(&self, batch: &mut Batch<'_>, s: &mut super::Stage) -> Result<(Shape, gpui::CornerCurve), Error> {
        let depth = std::mem::replace(&mut batch.depth, 0);
        let start = s.frame.items.len();
        s.clips.push(gpui::Bounds::from_corners(gpui::point(gpui::px(-1e6), gpui::px(-1e6)), gpui::point(gpui::px(1e6), gpui::px(1e6))));
        let drawn = batch.quad(s, super::Quad { gradient: None, color: if self.ramp.is_some() { 0xff } else { self.quad.color }, ..self.quad }, self.opacity);
        s.clips.pop();
        batch.depth = depth;
        drawn?;
        let (mut shape, curve) = s.frame.items.drain(start..).next_back().map(|item| (item.shape, item.curve)).ok_or(Error::Limit)?;
        if let Some(ramp) = &self.ramp && let Shape::Quad(_, _, fill, ..) = &mut shape {
            let (angle, stops) = &**ramp;
            let start = gradient_start(s.frame.stops.len(), stops.len())?;
            let len = u16::try_from(stops.len()).map_err(|_| Error::Limit)?;
            *fill = super::super::Fill::Gradient { angle: *angle, start, len };
            s.frame.stops.extend_from_slice(stops);
        }
        Ok((shape, curve))
    }

    fn placed(&self, scale: f64, [x, y]: [f64; 2]) -> super::Quad {
        let mut quad = self.quad;
        let frame = quad.shape.frame;
        quad.shape.frame = Frame {
            x: frame.x * scale + x,
            y: frame.y * scale + y,
            width: frame.width * scale,
            height: frame.height * scale,
        };
        quad.shape.radii = quad.shape.radii.map(|radius| radius * scale as f32);
        quad.border *= scale as f32;
        quad
    }
}

struct Blurred {
    sigma: f32,
    clip: gpui::Bounds<gpui::Pixels>,
    bounds: gpui::Bounds<gpui::Pixels>,
    radii: gpui::Corners<gpui::Pixels>,
    opacity: f32,
    image: gpui::ImageId,
    place: gpui::Bounds<gpui::Pixels>,
}

#[derive(Clone)]
pub(super) struct Hosted {
    element: u64,
    place: gpui::Bounds<gpui::Pixels>,
    image: gpui::ImageId,
    blur: Option<Rc<Blurred>>,
}

impl Hosted {
    pub(super) fn drawn(element: u64, at: usize) -> Option<Self> {
        stage(|s| match s.frame.items.get(at..)? {
            [Item { shape: Shape::Image(draw), .. }] => Some(Self { element, place: draw.image, image: draw.data.id, blur: None }),
            _ => None,
        })
    }

    fn shows(&self, draw: &super::media::Draw) -> bool {
        match &self.blur {
            Some(blur) => blur.place == draw.image && blur.image == draw.data.id,
            None => self.place == draw.image && self.image == draw.data.id,
        }
    }
}

pub(super) struct HeldBlur {
    at: usize,
    command: usize,
    sigma: f32,
    clip: gpui::Bounds<gpui::Pixels>,
    picture: Option<(gpui::ImageId, Recorded)>,
    parts: Vec<(Range<usize>, usize)>,
    wholes: Vec<Whole>,
    cuts: Vec<Cut>,
}

struct Softened {
    at: usize,
    blur: Rc<HeldBlur>,
    slide: Option<Slide>,
    parts: Vec<(Range<usize>, Slide)>,
    cuts: Vec<Option<Slide>>,
}

struct Moved {
    slid: drawing::Slid,
    parts: Vec<(Range<usize>, drawing::Slid)>,
    cuts: Vec<Option<drawing::Slid>>,
}

impl Softened {
    fn change(&self, time: f64, space: Affine) -> f32 {
        self.slide.as_ref().map_or(0., |slide| slide.at(time, space).blur as f32)
    }

    fn moved(&self, time: f64, space: Affine) -> Option<Moved> {
        self.blur.picture.as_ref().filter(|_| !self.parts.is_empty())?;
        let even = |slide: &Slide| {
            let slid = slide.at(time, space);
            (slid.turn.is_none() || zoomed(slid).is_some()).then_some(slid)
        };
        Some(Moved {
            slid: self.slide.as_ref().map_or(Some(Default::default()), even)?,
            parts: self.parts.iter().map(|(items, slide)| Some((items.clone(), even(slide)?))).collect::<Option<_>>()?,
            cuts: self.cuts.iter().map(|slide| slide.as_ref().map_or(Some(None), |slide| even(slide).map(Some))).collect::<Option<_>>()?,
        })
    }
}

impl HeldBlur {
    fn shows(&self, shape: &Shape) -> bool {
        match (shape, &self.picture) {
            (Shape::Image(draw), Some((image, _))) => draw.data.id == *image,
            (Shape::Group(crate::desktop::group::Group::Blur(sigma), _), None) => *sigma == self.sigma,
            _ => false,
        }
    }

    fn redraw(&self, s: &mut super::Stage, image: &mut super::media::Draw, change: f32) {
        let Some((_, content)) = &self.picture else { return };
        let (start, stops) = (s.frame.items.len(), s.frame.stops.len());
        for item in &content.items {
            let Ok(shape) = copy_shape(&item.shape, content, &mut s.frame, 0, Default::default(), 1.) else {
                super::swap_groups::cut(s, start);
                s.frame.stops.truncate(stops);
                return;
            };
            if let Shape::Path(outline, _) = &shape {
                s.layers.record(true, s.frame.items.len(), &outline.contours);
            }
            s.frame.items.push(Item { clip: item.clip, shape, curve: item.curve });
        }
        reblur(s, start, image, self.sigma, change);
        s.frame.stops.truncate(stops);
    }

    fn redraw_moved(&self, batch: &mut Batch<'_>, s: &mut super::Stage, image: &mut super::media::Draw, change: f32, moved: &Moved, clip: gpui::Bounds<gpui::Pixels>, around: &[super::layer::Round]) -> Result<bool, Error> {
        let Some((_, content)) = &self.picture else { return Ok(false) };
        let (start, stops, held) = (s.frame.items.len(), s.frame.stops.len(), batch.wholes.len());
        let [was, now] = [sides(&self.clip), sides(&clip)];
        let scale = f64::from(s.scale);
        let corners = self.cuts.iter().zip(&moved.cuts).filter_map(|(cut, slid)| cut.corners(&cut.items, *slid, scale, HERE));
        let mut inner: Vec<_> = corners.map(|corners| (corners.round(None, 1., [0.; 2]), corners, None)).collect();
        for (at, item) in content.items.iter().enumerate() {
            for (round, corners, begun) in inner.iter_mut().rev().filter(|(_, corners, _)| corners.is_open) {
                if corners.items.end <= at && let Some(begun) = begun.take() {
                    round.bake(s, begun);
                }
            }
            for (_, corners, begun) in &mut inner {
                if corners.items.start == at {
                    *begun = Some(s.frame.items.len());
                }
            }
            if inner.iter().any(|(_, corners, _)| corners.closes_with(at)) {
                continue;
            }
            let held_by = inner.iter().rev().find_map(|(_, corners, _)| corners.clip(at)).unwrap_or(item.clip);
            let inner = inner.iter().filter(|(_, corners, _)| corners.items.contains(&at)).map(|(round, ..)| *round);
            let rounds: Vec<_> = around.iter().copied().chain(inner).collect();
            let whole = self.wholes.get(self.wholes.partition_point(|whole| whole.items.end <= at))
                .filter(|whole| whole.items.contains(&at) && (whole.depth..=batch.clips.len()).contains(&rounds.len()));
            if whole.is_some_and(|whole| whole.items.start != at) {
                continue;
            }
            let copied = match whole {
                Some(whole) => whole.shape(batch, s),
                None => copy_shape(&item.shape, content, &mut s.frame, 0, Default::default(), 1.).map(|shape| (shape, item.curve)),
            };
            let Ok((mut shape, curve)) = copied else {
                super::swap_groups::cut(s, start);
                s.frame.stops.truncate(stops);
                batch.wholes.truncate(held);
                return Ok(false);
            };
            let own = moved.parts.iter().find(|(items, _)| items.contains(&at)).map(|(_, slid)| *slid);
            let kept = sides(&whole.and_then(|whole| whole.clips.1).unwrap_or(held_by));
            let clip = self.moved_clip(at, kept, (was, now), own.unwrap_or_default(), &moved.cuts, scale);
            if let Some(own) = own {
                slide(&mut shape, own, clip);
                if own.turn.is_some() && let Shape::Text(_, _, _, _, scale, zooms, ..) = &mut shape {
                    *zooms = s.zooms(*scale);
                }
            }
            if let Shape::Path(outline, _) = &shape {
                s.layers.record(true, s.frame.items.len(), &outline.contours);
            }
            let item = Item { clip, shape, curve };
            if whole.is_none() || !cut_anew(batch, s, &item, &rounds, true)? {
                s.frame.items.push(item);
            }
        }
        batch.wholes.truncate(held);
        for (round, corners, begun) in inner.into_iter().rev() {
            if corners.is_open && let Some(begun) = begun {
                round.bake(s, begun);
            }
        }
        let is_blank = s.frame.items[start..].iter().all(|item| super::layer::drawn(item).is_some_and(|drawn| drawn.is_empty()));
        let sigma = (self.sigma + change) * zoomed(moved.slid).map_or(1., |(factor, _)| factor as f32);
        let drawn = soft::blur_items(s, start, sigma, &mut image.data);
        s.frame.stops.truncate(stops);
        if drawn.is_none() && !is_blank {
            return Ok(false);
        }
        image.image = drawn.map_or_else(Default::default, |(sigma, bounds)| bounds.dilate(gpui::px(crate::desktop::blur::REACH * sigma)));
        image.bounds = image.image;
        Ok(true)
    }

    fn moved_clip(&self, index: usize, kept: [f32; 4], (was, now): ([f32; 4], [f32; 4]), own: drawing::Slid, cuts: &[Option<drawing::Slid>], scale: f64) -> gpui::Bounds<gpui::Pixels> {
        let is_near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let held: Vec<_> = self.cuts.iter().zip(cuts).filter(|(cut, _)| cut.items.contains(&index) && cut.holds(kept, scale)).collect();
        let stood: Vec<_> = held.iter().map(|(cut, _)| cut.sides(Default::default(), scale)).collect();
        let stands: Vec<_> = held.iter().map(|(cut, slid)| cut.sides(slid.unwrap_or_default(), scale)).collect();
        let [left, top, right, bottom] = std::array::from_fn(|at| {
            let side = if is_near(kept[at], was[at]) || stood.iter().any(|sides| is_near(kept[at], sides[at])) {
                now[at]
            } else {
                let side = f64::from(kept[at]) + own.by[at % 2];
                zoomed(own).map_or(side, |(factor, by)| side * factor + by[at % 2]) as f32
            };
            let sides = stands.iter().map(|sides| sides[at]).chain([now[at]]);
            gpui::px(if at < 2 { sides.fold(side, f32::max) } else { sides.fold(side, f32::min) })
        });
        gpui::Bounds::from_corners(gpui::point(left, top), gpui::point(right.max(left), bottom.max(top)))
    }
}

fn reblur(s: &mut super::Stage, start: usize, image: &mut super::media::Draw, sigma: f32, change: f32) -> bool {
    let Some((drawn, _)) = soft::blur_items(s, start, sigma + change, &mut image.data) else { return false };
    let reach = gpui::px(crate::desktop::blur::REACH * (drawn - sigma));
    (image.image, image.bounds) = (image.image.dilate(reach), image.bounds.dilate(reach));
    true
}

pub(super) fn end_held_blur(batch: &mut Batch<'_>, sigma: f32, (command, from): (usize, [usize; 5]), moves: bool, scene: &drawing::Scene) {
    let opened = stage(|s| Some((s.layers.start()?, s.visible_clip(None)?)));
    let motion = &scene.exits.slides;
    let parts: Vec<_> = opened.filter(|_| !motion.is_empty()).map_or_else(Vec::new, |(start, _)| {
        let is_moving = |at: usize| scene.exits.sources.iter().any(|source| motion.find(source.slides.clone(), at).is_some());
        if batch.marks.found.len() == from[0] {
            let items = stage(|s| s.frame.items.len()) - start;
            return if items > 0 && is_moving(command) { vec![(0..items, command)] } else { Vec::new() };
        }
        batch.marks.spans(from[0].saturating_sub(1), &(command..usize::MAX)).into_iter()
            .filter(|(at, span, _)| span.start >= start && is_moving(*at))
            .map(|(at, span, _)| (span.start - start..span.end - start, at))
            .collect()
    });
    let content = opened.filter(|_| moves || !parts.is_empty()).and_then(|(at, _)| stage(|s| {
        let mut content = Recorded::default();
        for item in s.frame.items.get(at..)? {
            let shape = copy_shape(&item.shape, &s.frame, &mut content, 0, Default::default(), 1.).ok()?;
            content.items.push(Item { clip: item.clip, shape, curve: item.curve });
        }
        Some(content)
    }));
    let start = opened.filter(|_| !parts.is_empty()).map(|(start, _)| start);
    let mut wholes: Vec<_> = start.map_or_else(Vec::new, |start| {
        let inside = batch.wholes.iter().filter(|whole| whole.items.start >= start);
        stage(|s| inside.filter(|whole| whole.is_drawn(s)).map(|whole| Whole { items: whole.items.start - start..whole.items.end - start, ..whole.clone() }).collect())
    });
    let cuts = start.map_or_else(Vec::new, |start| {
        let inside = batch.marks.cuts.get(from[1]..).unwrap_or_default().iter().filter(|cut| cut.items.start >= start && !cut.items.is_empty());
        inside.map(|cut| Cut { opens: matches!(cut.round, Some((_, Closing::Drawn(_)))), items: cut.items.start - start..cut.items.end - start, ..cut.clone() }).collect()
    });
    wholes.sort_by_key(|whole| whole.items.start);
    wholes.dedup_by_key(|whole| whole.items.start);
    end_blur(batch, sigma);
    let Some((at, clip)) = opened else { return };
    let drawn = stage(|s| match s.frame.items.get(at..)? {
        [Item { shape: Shape::Image(draw), .. }] => Some(Some(draw.data.id)),
        [.., Item { shape: Shape::Group(crate::desktop::group::Group::Blur(_), _), .. }] => Some(None),
        _ => None,
    });
    let picture = match drawn {
        Some(Some(image)) => content.map(|content| Some((image, content))),
        Some(None) => Some(None),
        None => None,
    };
    if let Some(picture) = picture {
        batch.exit_blurs.push(Rc::new(HeldBlur { at, command, sigma, clip, picture, parts, wholes, cuts }));
    }
}

pub(super) fn forget_blurs(batch: &mut Batch<'_>, start: usize) {
    batch.exit_blurs.retain(|blur| blur.at < start);
}

fn blurs(batch: &Batch<'_>, scene: &drawing::Scene, source: &drawing::ExitSource, items: Range<usize>) -> Vec<Softened> {
    let motion = &scene.exits.slides;
    batch.exit_blurs.iter().filter(|blur| items.contains(&blur.at)).filter_map(|blur| {
        let slide = |at: usize| {
            let part = motion.find(source.slides.clone(), at)?;
            let grows = !matches!(scene.commands[at].step, drawing::Step::Control { .. } | drawing::Step::Content(drawing::Op::Text { .. }));
            Some(Slide { motion: motion.clone(), part, since: scene.exits.time, grows, stays: false })
        };
        let parts: Vec<_> = blur.parts.iter().filter_map(|(items, at)| Some((items.clone(), slide(*at)?))).collect();
        let own = slide(blur.command);
        let cuts = blur.cuts.iter().map(|cut| slide(cut.at)).collect();
        (own.is_some() || !parts.is_empty()).then(|| Softened { at: blur.at - items.start, blur: blur.clone(), slide: own, parts, cuts })
    }).collect()
}

pub(super) fn end_blur(batch: &mut Batch<'_>, sigma: f32) {
    if batch.exit_media.is_empty() {
        soft::loom_blur_end(sigma);
        return;
    }
    let pending = stage(|s| {
        let at = s.layers.start()?;
        batch.exit_media.range(at..).next()?;
        let single = match s.frame.items.get(at..)? {
            [Item { clip, shape: Shape::Image(draw), .. }] if batch.exit_media.get(&at).is_some_and(|h| h.blur.is_none() && h.shows(draw)) => {
                Some((*clip, draw.bounds, draw.radii, draw.opacity))
            }
            _ => None,
        };
        Some((at, single))
    });
    if soft::loom_blur_end(sigma) && let Some((at, single)) = pending {
        stage(|s| {
            match s.frame.items.get(at..) {
                Some([Item { shape: Shape::Image(draw), .. }]) => {
                    if let Some((clip, bounds, radii, opacity)) = single && let Some(hosted) = batch.exit_media.get_mut(&at) {
                        hosted.blur = Some(Rc::new(Blurred { sigma, clip, bounds, radii, opacity, image: draw.data.id, place: draw.image }));
                    } else {
                        batch.exit_media.split_off(&at);
                    }
                }
                Some([]) => { batch.exit_media.split_off(&at); }
                _ => {}
            }
        });
    }
}

#[derive(Clone, Copy)]
pub(super) enum Alpha {
    Fill(f64),
    Shadow(f64),
}

type Entry = (Alpha, usize);

#[derive(Default)]
pub(super) enum Alphas {
    #[default]
    Empty,
    One(Entry),
    Growing(Box<Vec<Entry>>),
    Saved(Box<[Entry]>),
}

impl Alphas {
    fn entries(&self) -> &[Entry] {
        match self {
            Self::Empty => &[],
            Self::One(entry) => std::slice::from_ref(entry),
            Self::Growing(entries) => entries,
            Self::Saved(entries) => entries,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.entries().len()
    }

    pub(super) fn insert(&mut self, at: usize, alpha: Alpha) {
        let entry = (alpha, at);
        match self {
            Self::Empty => *self = Self::One(entry),
            Self::One(old) if old.1 == at => *old = entry,
            Self::Growing(entries) if entries.last().is_none_or(|e| e.1 < at) => entries.push(entry),
            Self::Growing(entries) => match entries.binary_search_by_key(&at, |e| e.1) {
                Ok(i) => entries[i] = entry,
                Err(i) => entries.insert(i, entry),
            },
            _ => {
                let mut entries = Vec::with_capacity((self.len() + 1).max(8));
                entries.extend_from_slice(self.entries());
                *self = Self::Growing(Box::new(entries));
                self.insert(at, alpha);
            }
        }
    }

    fn get(&self, at: usize) -> Option<&Alpha> {
        let entries = self.entries();
        entries.binary_search_by_key(&at, |e| e.1).ok().map(|i| &entries[i].0)
    }

    fn capture(&self, range: Range<usize>) -> Self {
        let entries = self.entries();
        let start = entries.partition_point(|e| e.1 < range.start);
        let end = entries.partition_point(|e| e.1 < range.end);
        match &entries[start..end] {
            [] => Self::Empty,
            &[(alpha, at)] => Self::One((alpha, at - range.start)),
            slice => Self::Saved(slice.iter().map(|&(a, at)| (a, at - range.start)).collect()),
        }
    }

    pub(super) fn truncate(&mut self, at: usize) {
        let entries = self.entries();
        match entries.partition_point(|e| e.1 < at) {
            0 => *self = Self::Empty,
            1 => *self = Self::One(entries[0]),
            n => match self {
                Self::Growing(entries) => entries.truncate(n),
                _ => *self = self.capture(0..at),
            },
        }
    }

    fn take_from(&mut self, at: usize) -> Self {
        let tail = self.capture(at..usize::MAX);
        self.truncate(at);
        tail
    }
}

enum Effects {
    Plain,
    Layered,
    Mix { index: u8, linear: bool },
}

enum OutlineSource {
    Vector { verbs: Box<[u8]>, points: Box<[f32]> },
    Line { verbs: Box<[u8]>, points: Box<[f32]>, dash: Box<[f64]>, inner: f64, scale: f32 },
    Box(super::BoxShape),
}

pub(super) struct VectorFill {
    source: OutlineSource,
    transform: Affine,
    contours: Rc<Contours>,
}

pub(super) fn vector(batch: &mut Batch<'_>, list: super::DisplayList<'_>, opacity: f64, exact: Option<Affine>) -> Result<(), Error> {
    let start = batch.keeps_wholes.then(|| stage(|s| s.frame.items.len()));
    runtime_batch::drawing(batch, list, opacity, exact)?;
    let Some(start) = start else { return Ok(()) };
    stage(|s| {
        let Some(items) = s.frame.items.get(start..) else { return };
        if items.len() != list.commands.len() || !list.commands.iter().all(|c| matches!(c, super::Command::Path(_))) {
            return;
        }
        for (i, (command, item)) in list.commands.iter().zip(items).enumerate() {
            let (super::Command::Path(at), Shape::Path(path, _)) = (command, &item.shape) else { continue };
            let source = list.paths[*at as usize];
            if source.gradient.is_some() || !matches!(source.style, super::PathStyle::Fill { .. }) {
                continue;
            }
            let Some(verbs) = source.verbs.slice(list.verbs) else { continue };
            let Some(points) = source.coordinates.slice(list.coordinates) else { continue };
            batch.exit_paths.insert(start + i, Rc::new(VectorFill {
                source: OutlineSource::Vector { verbs: verbs.into(), points: points.into() },
                transform: exact.map_or(source.transform, |t| source.transform.then(t)),
                contours: path.contours.clone(),
            }));
        }
    });
    Ok(())
}

pub(super) fn turned_fill(batch: &mut Batch<'_>, start: usize, shape: super::BoxShape, transform: Affine) {
    stage(|s| {
        if let Some([Item { shape: Shape::Path(path, _), .. }]) = s.frame.items.get(start..) {
            batch.exit_paths.insert(start, Rc::new(VectorFill {
                source: OutlineSource::Box(shape),
                transform,
                contours: path.contours.clone(),
            }));
        }
    });
}

pub(super) fn keep_line(batch: &mut Batch<'_>, start: usize, (verbs, points, dash): (&[u8], &[f32], &[f64]), (inner, scale): (f64, f32), transform: Affine) {
    stage(|s| {
        if let Some([Item { shape: Shape::Path(path, _), .. }]) = s.frame.items.get(start..) {
            batch.exit_paths.insert(start, Rc::new(VectorFill {
                source: OutlineSource::Line { verbs: verbs.into(), points: points.into(), dash: dash.into(), inner, scale },
                transform,
                contours: path.contours.clone(),
            }));
        }
    });
}

impl VectorFill {
    fn retraced(&self, s: &mut super::Stage, trim: [f64; 2], phase: f64) -> Option<Outline> {
        let OutlineSource::Line { verbs, points, dash, inner, scale } = &self.source else { return None };
        let line = super::scene_batch::trimmed(verbs, points, trim, (dash, phase), *inner).ok()?;
        let t = self.transform;
        s.steps.clear();
        s.trace(&line.verbs, &line.points, LoomPathPlace { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty });
        s.dash.clear();
        s.dash.extend(line.dashes.iter().map(|dash| (dash * scale).max(0.01)));
        let drawn = outline(s, self.contours.style);
        s.dash.clear();
        drawn
    }

    fn placed(&self, s: &mut super::Stage, path: &mut Outline, placement: Affine) {
        let t = self.transform.then(placement);
        s.steps.clear();
        match &self.source {
            OutlineSource::Vector { verbs, points } => s.trace(verbs, points, LoomPathPlace { a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty }),
            OutlineSource::Box(shape) => s.trace_contour(*shape, 0., t),
            OutlineSource::Line { .. } => return,
        }
        path.bounds = super::super::extent(&s.steps, 0.);
        path.area = path.bounds.dilate(gpui::px(1.));
        restyle(path, 1., &s.steps);
    }
}

pub(super) struct Source {
    session: u64,
    space: Affine,
    effects: Effects,
    page_alpha: f64,
    wholes: Vec<Whole>,
    uncut: Vec<Whole>,
    exact: Vec<(Range<usize>, Frame)>,
    waves: Vec<(usize, Wave)>,
    arrivals: Vec<(usize, Rc<Arrival>)>,
    scroll_snap: [f64; 2],
    lenses: Vec<Kept>,
    joined: Vec<Rc<Lens>>,
    alpha: f64,
    id: u64,
    stops: Vec<(Frame, f64)>,
    items: Range<usize>,
    media: std::collections::BTreeMap<usize, Hosted>,
    blurs: Vec<Softened>,
    paths: std::collections::BTreeMap<*const Contours, Rc<VectorFill>>,
    drops: std::collections::BTreeMap<usize, super::scene_batch::Frost>,
    alphas: Alphas,
    scales: Vec<(Range<usize>, drawing::ExitScale)>,
    fades: Vec<(Range<usize>, drawing::ExitOpacity)>,
    colors: Vec<(Range<usize>, drawing::ExitColor)>,
    matched: Vec<(Range<usize>, u32)>,
    slides: Vec<(Range<usize>, Slide)>,
    dims: Vec<Fade>,
    cuts: Vec<(Range<usize>, Cut, Option<Slide>)>,
    sweeps: Vec<(Range<usize>, Rc<Sweep>)>,
    outer: Option<gpui::Bounds<gpui::Pixels>>,
    saved: Option<Rc<Recorded>>,
    entered: Option<Pose>,
    /// What the exits hosted by this view drew into it, and which exits those are.
    ghosts: Vec<(Range<usize>, Vec<u64>)>,
    lifts: bool,
}

impl Source {
    fn effects(batch: &Batch<'_>, scene: &drawing::Scene, source: &drawing::ExitSource) -> Effects {
        use drawing::{Effect, Mixing, Step};
        let owns = |element| batch.runtime.and_then(|frame| frame.resources.layout()).is_some_and(|layout| {
            layout.instance(element).is_some() && layout.identity(element).0 == source.id
        });
        for cmd in &scene.commands[source.start..source.end] {
            match cmd.step {
                Step::Group { effect: Effect::Mix(Mixing::Mode { index, linear }), end }
                    if end as usize == source.end && owns(cmd.element) && let Ok(index) = u8::try_from(index) =>
                {
                    return Effects::Mix { index, linear };
                }
                Step::Group { effect: Effect::Blur(_) | Effect::Mix(_), .. } => return Effects::Layered,
                _ => {}
            }
        }
        Effects::Plain
    }

    fn place(&mut self, start: usize) {
        let delta = start as isize - self.items.start as isize;
        let shift = |at: usize| (at as isize + delta) as usize;
        let span = |span: &Range<usize>| shift(span.start)..shift(span.end);
        self.items = span(&self.items);
        for (scale, _) in &mut self.scales {
            *scale = span(scale);
        }
        for (fade, _) in &mut self.fades {
            *fade = span(fade);
        }
        for (color, _) in &mut self.colors {
            *color = span(color);
        }
        for (part, _) in &mut self.matched {
            *part = span(part);
        }
        for whole in self.wholes.iter_mut().chain(&mut self.uncut) {
            whole.items = span(&whole.items);
        }
        for (part, _) in &mut self.slides {
            *part = span(part);
        }
        for (part, ..) in &mut self.cuts {
            *part = span(part);
        }
        for fade in &mut self.dims {
            fade.items = span(&fade.items);
        }
        for (part, _) in &mut self.sweeps {
            *part = span(part);
        }
        for kept in &mut self.lenses {
            kept.at = shift(kept.at);
        }
        for (at, _) in &mut self.waves {
            *at = shift(*at);
        }
    }

    fn join(&mut self, mut below: Source) {
        let (Some(first), Some(second)) = (&self.saved, &below.saved) else { return };
        let mut whole = Recorded::default();
        for (record, items) in [(first, &self.items), (second, &below.items)] {
            for item in &record.items[items.clone()] {
                let Ok(shape) = copy_shape(&item.shape, record, &mut whole, 0, Default::default(), 1.) else { return };
                whole.items.push(Item { clip: item.clip, shape, curve: item.curve });
            }
        }
        let count = self.items.len();
        self.place(0);
        below.place(count);
        self.items = 0..below.items.end;
        self.saved = Some(Rc::new(whole));
        if !matches!((&self.effects, below.effects), (Effects::Plain, Effects::Plain)) {
            self.effects = Effects::Layered;
        }
        self.wholes.extend(below.wholes);
        self.uncut.extend(below.uncut);
        self.waves.extend(below.waves);
        self.lenses.extend(below.lenses);
        self.scales.extend(below.scales);
        self.fades.extend(below.fades);
        self.colors.extend(below.colors);
        self.matched.extend(below.matched);
        self.slides.extend(below.slides);
        self.cuts.extend(below.cuts);
        self.dims.extend(below.dims);
        self.sweeps.extend(below.sweeps);
        self.arrivals.extend(below.arrivals.into_iter().map(|(at, child)| (at + count, child)));
        self.media.extend(below.media.into_iter().map(|(at, hosted)| (at + count, hosted)));
        self.paths.extend(below.paths);
        self.drops.extend(below.drops.into_iter().map(|(at, drop)| (at + count, drop)));
        for &(alpha, at) in below.alphas.entries() {
            self.alphas.insert(at + count, alpha);
        }
    }

    fn dimmed(&self, index: usize, time: f64) -> (f64, Option<f64>) {
        let first = self.dims.partition_point(|fade| fade.items.end <= index);
        let (mut open, mut closing) = (1., None);
        for fade in self.dims[first..].iter().filter(|fade| fade.items.contains(&index)) {
            let factor = || f64::from(fade.track.factor(time));
            if !fade.is_closed {
                *closing.as_mut().unwrap_or(&mut open) *= factor();
            } else if index + 1 == fade.items.end {
                closing = Some(closing.unwrap_or(open) * factor());
                open = 1.;
            } else {
                break;
            }
        }
        (open, closing)
    }

    fn fade(&self, local: usize, mut shape: &mut Shape, stops: &mut [(f32, gpui::Hsla)], factor: f64) {
        while let Shape::Masked(inner, _) = shape {
            shape = inner;
        }
        use super::super::Fill;
        let byte = |alpha: f64| (alpha * factor * 255.).round() as u8;
        match (self.alphas.get(local), shape) {
            (Some(Alpha::Shadow(alpha)), Shape::Shadow(_, _, shadow)) => {
                shadow.color.a = f32::from(byte(*alpha)) / 255.;
            }
            (Some(Alpha::Fill(alpha)), Shape::Quad(_, _, Fill::Solid(color), _, _)
                | Shape::Path(_, Fill::Solid(color)) | Shape::Blend(.., Fill::Solid(color)))
                if (color.a * 255.).round() == (alpha * 255.).round() as f32 =>
            {
                color.a = f32::from(byte(*alpha)) / 255.;
            }
            (_, shape) => { adjust_opacity(shape, stops, factor); }
        }
    }
}

#[derive(Clone)]
pub(super) struct Cut {
    at: usize,
    items: Range<usize>,
    frame: Frame,
    radii: [f64; 4],
    outer: gpui::Bounds<gpui::Pixels>,
    is_layer: bool,
    round: Option<(super::BoxShape, Closing)>,
    opens: bool,
}

#[derive(Clone)]
pub(super) enum Closing {
    Open,
    Masked(usize),
    Drawn(Rc<[gpui::Bounds<gpui::Pixels>]>),
    Lost,
}

impl Closing {
    pub(super) fn open(start: usize) -> impl FnOnce(bool) -> Self {
        let (inside, clips) = stage(|s| {
            let items = s.frame.items.get(start..).unwrap_or_default();
            (items.len(), (!s.keeps_groups()).then(|| items.iter().map(|item| item.clip).collect::<Rc<[_]>>()))
        });
        move |is_open| {
            if is_open {
                return Self::Open;
            }
            let (left, masks) = stage(|s| {
                let items = s.frame.items.get(start..).unwrap_or_default();
                (items.len(), matches!(items.last(), Some(Item { shape: Shape::Group(crate::desktop::group::Group::Mask, _), .. })))
            });
            match (left.checked_sub(inside), clips) {
                (Some(_), Some(clips)) => Self::Drawn(clips),
                (Some(added), None) if masks && added % 4 == 0 => Self::Masked(added / 4),
                _ => Self::Lost,
            }
        }
    }
}

type Place = (f64, [f64; 2]);

const HERE: Place = (1., [0.; 2]);

struct Corners<'a> {
    items: Range<usize>,
    shape: super::BoxShape,
    closing: &'a Closing,
    is_open: bool,
}

impl Corners<'_> {
    fn closes_with(&self, index: usize) -> bool {
        let Range { start, end } = self.items;
        self.is_open && self.items.contains(&index) && match self.closing {
            Closing::Masked(masks) => index < start + masks || index >= end - 3 * masks,
            Closing::Drawn(clips) => index >= start + clips.len(),
            Closing::Open | Closing::Lost => false,
        }
    }

    fn clip(&self, index: usize) -> Option<gpui::Bounds<gpui::Pixels>> {
        let Closing::Drawn(clips) = self.closing else { return None };
        clips.get(index.checked_sub(self.items.start)?).copied().filter(|_| self.is_open)
    }

    fn round(&self, zoom: Option<(f64, [f64; 2])>, scale: f64, by: [f64; 2]) -> super::layer::Round {
        let Frame { x, y, width, height } = self.shape.frame;
        let (factor, center) = zoom.unwrap_or((1., [0.; 2]));
        let place = |value: f64, axis: usize| gpui::px(((center[axis] + (value - center[axis]) * factor) * scale + by[axis]) as f32);
        let [a, b, c, d] = self.shape.radii.map(|radius| gpui::px(radius * (factor * scale) as f32));
        super::layer::Round {
            clip: gpui::Bounds::from_corners(gpui::point(place(x, 0), place(y, 1)), gpui::point(place(x + width, 0), place(y + height, 1))),
            radii: gpui::Corners { top_left: a, top_right: b, bottom_right: c, bottom_left: d },
            curve: if self.shape.smooth { gpui::CornerCurve::Continuous } else { gpui::CornerCurve::Circular },
        }
    }
}

impl Cut {
    pub(super) fn ends(&mut self, at: usize) {
        if self.is_layer {
            self.items.end = at;
        }
    }

    fn corners(&self, items: &Range<usize>, slid: Option<drawing::Slid>, scale: f64, place: Place) -> Option<Corners<'_>> {
        let (mut shape, closing) = self.round.as_ref().map(|(shape, closing)| (*shape, closing))?;
        let is_open = self.opens || matches!(closing, Closing::Open);
        if let Some(slid) = slid {
            let factor = match slid.turn {
                Some(_) => zoomed(slid)?.0,
                None => 1.,
            };
            let [left, top, right, bottom] = self.sides_in(slid, scale, place).map(f64::from);
            shape.frame = Frame { x: left, y: top, width: (right - left).max(0.), height: (bottom - top).max(0.) };
            shape.radii = grown(slid, [self.frame.width, self.frame.height], self.radii).1.map(|radius| (radius * factor) as f32);
        }
        Some(Corners { items: items.clone(), shape, closing, is_open })
    }

    pub(super) fn shift(&mut self, by: usize) {
        self.items = self.items.start + by..self.items.end + by;
    }

    fn holds(&self, clip: [f32; 4], scale: f64) -> bool {
        let [own, outer] = [self.sides(Default::default(), scale), sides(&self.outer)];
        (0..4).all(|at| if at < 2 { clip[at] > own[at].max(outer[at]) - 1e-3 } else { clip[at] < own[at].min(outer[at]) + 1e-3 })
    }

    fn area(&self, slid: Option<drawing::Slid>, device: f64, zoom: Option<(f64, [f64; 2])>, scale: f64, by: [f64; 2]) -> Option<gpui::Bounds<gpui::Pixels>> {
        let place = slid.map_or(HERE, |_| (scale, by));
        let slid = slid.unwrap_or_default();
        if slid.turn.is_some() && zoomed(slid).is_none() {
            return None;
        }
        let (factor, center) = zoom.unwrap_or((1., [0.; 2]));
        let sides = self.sides_in(slid, device, place);
        let [left, top, right, bottom] = std::array::from_fn(|at| {
            let (side, axis) = (f64::from(sides[at]), at % 2);
            gpui::px(((center[axis] + (side - center[axis]) * factor) * scale + by[axis]) as f32)
        });
        Some(gpui::Bounds::from_corners(gpui::point(left, top), gpui::point(right.max(left), bottom.max(top))))
    }

    fn sides(&self, slid: drawing::Slid, scale: f64) -> [f32; 4] {
        self.sides_in(slid, scale, HERE)
    }

    fn sides_in(&self, slid: drawing::Slid, scale: f64, (size, by): Place) -> [f32; 4] {
        let Frame { x, y, width, height } = self.frame;
        let ([width, height], radii) = grown(slid, [width, height], self.radii);
        let mut frame = Frame { x: x + slid.by[0], y: y + slid.by[1], width, height };
        if let Some((factor, [x, y])) = zoomed(slid) {
            frame = Frame { x: frame.x * factor + x, y: frame.y * factor + y, width: width * factor, height: height * factor };
        } else if let Some(turn) = slid.turn.filter(|_| self.is_layer) {
            frame = turn.bounds(frame);
        }
        if radii != [0.; 4] || self.is_layer {
            let (size, edge, Frame { x, y, width, height }) = (size.max(1e-6), f64::from(u8::from(self.is_layer)), frame);
            let shown = Frame { x: x * size + by[0], y: y * size + by[1], width: width * size, height: height * size };
            let Edges { left, top, right, bottom } = Edges::frame(shown).device(scale, false);
            let Frame { x, y, width, height } = Edges { left: left - edge, top: top - edge, right: right + edge, bottom: bottom + edge }.points(scale);
            frame = Frame { x: (x - by[0]) / size, y: (y - by[1]) / size, width: width / size, height: height / size };
        }
        sides(&gpui::bounds(gpui::point(gpui::px(frame.x as f32), gpui::px(frame.y as f32)), gpui::size(gpui::px(frame.width as f32), gpui::px(frame.height as f32))))
    }
}

fn sides(bounds: &gpui::Bounds<gpui::Pixels>) -> [f32; 4] {
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f32::from)
}

#[derive(Default)]
struct Slide {
    motion: std::sync::Arc<drawing::ExitSlides>,
    part: usize,
    since: f64,
    grows: bool,
    stays: bool,
}

#[derive(Default)]
pub(super) struct Groups {
    previous: Vec<(Source, Rc<Recorded>)>,
}

pub(super) fn walk(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    scope: Range<usize>,
    alpha: f64,
    mut draw: impl FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>,
) -> Result<(), Error> {
    let ghosts = batch.previous;
    if scene.exits.sources.is_empty() && ghosts.is_none_or(|_| scene.exits.samples.is_empty()) {
        let outer = batch.scope.take();
        let drawn = draw(batch, scope);
        batch.scope = outer;
        return drawn;
    }
    let lift = scene.body() - scene.airborne;
    let raised = scene.airborne > 0 && scope == (lift..scene.body());
    let sources: Vec<_> = scene.exits.sources.iter().filter(|source| {
        if raised {
            source.scope == 0 && source.start >= lift
        } else {
            source.scope == scope.start && (scope.start != 0 || source.start < lift)
        }
    }).collect();
    let ghosts = ghosts.filter(|_| !raised);
    let outer = batch.scope.replace(scope.clone());
    let drawn = sliced(batch, scene, scope, &sources, ghosts, alpha, [0; 5], &mut draw);
    (batch.scope, batch.row) = (outer, 0..0);
    drawn
}

#[allow(clippy::too_many_arguments)]
fn sliced<Draw: FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>>(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    scope: Range<usize>,
    sources: &[&drawing::ExitSource],
    ghosts: Option<&Groups>,
    alpha: f64,
    marks: [usize; 5],
    draw: &mut Draw,
) -> Result<(), Error> {
    let sources = || sources.iter().copied();
    let mut cuts = vec![scope.start, scope.end];
    for source in sources() {
        if source.start < scope.start || source.start >= source.end || source.end > scope.end {
            return Err(Error::Group);
        }
        cuts.extend([source.start, source.end]);
        let scales = source.scales.iter().map(|(range, _)| range);
        for range in source.fades.iter().map(|(range, _)| range).chain(scales) {
            if range.start < source.start || range.end > source.end || range.is_empty() {
                return Err(Error::Group);
            }
            cuts.extend([range.start, range.end]);
        }
        for (range, _) in &source.colors {
            if range.start < source.start || range.end > source.end || range.is_empty() {
                return Err(Error::Group);
            }
            cuts.extend([range.start, range.end]);
        }
        for (range, _) in &source.matched {
            if range.start < source.start || range.end > source.end || range.is_empty() {
                return Err(Error::Group);
            }
            cuts.extend([range.start, range.end]);
        }
    }
    if ghosts.is_some() {
        let places = scene.exits.samples.iter().filter(|sample| sample.scope == Some(scope.start));
        cuts.extend(places.filter_map(|sample| sample.before).filter(|at| scope.contains(at)));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let base = batch.lenses.len();
    let keeps_wholes = batch.keeps_wholes;
    batch.keeps_wholes |= sources().next().is_some();
    let mut boundaries = Vec::with_capacity(cuts.len());
    let mut row = 0..0;
    for (index, &cut) in cuts.iter().enumerate() {
        let (before, held) = (stage(|s| s.frame.items.len()), batch.wholes.len());
        let after = if let Some(ghosts) = ghosts.filter(|_| !scene.exits.samples.is_empty() && !row.contains(&cut)) {
            ghosts.draw(scene, batch, Some(cut), Some(alpha), |sample| sample.scope == Some(scope.start))?;
            stage(|s| s.frame.items.len())
        } else {
            before
        };
        boundaries.push((before..after, held..batch.wholes.len()));
        if let Some(&next) = cuts.get(index + 1).filter(|&&next| next > row.end) {
            batch.row = 0..0;
            draw(batch, cut.max(row.end)..next)?;
            if !batch.row.is_empty() {
                let start = if row.is_empty() { batch.row.start } else { row.start };
                row = start..batch.row.end;
            }
        }
    }
    batch.keeps_wholes = keeps_wholes;
    if batch.exit_space.inverse().is_none() {
        return Ok(());
    }
    let boundary = |cut: usize| cuts.binary_search(&cut).ok().and_then(|at| boundaries.get(at)).ok_or(Error::Group);
    let items = |range: &Range<usize>| Ok::<_, Error>(boundary(range.start)?.0.end..boundary(range.end)?.0.start);
    for source in sources().filter(|source| source.lifts && !row.contains(&source.start)) {
        let span = items(&(source.start..source.end))?;
        if !span.is_empty() {
            batch.marks.lifted.push((span, source.id));
        }
    }
    for source in sources().filter(|source| !row.contains(&source.start)) {
        let Range { start, end } = items(&(source.start..source.end))?;
        let held = boundary(source.start)?.1.end..boundary(source.end)?.1.start;
        let joined = joined(&batch.joined, scene, source);
        let arrivals: Vec<_> = batch.arrivals.iter()
            .filter(|(at, slot, _)| (source.start..source.end).contains(at) && (start..=end).contains(slot))
            .map(|(_, slot, child)| (*slot - start, child.clone()))
            .collect();
        if end < start || end == start && joined.is_empty() && arrivals.is_empty() || source.is_unseen || batch.sources.iter().any(|kept| kept.session == scene.session_id && kept.id == source.id) {
            continue;
        }
        let mut scales = Vec::new();
        if batch.depth == 0 {
            for (range, track) in &source.scales {
                let motion = &scene.exits.slides;
                let part = motion.find(source.slides.clone(), range.end - 1);
                if !part.is_some_and(|part| motion.scales(part)) {
                    scales.push((items(range)?, track.clone()));
                }
            }
        }
        let mut fades = Vec::with_capacity(source.fades.len());
        for (range, track) in &source.fades {
            fades.push((items(range)?, track.clone()));
        }
        let mut colors = Vec::with_capacity(source.colors.len());
        for (range, track) in &source.colors {
            colors.push((items(range)?, track.clone()));
        }
        let mut matched = Vec::with_capacity(source.matched.len());
        for (range, element) in &source.matched {
            matched.push((items(range)?, *element));
        }
        for view in source.lifted.iter().map(|&at| &scene.exits.sources[at]) {
            let span = batch.marks.lifted.iter().rev().find(|(_, id)| *id == view.id).map(|(span, _)| span.clone());
            matched.extend(span.filter(|span| start <= span.start && span.end <= end).map(|span| (span, view.element)));
        }
        let slides = if source.slides.is_empty() { Vec::new() } else { slides(batch, marks, scene, source, start..end) };
        let cuts = moving_cuts(batch, marks, scene, source, start..end);
        let dims = dims(batch, marks, source, &(start..end));
        batch.sources.push(captured(batch, scene, source, start..end, base, held, alpha, Marked { joined, arrivals, scales, fades, colors, matched, slides, dims, cuts, entered: source.entered }));
    }
    for source in sources().filter(|source| source.is_unseen) {
        hold_unseen(batch, scene, source, alpha, draw)?;
    }
    for source in sources().filter(|source| !source.is_unseen && row.contains(&source.start)) {
        let marks = batch.marks.count();
        keep(batch, |batch| sliced(batch, scene, source.start..source.end, &[source], None, alpha, marks, &mut *draw))?;
    }
    Ok(())
}

fn hold_unseen(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    source: &drawing::ExitSource,
    alpha: f64,
    draw: &mut impl FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>,
) -> Result<(), Error> {
    let marks = || stage(|s| (s.frame.items.len(), s.frame.stops.len()));
    let ((start, colors), held) = (marks(), batch.sources.len());
    let (lenses, joined, stops) = (batch.lenses.len(), batch.joined.len(), batch.stops.len());
    let first_whole = batch.wholes.len();
    let keeps_wholes = std::mem::replace(&mut batch.keeps_wholes, true);
    let (waves, arrivals, whole) = (batch.waves.len(), batch.arrivals.len(), source.start..source.end);
    let (marked, swept) = (batch.marks.count(), batch.sweeps.len());
    draw(batch, source.start + 1..source.end)?;
    batch.keeps_wholes = keeps_wholes;
    let items = start..marks().0;
    let (slides, mut cuts) = (slides(batch, marked, scene, source, items.clone()), moving_cuts(batch, marked, scene, source, items.clone()));
    let dims = dims(batch, marked, source, &items);
    batch.marks.truncate(marked);
    let arrivals: Vec<_> = batch.arrivals.split_off(arrivals).into_iter().map(|(_, at, child)| (at - start, child)).collect();
    let sweeps = sweeps(batch, items.clone(), &arrivals);
    let wholes = wholes(batch, first_whole..batch.wholes.len(), &sweeps, items.clone());
    let exact = exacts(batch, first_whole..batch.wholes.len());
    let uncut = uncut(batch, first_whole..batch.wholes.len(), &cuts, items.clone());
    batch.wholes.truncate(first_whole);
    let (mut held_lenses, held_joined) = (self::lenses(batch, lenses, scene, source, items.clone()), self::joined(&batch.joined[joined..], scene, source));
    hold_turns(&slides, &mut cuts, &mut held_lenses);
    batch.lenses.truncate(lenses);
    batch.joined.truncate(joined);
    batch.sources.push(Source {
        session: scene.session_id,
        wholes,
        uncut,
        exact,
        waves: batch.waves.split_off(waves),
        arrivals,
        scroll_snap: batch.scroll_snap,
        blurs: blurs(batch, scene, source, items.clone()),
        media: batch.exit_media.split_off(&start).into_iter().map(|(at, hosted)| (at - start, hosted)).collect(),
        paths: batch.exit_paths.split_off(&start).into_values().map(|path| (Rc::as_ptr(&path.contours), path)).collect(),
        drops: batch.exit_drops.split_off(&start).into_iter().map(|(at, drop)| (at - start, drop)).collect(),
        alphas: batch.exit_alphas.take_from(start),
        lenses: held_lenses,
        joined: held_joined,
        space: batch.exit_space,
        effects: Source::effects(batch, scene, source),
        page_alpha: batch.pose.alpha,
        alpha,
        id: source.id,
        stops: batch.stops.split_off(stops).into_iter().map(|(_, area, reach)| (area, reach)).collect(),
        scales: Vec::new(),
        fades: source.fades.iter().take(1).map(|(_, track)| (items.clone(), track.clone())).collect(),
        colors: source.colors.iter().filter(|(span, _)| *span == whole).map(|(_, track)| (items.clone(), track.clone())).collect(),
        matched: source.matched.iter().take(1).map(|&(_, element)| (items.clone(), element)).collect(),
        slides,
        dims,
        cuts,
        sweeps,
        items,
        outer: stage(|s| s.clips.last().copied()),
        saved: None,
        entered: None,
        ghosts: Vec::new(),
        lifts: false,
    });
    preserve(&mut batch.sources[held..]);
    batch.sweeps.truncate(swept);
    let mut index = 0;
    batch.sources.retain(|source| {
        index += 1;
        index <= held || source.saved.is_some()
    });
    stage(|s| {
        s.frame.items.truncate(start);
        s.frame.stops.truncate(colors);
        s.layers.forget(start);
    });
    Ok(())
}

fn slides(
    batch: &Batch<'_>,
    [from, ..]: [usize; 5],
    scene: &drawing::Scene,
    source: &drawing::ExitSource,
    items: Range<usize>,
) -> Vec<(Range<usize>, Slide)> {
    let motion = &scene.exits.slides;
    let spans = batch.marks.spans(from, &(source.start..source.end));
    let found = spans.into_iter().filter_map(|(at, span, closes)| {
        let part = motion.find(source.slides.clone(), at).filter(|&part| !closes || motion.unevenly(part).is_none())?;
        let grows = !closes && !matches!(scene.commands[at].step, drawing::Step::Control { .. } | drawing::Step::Content(drawing::Op::Text { .. }));
        let span = span.start.max(items.start)..span.end.min(items.end);
        (!span.is_empty()).then(|| (span, Slide { motion: motion.clone(), part, since: scene.exits.time, grows, stays: false }))
    });
    let mut found: Vec<_> = found.collect();
    let stays = stage(|s| found.iter().any(|(span, slide)| {
        motion.unevenly(slide.part).is_some_and(|way| !s.frame.items[span.clone()].iter().all(|item| swings(&item.shape, way)))
    }));
    for (_, slide) in &mut found {
        slide.stays = stays;
    }
    found
}

fn hold_turns(slides: &[(Range<usize>, Slide)], cuts: &mut [(Range<usize>, Cut, Option<Slide>)], lenses: &mut [Kept]) {
    if slides.iter().any(|(_, slide)| slide.stays) {
        let panes = lenses.iter_mut().flat_map(|kept| &mut kept.slides);
        for slide in cuts.iter_mut().map(|(.., slide)| slide).chain(panes).flatten() {
            slide.stays = true;
        }
    }
}

fn swings(shape: &Shape, way: drawing::Uneven) -> bool {
    use drawing::Uneven;
    match shape {
        Shape::Path(..) | Shape::Group(..) | Shape::Turned(_) | Shape::Glass(_) | Shape::Quad(_, _, super::super::Fill::FadeSheet { .. }, ..) => true,
        Shape::Quad(_, _, super::super::Fill::Solid(_), ..) => way < Uneven::Turned,
        Shape::Quad(..) | Shape::Image(_) => way == Uneven::Straight,
        Shape::Masked(inner, _) => swings(inner, way),
        _ => false,
    }
}

pub(super) fn open(batch: &mut Batch<'_>, space: Affine, shell: drawing::Shell, is_layer: bool) -> Option<usize> {
    let &(at, ..) = batch.marks.found.last().filter(|_| batch.marks.depth > 0)?;
    let (start, outer) = stage(|s| Some((s.frame.items.len(), *s.clips.last()?)))?;
    let magnitude = space.magnitude();
    batch.marks.cuts.push(Cut {
        at,
        items: start..start,
        frame: space.bounds(shell.frame),
        radii: shell.radii.map(|radius| radius * magnitude),
        outer,
        is_layer,
        round: None,
        opens: false,
    });
    Some(batch.marks.cuts.len() - 1)
}

pub(super) fn close(batch: &mut Batch<'_>, cut: Option<usize>) {
    if let Some(cut) = cut.and_then(|at| batch.marks.cuts.get_mut(at)) {
        cut.items.end = stage(|s| s.frame.items.len());
        cut.round = batch.marks.round.take().filter(|_| cut.radii != [0.; 4]);
    }
}

#[derive(Clone)]
pub(super) struct Fade {
    at: usize,
    items: Range<usize>,
    is_closed: bool,
    track: drawing::ExitOpacity,
}

impl Fade {
    pub(super) fn shift(&mut self, by: usize) {
        self.items = self.items.start + by..self.items.end + by;
    }
}

pub(super) fn note_fade(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    (own, body): (u32, Range<usize>),
    ([_, _, from, ..], start): ([usize; 5], usize),
    is_closed: bool,
) {
    let before = scene.exits.fades.partition_point(|(range, _)| range.start < body.start);
    let Some((range, track)) = before.checked_sub(1).and_then(|last| scene.exits.fades.get(last)) else { return };
    let items = start..stage(|s| s.frame.items.len());
    if !batch.marks.follows_layers
        || items.is_empty()
        || range.end != body.end
        || scene.commands[range.start].element != own
        || batch.marks.fades[from..].iter().any(|fade| fade.at == range.start)
    {
        return;
    }
    batch.marks.fades.push(Fade { at: range.start, items, is_closed, track: track.clone() });
}

fn dims(batch: &Batch<'_>, [_, _, from, ..]: [usize; 5], source: &drawing::ExitSource, items: &Range<usize>) -> Vec<Fade> {
    let found = batch.marks.fades.get(from..).unwrap_or_default().iter();
    found.filter(|fade| (source.start..source.end).contains(&fade.at) && items.start <= fade.items.start && fade.items.end <= items.end).cloned().collect()
}

pub(super) fn sheet(item: &Item) -> Option<(f32, usize)> {
    match item.shape {
        Shape::Quad(_, _, super::super::Fill::FadeSheet { color, children }, ..) => Some((1. - color.a, children as usize)),
        _ => None,
    }
}

fn sheets(items: &[Item]) -> Vec<Range<usize>> {
    items.iter().enumerate().filter_map(|(at, item)| Some(at.checked_sub(sheet(item)?.1)?..at)).collect()
}

pub(super) fn fit_sheet(shape: &mut Shape, at: usize, skipped: &[usize]) {
    if let Shape::Quad(_, _, super::super::Fill::FadeSheet { children, .. }, ..) = shape {
        let first = at.saturating_sub(*children as usize);
        *children -= skipped.iter().filter(|skipped| (first..at).contains(skipped)).count() as u32;
    }
}

fn close_faded(shape: &mut Shape, factor: f64) -> bool {
    use crate::desktop::group::Group;
    let Shape::Group(Group::Over(opacity) | Group::Mix(_, opacity), _) = shape else { return false };
    *opacity = (f64::from(*opacity) * factor).clamp(0., 1.) as f32;
    true
}

fn moving_cuts(
    batch: &Batch<'_>,
    [_, from, ..]: [usize; 5],
    scene: &drawing::Scene,
    source: &drawing::ExitSource,
    items: Range<usize>,
) -> Vec<(Range<usize>, Cut, Option<Slide>)> {
    let motion = &scene.exits.slides;
    if source.slides.is_empty() {
        return Vec::new();
    }
    let found = batch.marks.cuts.get(from..).unwrap_or_default().iter().filter(|cut| (source.start..source.end).contains(&cut.at));
    let cuts: Vec<_> = found.filter_map(|cut| {
        let span = cut.items.start.max(items.start)..cut.items.end.min(items.end);
        let slide = || Some(Slide { motion: motion.clone(), part: motion.find(source.slides.clone(), cut.at)?, since: scene.exits.time, grows: true, stays: false });
        (!span.is_empty()).then(|| {
            let slide = slide();
            let opens = span == cut.items && match cut.round {
                Some((_, Closing::Masked(_))) => slide.is_some(),
                Some((_, Closing::Drawn(_))) => true,
                _ => false,
            };
            (span, Cut { opens, ..cut.clone() }, slide)
        })
    }).collect();
    if cuts.iter().any(|(_, cut, slide)| slide.is_some() || cut.round.is_some()) { cuts } else { Vec::new() }
}

fn uncut(batch: &Batch<'_>, held: Range<usize>, cuts: &[(Range<usize>, Cut, Option<Slide>)], items: Range<usize>) -> Vec<Whole> {
    let is_cut = |whole: &&Whole| {
        items.start <= whole.items.start && whole.items.end <= items.end
            && cuts.iter().any(|(span, cut, _)| cut.round.is_some() && span.start <= whole.items.start && whole.items.end <= span.end)
    };
    let mut found: Vec<Whole> = stage(|s| {
        batch.wholes.get(held).unwrap_or_default().iter().filter(is_cut).filter(|whole| whole.is_drawn(s)).cloned().collect()
    });
    found.sort_by_key(|whole| whole.items.start);
    found.dedup_by_key(|whole| whole.items.start);
    found
}

fn sweeps(batch: &Batch<'_>, items: Range<usize>, arrivals: &[(usize, Rc<Arrival>)]) -> Vec<(Range<usize>, Rc<Sweep>)> {
    let mut found: Vec<(Range<usize>, Rc<Sweep>)> = Vec::new();
    for (at, sweep) in batch.sweeps.iter().rev().filter(|(at, _)| items.contains(at)) {
        let Some(place) = stage(|s| {
            let shown = s.frame.items.get(*at..items.end)?;
            let first = shown.windows(sweep.clips.len()).position(|items| {
                Some(std::mem::discriminant(&items[0].shape)) == sweep.first && items.iter().map(|item| item.clip).eq(sweep.clips.iter().copied())
            })?;
            Some(at + first..at + first + sweep.clips.len())
        }) else { continue };
        let is_free = found.iter().all(|(taken, _)| place.end <= taken.start || taken.end <= place.start);
        if is_free && !arrivals.iter().any(|(slot, _)| place.contains(&(items.start + slot))) {
            found.push((place, sweep.clone()));
        }
    }
    found.sort_unstable_by_key(|(place, _)| place.start);
    found
}

#[derive(Default)]
struct Marked {
    joined: Vec<Rc<Lens>>,
    arrivals: Vec<(usize, Rc<Arrival>)>,
    scales: Vec<(Range<usize>, drawing::ExitScale)>,
    fades: Vec<(Range<usize>, drawing::ExitOpacity)>,
    colors: Vec<(Range<usize>, drawing::ExitColor)>,
    matched: Vec<(Range<usize>, u32)>,
    slides: Vec<(Range<usize>, Slide)>,
    dims: Vec<Fade>,
    cuts: Vec<(Range<usize>, Cut, Option<Slide>)>,
    entered: Option<Pose>,
}

fn captured(batch: &Batch<'_>, scene: &drawing::Scene, source: &drawing::ExitSource, items: Range<usize>, base: usize, held: Range<usize>, alpha: f64, marked: Marked) -> Source {
    let Range { start, end } = items;
    let Marked { joined, arrivals, scales, fades, colors, matched, slides, dims, mut cuts, entered } = marked;
    let mut lenses = lenses(batch, base, scene, source, start..end);
    hold_turns(&slides, &mut cuts, &mut lenses);
    for (span, cut, _) in cuts.iter_mut().filter(|(_, cut, _)| matches!(cut.round, Some((_, Closing::Drawn(_))))) {
        let next = slides.partition_point(|(moving, _)| moving.end <= span.start);
        cut.opens &= slides.get(next).is_some_and(|(moving, _)| moving.start < span.end);
    }
    let is_drawn = |(at, wave): &&(usize, Wave)| {
        (start..end).contains(at) && stage(|s| s.frame.items.get(*at).and_then(|item| outline_key(&item.shape))) == Some(wave.key)
    };
    let sweeps = sweeps(batch, start..end, &arrivals);
    Source {
        session: scene.session_id,
        exact: exacts(batch, held.clone()),
        uncut: uncut(batch, held.clone(), &cuts, start..end),
        wholes: wholes(batch, held, &sweeps, start..end),
        waves: batch.waves.iter().filter(is_drawn).copied().collect(),
        space: batch.exit_space,
        effects: Source::effects(batch, scene, source),
        page_alpha: batch.pose.alpha,
        scroll_snap: batch.scroll_snap,
        lenses,
        joined,
        alpha,
        id: source.id,
        stops: batch.stops.iter().filter(|(at, ..)| (start..end).contains(at)).map(|&(_, area, reach)| (area, reach)).collect(),
        items: start..end,
        arrivals,
        blurs: blurs(batch, scene, source, start..end),
        media: batch.exit_media.range(start..end).map(|(&at, hosted)| (at - start, hosted.clone())).collect(),
        paths: batch.exit_paths.range(start..end).map(|(_, path)| (Rc::as_ptr(&path.contours), path.clone())).collect(),
        drops: batch.exit_drops.range(start..end).map(|(&at, &drop)| (at - start, drop)).collect(),
        alphas: batch.exit_alphas.capture(start..end),
        scales,
        fades,
        colors,
        matched,
        slides,
        dims,
        cuts,
        sweeps,
        outer: stage(|s| s.clips.last().copied()),
        saved: None,
        entered,
        ghosts: batch.marks.ghosts.iter().filter(|(span, _)| start <= span.start && span.end <= end).cloned().collect(),
        lifts: source.lifts,
    }
}

pub(super) fn keep_settled(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    commands: Range<usize>,
    alpha: f64,
    draw: impl FnOnce(&mut Batch<'_>) -> Result<(), Error>,
) -> Result<(), Error> {
    let leaving: Vec<_> = scene.exits.sources.iter().filter(|source| {
        source.start == commands.start && source.end == commands.end && source.entered.is_some()
            && source.scales.is_empty() && source.fades.is_empty() && source.colors.is_empty() && source.matched.is_empty() && source.lifted.is_empty()
    }).collect();
    if leaving.is_empty() {
        return Ok(());
    }
    let count = || stage(|s| s.frame.items.len());
    let (start, base, before) = (count(), batch.lenses.len(), batch.sources.len());
    let (arrivals, marks, wholes) = (batch.arrivals.len(), batch.marks.count(), batch.wholes.len());
    let keeps_wholes = std::mem::replace(&mut batch.keeps_wholes, true);
    unshown(batch, |batch| {
        let drawn = draw(batch);
        batch.keeps_wholes = keeps_wholes;
        drawn?;
        let end = count();
        if start < end {
            let nested: Vec<_> = batch.arrivals[arrivals..].iter().map(|(_, slot, child)| (*slot - start, child.clone())).collect();
            let marked = |source| Marked { arrivals: nested.clone(), slides: slides(batch, marks, scene, source, start..end), dims: dims(batch, marks, source, &(start..end)), cuts: moving_cuts(batch, marks, scene, source, start..end), ..Marked::default() };
            let mut kept: Vec<_> = leaving.iter().map(|source| captured(batch, scene, source, start..end, base, wholes..batch.wholes.len(), alpha, marked(source))).collect();
            preserve(&mut kept);
            batch.sources.truncate(before);
            batch.sources.extend(kept.into_iter().filter(|kept| kept.saved.is_some()));
        }
        Ok(())
    })
}

pub(super) fn keep(batch: &mut Batch<'_>, draw: impl FnOnce(&mut Batch<'_>) -> Result<(), Error>) -> Result<(), Error> {
    let before = batch.sources.len();
    unshown(batch, |batch| {
        draw(batch)?;
        preserve(&mut batch.sources[before..]);
        let kept = batch.sources.split_off(before);
        batch.sources.extend(kept.into_iter().filter(|kept| kept.saved.is_some()));
        Ok(())
    })
}

fn unshown(batch: &mut Batch<'_>, draw: impl FnOnce(&mut Batch<'_>) -> Result<(), Error>) -> Result<(), Error> {
    let start = stage(|s| s.frame.items.len());
    let (lenses, wholes, waves, stops) = (batch.lenses.len(), batch.wholes.len(), batch.waves.len(), batch.stops.len());
    let (arrivals, marks, joined, swaps) = (batch.arrivals.len(), batch.marks.count(), batch.joined.len(), batch.swapped.len());
    let sweeps = batch.sweeps.len();
    let bending = batch.bending.take();
    let drawn = draw(batch);
    batch.bending = bending;
    drawn?;
    batch.lenses.truncate(lenses);
    batch.wholes.truncate(wholes);
    batch.waves.truncate(waves);
    batch.stops.truncate(stops);
    batch.arrivals.truncate(arrivals);
    batch.marks.truncate(marks);
    batch.joined.truncate(joined);
    batch.swapped.truncate(swaps);
    batch.sweeps.truncate(sweeps);
    batch.exit_media.split_off(&start);
    forget_blurs(batch, start);
    batch.exit_paths.split_off(&start);
    batch.exit_drops.split_off(&start);
    batch.exit_alphas.truncate(start);
    super::swap_groups::rewind(start);
    Ok(())
}

pub(super) fn preserve(sources: &mut [Source]) {
    if !sources.iter().any(|source| source.saved.is_none()) {
        return;
    }
    let mut local = Recorded::default();
    let mut saved = Vec::new();
    stage(|s| {
        for (slot, source) in sources.iter().enumerate() {
            if source.saved.is_some() {
                continue;
            }
            let Some(items) = s.frame.items.get(source.items.clone()) else {
                continue;
            };
            let start = local.items.len();
            let stops = local.stops.len();
            let mut ok = true;
            for item in items {
                match copy_shape(&item.shape, &s.frame, &mut local, 0, Default::default(), 1.) {
                    Ok(shape) => local.items.push(Item {
                        clip: item.clip,
                        shape,
                        curve: item.curve,
                    }),
                    Err(_) => {
                        local.items.truncate(start);
                        local.stops.truncate(stops);
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                saved.push((slot, start..local.items.len()));
            }
        }
    });
    if saved.is_empty() {
        return;
    }
    let frame = Rc::new(local);
    for (slot, range) in saved {
        let source = &mut sources[slot];
        source.place(range.start);
        source.saved = Some(frame.clone());
    }
}

pub(super) fn join(sources: &mut Vec<Source>, first: usize, second: usize) {
    if first == second {
        return;
    }
    preserve(&mut sources[second..]);
    let below: Vec<_> = sources.drain(first..second).collect();
    for part in below.into_iter().filter(|part| part.saved.is_some()) {
        match sources[first..].iter_mut().find(|source| source.session == part.session && source.id == part.id) {
            Some(source) => source.join(part),
            None => sources.push(part),
        }
    }
}

pub(super) fn clipped(
    batch: &mut Batch<'_>,
    scene: &drawing::Scene,
    element: u32,
    body: Range<usize>,
    alpha: f64,
    draw: impl FnMut(&mut Batch<'_>, Range<usize>) -> Result<(), Error>,
) -> Result<(), Error> {
    if !scene.exits.samples.is_empty()
        && scene.exits.opens(body.start)
        && let Some(groups) = batch.previous
    {
        walk(batch, scene, body, alpha, draw)?;
        let (start, hosted): (_, Vec<u64>) = (stage(|s| s.frame.items.len()), scene.exits.samples.iter().filter(|sample| sample.host == Some(element)).map(|sample| sample.id).collect());
        let drawn = groups.draw(scene, batch, None, Some(alpha), |sample| sample.host == Some(element));
        let end = stage(|s| s.frame.items.len());
        if start < end {
            batch.marks.ghosts.push((start..end, hosted));
        }
        drawn
    } else {
        walk(batch, scene, body, alpha, draw)
    }
}

impl Groups {
    pub(super) fn include(&mut self, mut child: Self) {
        let refreshed: std::collections::HashSet<_> = child.previous.iter().map(|(src, _)| (src.session, src.id)).collect();
        self.previous.retain(|(src, _)| !refreshed.contains(&(src.session, src.id)));
        self.previous.append(&mut child.previous);
    }

    pub(super) fn texts(&self) -> impl Iterator<Item = u32> {
        self.previous
            .iter()
            .filter_map(|(source, record)| Some((record.items.get(source.items.clone())?, &source.blurs)))
            .flat_map(|(items, blurs)| items.iter().chain(blurs.iter().filter_map(|soft| soft.blur.picture.as_ref()).flat_map(|(_, content)| &content.items)))
            .filter_map(|item| super::text_handle(&item.shape))
    }

    pub(super) fn commit(&mut self, input: Input<'_>, next: &Scene, sources: Vec<Source>) {
        if let Input::Runtime(frame) = input {
            if frame.resources.hosted_pages().is_empty() {
                self.previous.retain(|(src, _)| frame.display.drawing().is_some_and(|scene| {
                    scene.session_id == src.session && scene.exits.samples.iter().any(|s| s.id == src.id)
                }));
            } else if !self.previous.is_empty() {
                fn collect(frame: RuntimeFrame<'_>, active: &mut std::collections::HashSet<(u64, u64)>, depth: usize) {
                    if let Some(scene) = frame.display.drawing() {
                        active.extend(scene.exits.samples.iter().map(|s| (scene.session_id, s.id)));
                    }
                    if depth < super::MAX_GROUP_DEPTH {
                        for child in frame.resources.hosted_pages() { collect(child.page, active, depth + 1); }
                    }
                }
                let mut active = std::collections::HashSet::new();
                collect(frame, &mut active, 0);
                self.previous.retain(|(src, _)| active.contains(&(src.session, src.id)));
            }
            self.previous.extend(sources.into_iter().filter_map(|mut src| {
                let frame = src.saved.take().or_else(|| next.frame.clone())?;
                Some((src, frame))
            }));
        } else {
            self.previous.clear();
        }
    }

    pub(super) fn submit(
        &self,
        frame: RuntimeFrame<'_>,
        batch: &mut Batch<'_>,
        clip: Option<Frame>,
    ) -> Result<(), Error> {
        let Some(scene) = frame.display.drawing() else {
            return if batch.draws_content() { runtime_batch::submit(frame, batch, clip) } else { Ok(()) };
        };
        self.layered(scene, frame, batch, clip)
    }

    fn layered(
        &self,
        scene: &drawing::Scene,
        frame: RuntimeFrame<'_>,
        batch: &mut Batch<'_>,
        clip: Option<Frame>,
    ) -> Result<(), Error> {
        runtime_batch::submit(frame, batch, clip)?;
        self.draw(scene, batch, None, None, |sample| sample.host.is_none())?;
        runtime_batch::front(frame, scene, batch)
    }

    pub(super) fn draw(
        &self,
        scene: &drawing::Scene,
        batch: &mut Batch<'_>,
        before: Option<usize>,
        alpha: Option<f64>,
        belongs: impl Fn(&drawing::ExitSample) -> bool,
    ) -> Result<(), Error> {
        self.draw_inside(scene, batch, before, alpha, None, &belongs)
    }

    fn draw_inside(
        &self,
        scene: &drawing::Scene,
        batch: &mut Batch<'_>,
        before: Option<usize>,
        alpha: Option<f64>,
        inside: Option<u64>,
        belongs: &dyn Fn(&drawing::ExitSample) -> bool,
    ) -> Result<(), Error> {
        for sample in scene
            .exits
            .samples
            .iter()
            .filter(|s| s.before == before && s.inside == inside && belongs(s))
        {
            let posed = |source: &Source| source.entered.map_or(sample.pose, |drawn| sample.pose.since(drawn));
            let space = batch.exit_space;
            if let Some(bending) = &mut batch.bending {
                let (rect, [across, down]) = (sample.frame, sample.anchor);
                let place = |from: Affine, pose: Pose| placed(from, pose, [rect.x + rect.width * across, rect.y + rect.height * down], space);
                let sources = || self.previous.iter().map(|(source, _)| source).filter(|source| source.session == scene.session_id && source.id == sample.id);
                let blur = sample.pose.blur_radius;
                if blur > 0. && bending.stop(place(Affine::IDENTITY, sample.pose).bounds(rect), 3. * blur * space.magnitude())
                    || sources().flat_map(|source| source.stops.iter().map(|&(area, reach)| (place(source.space, posed(source)), area, reach)))
                        .any(|(place, area, reach)| bending.stop(place.bounds(area), reach * place.magnitude()))
                {
                    return Ok(());
                }
            }
            for (source, record) in self
                .previous
                .iter()
                .filter(|(source, _)| source.session == scene.session_id && source.id == sample.id)
            {
                let pose = posed(source);
                let Some(items) = record.items.get(source.items.clone()) else {
                    continue;
                };
                let share = alpha.map_or(batch.pose.alpha / source.page_alpha, |alpha| alpha / source.alpha);
                let (boost, opacity) = ((pose.opacity * share).max(1.), (pose.opacity * share).min(1.));
                let geometry = sample.geometry.filter(|_| items.iter().all(|item| {
                    matches!(&item.shape, Shape::Image(image) if image.radii == Default::default() && covers(&item.clip, &item.shape))
                }));
                let first = source.slides.first().map(|(_, slide)| slide);
                let shown = || first.map_or(sample.frame, |slide| slide.motion.owner_frame(slide.part, sample.frame, slide.since, sample.time));
                let rect = geometry.map_or_else(shown, |geometry| geometry.frame);
                batch.spend(items.len())?;
                for (_, child) in &source.arrivals {
                    batch.spend(child.record.items.len())?;
                }
                for (_, sweep) in &source.sweeps {
                    batch.spend(sweep.record.items.len())?;
                }
                let (from, to) = (source.space, batch.exit_space);
                if geometry.is_some()
                    && [from, to] == [Affine::IDENTITY; 2]
                    && source.matched.is_empty()
                    && source.fades.is_empty()
                    && source.dims.is_empty()
                    && source.colors.is_empty()
                    && source.arrivals.is_empty()
                    && source.joined.is_empty()
                    && shadowed_image(batch, items, sample, opacity)
                {
                    continue;
                }
                let ([dx, dy], [across, down]) = (source.scroll_snap, sample.anchor);
                let [dx, dy] = geometry.map_or([dx, dy], |sample| {
                    [dx * sample.delta.a, dy * sample.delta.d]
                });
                let turn = placed(from, pose, [rect.x + rect.width * across, rect.y + rect.height * down], to);
                let is_even = even(turn);
                let near = |value: f64, goal: f64| if (value - goal).abs() < 1e-9 { goal } else { value };
                let size = near(turn.a, 1.);
                let x = near(turn.tx, 0.) + (batch.scroll_snap[0] - size * dx);
                let y = near(turn.ty, 0.) + (batch.scroll_snap[1] - size * dy);
                let blur = pose.blur_radius > 0.;
                let transformed = !is_even || x != 0. || y != 0. || size != 1.;
                let lens = |index: usize| source.lenses.iter().find(|kept| kept.at == index);
                let frosted = items.iter().any(|i| matches!(i.shape, Shape::Backdrop(_)));
                let masks = mask_parts(items);
                let direct = size == 1. || frosted || items.iter().any(|i| matches!(i.shape, Shape::Blend(..) | Shape::Pattern(_)));
                let whole = |index: usize| {
                    let at = source.wholes.partition_point(|whole| whole.items.end <= index);
                    source.wholes.get(at).filter(|whole| whole.items.contains(&index))
                };
                let is_plain = geometry.is_none() && sample.zoom.is_none() && source.scales.is_empty() && source.colors.is_empty() && source.slides.is_empty();
                let reaches_corner = transformed && is_even && batch.depth != 0 && {
                    let scale = stage(|s| f64::from(s.scale));
                    let reaches = |rect: Frame| {
                        let moved = Frame {
                            x: rect.x * size + x,
                            y: rect.y * size + y,
                            width: rect.width * size,
                            height: rect.height * size,
                        };
                        let area = loom_render::geometry::Edges::frame(moved).device(scale, false);
                        batch.clips[..batch.depth].iter().any(|clip| clip.reaches(area))
                    };
                    reaches(from.bounds(rect)) && !(is_plain && source.items.clone().zip(items).all(|(index, item)| match &item.shape {
                        Shape::Quad(bounds, ..) => whole(index).is_some() || !reaches(Frame {
                            x: f32::from(bounds.origin.x).into(),
                            y: f32::from(bounds.origin.y).into(),
                            width: f32::from(bounds.size.width).into(),
                            height: f32::from(bounds.size.height).into(),
                        }),
                        Shape::Text(..) | Shape::Shadow(..) => true,
                        _ => false,
                    }))
                };
                let placement = |delta: drawing::Affine| {
                    let shift = |by: f64, factor: f64, start: f64| by + (1. - factor) * start;
                    drawing::Affine { tx: shift(delta.tx * from.a, delta.a, from.tx), ty: shift(delta.ty * from.d, delta.d, from.ty), ..delta }
                };
                let reaches_corner = geometry.map_or(reaches_corner, |geometry| {
                    if batch.depth == 0 || !is_even { return false; }
                    let backing = stage(|s| f64::from(s.scale));
                    items.iter().any(|item| {
                        let Shape::Image(image) = &item.shape else { return false };
                        let bounds = placed_image(image.bounds, placement(geometry.delta));
                        let moved = Frame {
                            x: f64::from(f32::from(bounds.origin.x)) * size + x,
                            y: f64::from(f32::from(bounds.origin.y)) * size + y,
                            width: f64::from(f32::from(bounds.size.width)) * size,
                            height: f64::from(f32::from(bounds.size.height)) * size,
                        };
                        let area = loom_render::geometry::Edges::frame(moved).device(backing, false);
                        batch.clips[..batch.depth].iter().any(|clip| clip.reaches(area))
                    })
                });
                let scales = transformed
                    && is_even
                    && !reaches_corner
                    && items.iter().all(|i| match i.shape {
                    Shape::Quad(..) | Shape::Shadow(..) | Shape::Text(..) | Shape::Image(_) | Shape::Path(..) => true,
                    Shape::Group(group, _) => !matches!(group, crate::desktop::group::Group::Blur(_)),
                    Shape::Glass(_) => true,
                    ref shape => direct && shifts(shape),
                });
                let transformed = reaches_corner || (transformed && !scales);
                let nested = scene.exits.samples.iter().any(|inner| inner.inside == Some(sample.id));
                let (items, opacity) = match items.split_last() {
                    Some((Item { shape: Shape::Quad(_, _, super::super::Fill::FadeSheet { color, children }, ..), .. }, body))
                        if *children as usize == body.len() && !nested && scales && size == 1. && !transformed
                            && boost == 1. && is_plain && !blur && !frosted && source.fades.is_empty()
                            && source.matched.is_empty() && source.arrivals.is_empty() && source.joined.is_empty()
                            && source.sweeps.is_empty() =>
                    {
                        let closing = source.dimmed(source.items.end - 1, sample.time).1.unwrap_or(1.);
                        (body, opacity * f64::from(1. - color.a) * closing)
                    }
                    _ => (items, opacity),
                };
                if blur {
                    soft::loom_blur_begin();
                }
                let zoom = sample.zoom.filter(|(factor, _)| {
                    geometry.is_none() && *factor != 1. && !first.is_some_and(|slide| slide.motion.owner_scales(slide.part))
                        && items.iter().all(|i| {
                            matches!(i.shape, Shape::Quad(..) | Shape::Text(..) | Shape::Image(_))
                        })
                }).map(|(factor, [x, y])| (factor, from.apply(x, y).into()));
                let moved: Vec<_> = source.waves.iter().filter_map(|(at, wave)| {
                    let now = scene.waves_leaving.iter().find(|now| now.id == wave.id)?;
                    let path = now.paths.get(wave.layer)?;
                    Some((*at, path.and_then(|path| wave.outline(scene, path))))
                }).collect();
                let cuts_anew = scales && is_plain && batch.depth != 0;
                let (scale, by) = if scales { (size, [x, y]) } else { (1., [0.; 2]) };
                let sheets_here = sheets(items);
                let reads_below = blur || frosted || matches!(source.effects, Effects::Mix { .. }) || items.iter().any(super::layer::reads_below);
                let outer = if reads_below { usize::MAX } else { stage(|s| s.layering.fades.len()) };
                let standalone = source.arrivals.is_empty() && source.joined.is_empty() && source.sweeps.is_empty();
                let single_blur = standalone && matches!(items, [Item { shape: Shape::Image(draw), .. }]
                    if source.media.get(&0).is_some_and(|h| h.blur.is_some() && h.shows(draw)));
                let fading = !transformed && !frosted && opacity != 1.;
                // The fade of an exit that holds exits goes into the group that its view closes with, as one layer does in Swift.
                let folds = nested && fading && standalone && !single_blur
                    && matches!(items.last(), Some(Item { shape: Shape::Quad(_, _, super::super::Fill::FadeSheet { .. }, ..), .. }));
                let fold = if folds { opacity } else { 1. };
                let closes_over = nested && fading && standalone && !single_blur
                    && matches!(items.last(), Some(Item { shape: Shape::Group(crate::desktop::group::Group::Over(_), _), .. }));
                // What the exits that this view hosts drew into it stays out when they go on inside its exit.
                let frozen: Vec<Range<usize>> = source.ghosts.iter().map(|(span, _)| span.clone()).collect();
                let next_blur = std::cell::Cell::new(0);
                let begun = std::cell::RefCell::new(vec![None; source.cuts.len()]);
                let mut part = |batch: &mut Batch<'_>, span: Range<usize>, opacity: f64, swept: Option<&Sweep>| {
                    let (items, record) = swept.map_or((items, record), |sweep| (&sweep.record.items[..], &sweep.record));
                    let has_edge = batch.has_edge || swept.is_some() || source.lifts;
                    let repositions = scales || geometry.is_some();
                    let seen = stage(|s| s.visible_clip(None)).filter(|_| repositions || transformed || has_edge);
                    if (repositions || transformed || has_edge) && seen.is_none() {
                        return Ok(false);
                    }
                    let has_skipped = !scene.exits.skipped.is_empty()
                        && !source.matched.is_empty()
                        && scene.exits.skipped.iter().any(|&(id, _)| id == sample.id);
                    let mut child_scales = source.scales.iter().peekable();
                    let mut fades = source.fades.iter().peekable();
                    let mut slides = source.slides.iter().peekable();
                    let mut arrivals = source.arrivals.iter().filter(|(at, _)| swept.is_none() && span.contains(at)).peekable();
                    let mut next_media = 0;
                    let mut picture_at = |image: &super::media::Draw, local: usize| {
                        if local < next_media {
                            return None;
                        }
                        let (&at, hosted) = source.media.range(next_media..=local).find(|(_, hosted)| hosted.shows(image))?;
                        next_media = at + 1;
                        Some(hosted)
                    };
                    let blur_at = |shape: &Shape, local: usize| {
                        let left = source.blurs.get(next_blur.get()..)?;
                        let found = left.iter().position(|soft| soft.at <= local && soft.blur.shows(shape))?;
                        next_blur.set(next_blur.get() + found + 1);
                        Some((&left[found], left[found].change(sample.time, from)))
                    };
                    let inner = swept.map(|_| sheets(items));
                    let sheets = inner.as_ref().unwrap_or(&sheets_here);
                    let device = stage(|s| f64::from(s.scale));
                    let turns = source.cuts.iter().filter(|_| geometry.is_none() && swept.is_none()).filter_map(|(items, cut, slide)| {
                        cut.corners(items, slide.as_ref().map(|slide| slide.at(sample.time, from)), device, (scale, by))
                    });
                    let corners: Vec<_> = turns.map(|corners| (corners.round(zoom, scale, by), corners)).collect();
                    let moves = source.cuts.iter().any(|(_, cut, slide)| cut.round.is_some() && slide.is_some());
                    let mut remaining = if swept.is_some() { 0..items.len() } else { span.clone() };
                    while let Some((drop, factor, clip, curve)) = stage(|s| {
                        for at in remaining.by_ref() {
                            let local = if swept.is_some() { (span.start + at).min(span.end - 1) } else { at };
                            let index = source.items.start + local;
                            for (begun, (round, corners)) in begun.borrow_mut().iter_mut().zip(&corners).rev().filter(|(_, (_, corners))| corners.is_open) {
                                if corners.items.end <= index && let Some(start) = begun.take() {
                                    round.apply(s, start);
                                }
                            }
                            for (begun, (_, corners)) in begun.borrow_mut().iter_mut().zip(&corners) {
                                if corners.items.start == index {
                                    *begun = Some(s.frame.items.len());
                                }
                            }
                            if swept.is_none() && frozen.iter().any(|span| span.contains(&(source.items.start + local))) {
                                continue;
                            }
                            let opening = sheets.iter().filter(|sheet| sheet.start == at).count();
                            let mut opened = 0;
                            let mut open = |s: &mut super::Stage, count: usize| {
                                while opened < count.min(opening) {
                                    if !s.open_fade() {
                                        return Err(Error::Effect);
                                    }
                                    opened += 1;
                                }
                                Ok(())
                            };
                            while let Some((_, child)) = arrivals.next_if(|(at, _)| *at == local) {
                                open(s, child.sheets)?;
                                child.replay(s, sample.time, opacity, scale, by)?;
                            }
                            open(s, opening)?;
                            let Some(item) = items.get(at) else { break };
                            if corners.iter().any(|(_, corners)| corners.closes_with(index)) {
                                continue;
                            }
                            let held_by = corners.iter().rev().find_map(|(_, corners)| corners.clip(index)).unwrap_or(item.clip);
                            if let Some((opacity, _)) = sheet(item) {
                                let closing = source.dimmed(index, sample.time).1.unwrap_or(1.);
                                let opacity = (f64::from(opacity) * closing * fold).clamp(0., 1.) as f32;
                                s.close(opacity, batch.keeps_wholes, outer, |_| Some(crate::desktop::group::Group::Over(opacity)));
                                continue;
                            }
                            if has_skipped
                                && source.matched.iter().any(|(span, element)| {
                                    span.contains(&index)
                                        && scene.exits.skipped.contains(&(sample.id, *element))
                                })
                            {
                                continue;
                            }
                            while fades.peek().is_some_and(|(span, _)| span.end <= index) {
                                fades.next();
                            }
                            let fade = fades
                                .peek()
                                .filter(|(span, _)| span.contains(&index))
                                .map_or(1., |(_, track)| f64::from(track.factor(sample.time)));
                            let (open, closing) = if source.dims.is_empty() { (1., None) } else { source.dimmed(index, sample.time) };
                            let mut fade = fade * open;
                            while slides.peek().is_some_and(|(span, _)| span.end <= index) {
                                slides.next();
                            }
                            let movement = slides.peek().filter(|(span, _)| geometry.is_none() && span.contains(&index));
                            let slid = movement.map(|(_, slide)| slide.at(sample.time, from));
                            let masks_only = masks.iter().any(|part| part.contains(&local));
                            let is_inside = (slid.is_some() || moves) && corners.iter().any(|(_, corners)| corners.items.contains(&index));
                            let is_recut = !masks_only && is_inside;
                            let uncut = is_recut.then(|| source.uncut.partition_point(|whole| whole.items.end <= index));
                            let uncut = uncut.and_then(|at| source.uncut.get(at)).filter(|whole| whole.items.contains(&index));
                            if uncut.is_some_and(|whole| whole.items.start != index) {
                                continue;
                            }
                            let blurred = if geometry.is_none() { blur_at(&item.shape, local) } else { None };
                            let held = match (blurred, uncut.and_then(|whole| whole.clips.1)) {
                                (Some((soft, _)), _) => soft.blur.clip,
                                (None, clip) => clip.unwrap_or(held_by),
                            };
                            let moved_blur = blurred.and_then(|(soft, _)| soft.moved(sample.time, from));
                            let carried = moved_blur.as_ref().map_or(slid.unwrap_or_default(), |moved| moved.slid);
                            let own = source.clip(index, &held, carried, sample.time, f64::from(s.scale), (scale, by))
                                .filter(|_| geometry.is_none());
                            let within = own.unwrap_or_else(|| if repositions || transformed || source.lifts { source.freed(&held) } else { held });
                            if cuts_anew && !masks_only && let Some(whole) = whole(index) {
                                if index == whole.items.start {
                                    if let Some(inner) = &whole.inner {
                                        let place = |value: f32, axis: usize| (f64::from(value) * scale + by[axis]) as f32;
                                        let clip = stretched(inner, scale, place);
                                        let clip = s.clips.last().map_or(clip, |outer| outer.intersect(&clip));
                                        s.clips.push(clip);
                                    }
                                    let drawn = batch.quad(s, whole.placed(scale, by), whole.opacity * fade * opacity);
                                    if whole.inner.is_some() {
                                        s.clips.pop();
                                    }
                                    drawn?;
                                }
                                continue;
                            }
                            if scale != 1. && matches!(item.shape, Shape::Backdrop(_))
                                && let Some(drop) = source.drops.get(&local)
                                && let Some(seen) = &seen
                                && s.fades_part_by_part()
                            {
                                let place = |v: f32, axis: usize| (f64::from(v) * scale + by[axis]) as f32;
                                let clip = stretched(&within, scale, place).intersect(seen);
                                let factor = if masks_only { 1. } else { fade * opacity };
                                let mut drop = *drop;
                                if let Some(slid) = slid {
                                    slide_drop(&mut drop, slid);
                                }
                                return Ok(Some((drop, factor, clip, item.curve)));
                            }
                            let (mut shape, curve) = match uncut {
                                Some(whole) => whole.shape(batch, s)?,
                                None => (copy_shape(&item.shape, record, &mut s.frame, 0, Default::default(), 1.)?, item.curve),
                            };
                            if let Shape::Shadow(_, _, shadow) = &mut shape
                                && let Some((_, slide)) = movement
                                && let Some([x, y]) = slide.motion.shadow_offset(slide.part, sample.time)
                            {
                                let scale = from.magnitude();
                                shadow.offset = gpui::point(gpui::px((x * scale) as f32), gpui::px((y * scale) as f32));
                            }
                            if let Shape::Shadow(..) = &shape
                                && let Some((_, slide)) = movement
                                && let Some(share) = slide.motion.shade(slide.part, slide.since, sample.time)
                            {
                                fade *= share;
                            }
                            if let Some(closing) = closing && !close_faded(&mut shape, closing) {
                                fade *= closing;
                            }
                            let mut factor = if masks_only { 1. } else { fade * opacity };
                            if let Shape::Image(image) = &mut shape
                                && let Some(hosted) = picture_at(image, local)
                                && let Some(picture) = batch.runtime.and_then(|f| f.resources.grouped_media().iter()
                                    .find(|(owner, media)| *owner == sample.id && media.element == hosted.element)
                                    .and_then(|(_, media)| media.picture))
                                && let Some(data) = super::media::image_data(picture.handle, picture.time, hosted.place.size.width.into(), hosted.place.size.height.into(), picture.tint.unwrap_or(0), picture.grows, s.scale)
                            {
                                if let Some(blur) = &hosted.blur {
                                    let change = blurred.as_ref().map_or(0., |(_, change)| *change);
                                    if data.id != hosted.image || factor != 1. || change != 0. {
                                        let opacity = blur.opacity * factor as f32;
                                        let draw = super::media::Draw { bounds: blur.bounds, image: hosted.place, radii: blur.radii, opacity, data };
                                        let start = s.frame.items.len();
                                        s.frame.items.push(Item { clip: blur.clip, shape: Shape::Image(draw), curve: item.curve });
                                        if reblur(s, start, image, blur.sigma, change) {
                                            factor = 1.;
                                        }
                                    }
                                } else {
                                    image.data = data;
                                }
                            }
                            let mut is_placed = false;
                            if let Some((soft, change)) = blurred && soft.blur.shows(&shape) && let Some(moved) = moved_blur && let Shape::Image(image) = &mut shape {
                                let around: Vec<_> = source.cuts.iter().filter(|(items, ..)| items.contains(&index)).filter_map(|(items, cut, slide)| {
                                    Some(cut.corners(items, slide.as_ref().map(|slide| slide.at(sample.time, from)), device, HERE)?.round(None, 1., [0.; 2]))
                                }).collect();
                                is_placed = soft.blur.redraw_moved(batch, s, image, change, &moved, within, &around)?;
                                if is_placed && image.bounds.is_empty() {
                                    continue;
                                }
                            } else if let Some((Softened { blur, .. }, change)) = blurred && change != 0. && blur.shows(&shape) {
                                match &mut shape {
                                    Shape::Image(image) => blur.redraw(s, image, change),
                                    Shape::Group(crate::desktop::group::Group::Blur(radius), bounds) => {
                                        *radius = (*radius + change).max(0.);
                                        *bounds = bounds.dilate(gpui::px(crate::desktop::blur::REACH * change.max(0.)));
                                    }
                                    _ => {}
                                }
                            }
                            match moved.iter().find(|(at, _)| *at == index) {
                                Some((_, Some(outline))) => redraw(&mut shape, outline),
                                Some((_, None)) => continue,
                                None => {}
                            }
                            if !masks_only && let Some((_, track)) = source.colors.iter().find(|(span, _)| span.contains(&index)) {
                                recolor(&mut shape, |alpha| track.at(sample.time, alpha));
                            }
                            while child_scales.peek().is_some_and(|(span, _)| span.end <= index) {
                                child_scales.next();
                            }
                            if let Some((span, track)) = child_scales.peek()
                                && span.contains(&index)
                                && matches!(shape, Shape::Quad(..))
                                && let Some((factor, [x, y])) = track.sample(sample.time)
                                && factor != 1.
                            {
                                rescale(&mut shape, factor, from.apply(x, y).into());
                            }
                            if let Shape::Path(path, _) = &mut shape
                                && let Some((_, slide)) = movement
                                && let Some((trim, phase)) = slide.motion.line(slide.part, sample.time)
                                && let Some(line) = source.paths.get(&Rc::as_ptr(&path.contours)).filter(|line| matches!(line.source, OutlineSource::Line { .. }))
                            {
                                let Some(drawn) = line.retraced(s, trim, phase) else { continue };
                                *path = drawn;
                            }
                            if let Some(slid) = slid.filter(|_| !is_placed) {
                                if let Shape::Path(path, _) = &mut shape
                                    && let Some(drawing::Affine { a, b, c, d, tx, ty }) = slid.turn
                                    && swept.is_none() && slid.growth == [0.; 2] && slid.sides.is_none()
                                    && let Some(fill) = source.paths.get(&Rc::as_ptr(&path.contours))
                                    && matches!(fill.source, OutlineSource::Box(_))
                                {
                                    let by = Affine { tx: slid.by[0], ty: slid.by[1], ..Affine::IDENTITY };
                                    fill.placed(s, path, by.then(Affine { a, b, c, d, tx, ty }));
                                } else {
                                    slide(&mut shape, slid, within);
                                }
                                if slid.turn.is_some() && let Shape::Text(_, _, _, _, scale, zooms, ..) = &mut shape {
                                    *zooms = s.zooms(*scale);
                                }
                            }
                            if let (Some(own), Shape::Group(_, bounds), Shape::Group(_, region)) = (own, &item.shape, &mut shape) && *bounds == item.clip {
                                *region = own;
                            }
                            if let Some((factor, center)) = zoom {
                                rescale(&mut shape, factor, center);
                            }
                            if let Some(geometry) = geometry
                                && let Shape::Image(image) = &mut shape
                            {
                                image.bounds = placed_image(image.bounds, placement(geometry.delta));
                                image.image = placed_image(image.image, placement(geometry.delta));
                            }
                            if let Shape::Glass(ref mut glass) = shape {
                                let Some(kept) = lens(index) else { continue };
                                let factor = opacity * fade;
                                if factor != 1. || scales || slid.is_some() || kept.slides.iter().any(Option::is_some) {
                                    let shift = |pane: usize| {
                                        let around = kept.lens.union.as_ref().and_then(|union| union.panes.get(pane)).map_or(kept.lens.frame, |pane| pane.frame);
                                        let center = [around.x + around.width / 2., around.y + around.height / 2.].map(|side| side * kept.lens.zoom);
                                        let slid = shifted(match kept.slides.get(pane) {
                                            Some(slide) => slide.as_ref().map(|slide| slide.at(sample.time, from)),
                                            None => slid,
                                        }.unwrap_or_default(), center);
                                        [by[0] + slid[0] * scale, by[1] + slid[1] * scale]
                                    };
                                    let Some(bytes) = kept.lens.program_at(factor, scale, shift) else {
                                        continue;
                                    };
                                    *glass = crate::desktop::glass::Glass::with_content(&bytes)
                                        .ok_or(Error::Effect)?;
                                }
                            } else if factor != 1. {
                                if swept.is_some() {
                                    adjust_opacity(&mut shape, &mut s.frame.stops, factor);
                                } else {
                                    source.fade(local, &mut shape, &mut s.frame.stops, factor);
                                }
                            }
                            let around: Vec<_> = corners.iter().filter(|(_, corners)| is_recut && corners.items.contains(&index)).map(|(round, _)| *round).collect();
                            let fits = own.is_none() && uncut.is_none() && covers(&held_by, &item.shape);
                            let within_cuts = |seen: &gpui::Bounds<gpui::Pixels>| {
                                let held = source.cuts.iter().filter(|(items, ..)| items.contains(&index));
                                held.filter_map(|(_, cut, slide)| cut.area(slide.as_ref().map(|slide| slide.at(sample.time, from)), device, zoom, scale, by))
                                    .fold(*seen, |clip, area| clip.intersect(&area))
                            };
                            let mut clip = within;
                            if let Some(seen) = &seen && scales {
                                let place = |value: f32, axis: usize| (f64::from(value) * size + [x, y][axis]) as f32;
                                if let Shape::Quad(bounds, radii, ..) = &mut shape
                                    && let Some((_, frame)) = source.exact.iter().find(|(items, _)| items.contains(&index))
                                {
                                    let backing = f64::from(s.scale);
                                    let snapped = loom_render::clip::RoundedRect::pixels(super::BoxShape { frame: *frame, ..Default::default() }, backing).points(backing).frame;
                                    let near = |a: f32, b: f64| (f64::from(a) - b).abs() < 1e-3;
                                    if near(bounds.origin.x.into(), snapped.x) && near(bounds.origin.y.into(), snapped.y)
                                        && near(bounds.size.width.into(), snapped.width) && near(bounds.size.height.into(), snapped.height)
                                        && snapped.width > 0. && snapped.height > 0.
                                    {
                                        let (was, now) = (snapped.width.min(snapped.height) as f32 / 2., frame.width.min(frame.height) as f32 / 2.);
                                        let clamped = |r: gpui::Pixels| f32::from(r) >= was - 1e-3;
                                        *bounds = gpui::Bounds {
                                            origin: gpui::point(gpui::px(frame.x as f32), gpui::px(frame.y as f32)),
                                            size: gpui::size(gpui::px(frame.width as f32), gpui::px(frame.height as f32)),
                                        };
                                        for corner in [&mut radii.top_left, &mut radii.top_right, &mut radii.bottom_right, &mut radii.bottom_left] {
                                            if clamped(*corner) {
                                                *corner = gpui::px(now);
                                            }
                                        }
                                    }
                                }
                                if let Shape::Path(path, _) = &mut shape
                                    && slid.is_none() && swept.is_none()
                                    && let Some(fill) = source.paths.get(&Rc::as_ptr(&path.contours))
                                    && matches!(fill.source, OutlineSource::Vector { .. })
                                {
                                    fill.placed(s, path, Affine { a: size, d: size, tx: x, ty: y, ..Affine::IDENTITY });
                                } else {
                                    stretch(&mut shape, size, place);
                                }
                                if let Shape::Text(_, _, _, _, scale, zooms, ..) = &mut shape {
                                    *zooms = s.zooms(*scale);
                                }
                                clip = if geometry.is_some() || fits { if is_recut { within_cuts(seen) } else { *seen } } else { stretched(&clip, size, place).intersect(seen) };
                            } else if fits && is_recut && let Some(visible) = s.visible_clip(None) {
                                clip = within_cuts(&visible);
                            } else if let Some(seen) = &seen {
                                clip = if geometry.is_some() || transformed && fits { *seen } else { clip.intersect(seen) };
                            }
                            if scales && let Shape::Group(_, bounds) = &mut shape {
                                *bounds = super::layer::whole_pixels(*bounds, s.scale).intersect(seen.as_ref().unwrap_or(bounds));
                                clip = *bounds;
                            }
                            if blurred.is_some() && let Shape::Group(crate::desktop::group::Group::Blur(radius), bounds) = &mut shape {
                                let content = opener(&s.frame.items).and_then(|at| super::layer::covered(&s.frame.items[at + 1..]));
                                let area = content.map_or(within, |(content, _)| content.dilate(gpui::px(crate::desktop::blur::REACH * *radius)));
                                let mut region = super::layer::whole_pixels(area, s.scale).intersect(&within);
                                if !transformed && let Some(visible) = s.visible_clip(None) {
                                    region = region.intersect(&visible);
                                }
                                if !region.is_empty() {
                                    (*bounds, clip) = (region, region);
                                    keep_region(&mut s.frame.items, region);
                                }
                            }
                            if !scales && is_inside && slid.is_some() && blurred.is_none()
                                && let Shape::Group(group, bounds) = &mut shape
                                && group.reads() == 1
                                && let Some(visible) = s.visible_clip(None)
                            {
                                let region = super::layer::whole_pixels(bounds.intersect(&within_cuts(&visible)), s.scale).intersect(&visible);
                                if !region.is_empty() {
                                    (*bounds, clip) = (region, region);
                                    keep_region(&mut s.frame.items, region);
                                }
                            }
                            if let Shape::Path(outline, _) = &mut shape
                                && slid.and_then(|slid| slid.sides).is_some_and(|sides| sides.rests())
                            {
                                rest_on_pixels(outline, f64::from(s.scale));
                            }
                            if let Shape::Path(outline, _) = &shape {
                                s.layers.record(s.keeps_steps(&outline.area), s.frame.items.len(), &outline.contours);
                            }
                            let drawn = Item { clip, shape, curve };
                            if !recut(batch, s, &drawn, &around, transformed)? {
                                s.frame.items.push(drawn);
                            }
                        }
                        Ok::<_, Error>(None)
                    })? {
                        let (at, pending) = stage(|s| (s.frame.items.len(), std::mem::replace(&mut s.curve, curve)));
                        let drawn = drop.replay(scale, by, factor);
                        stage(|s| {
                            s.curve = pending;
                            if let Some(item) = s.frame.items.get_mut(at) {
                                item.clip = clip;
                            }
                        });
                        if !drawn {
                            return Err(Error::Effect);
                        }
                    }
                    Ok(true)
                };
                let start = stage(|s| s.frame.items.len());
                let mut replay = |batch: &mut Batch<'_>, opacity: f64| {
                    next_blur.set(0);
                    begun.borrow_mut().fill(None);
                    for lens in &source.joined {
                        if let Some(bytes) = lens.program_at(opacity, scale, |_| by) {
                            crate::desktop::glass::loom_glass(bytes.as_slice().into());
                        }
                    }
                    let mut at = 0;
                    for (place, sweep) in &source.sweeps {
                        let [start, end] = [place.start, place.end].map(|index| index - source.items.start);
                        let is_drawn = part(batch, at..start, opacity, None)?;
                        for _ in sheets_here.iter().filter(|sheet| is_drawn && sheet.start == start && sheet.end >= end) {
                            if !super::layer::loom_fade_begin() {
                                return Err(Error::Effect);
                            }
                        }
                        let drawn_blurs = next_blur.get();
                        for (strip, share) in sweep.strips(sweep.band(sample.time), scale, by) {
                            next_blur.set(drawn_blurs);
                            let [x, y, w, h] = super::placement(strip);
                            super::super::loom_clip_push(x, y, w, h);
                            let drawn = part(batch, start..end, opacity * share, Some(sweep));
                            super::super::loom_clip_pop();
                            drawn?;
                        }
                        at = end;
                    }
                    let last = items.len();
                    if at < last && nested {
                        let closes = matches!(items.last(), Some(Item { shape: Shape::Group(crate::desktop::group::Group::Over(_) | crate::desktop::group::Group::Mix(..), _) | Shape::Quad(_, _, super::super::Fill::FadeSheet { .. }, ..), .. }));
                        let cut = if closes { last - 1 } else { last };
                        part(batch, at..cut, opacity, None)?;
                        self.draw_inside(scene, batch, None, None, Some(sample.id), &|_| true)?;
                        part(batch, cut..last + 1, opacity, None)?;
                    } else {
                        part(batch, at..last + 1, opacity, None)?;
                    }
                    if scales && !masks.is_empty() {
                        stage(|s| {
                            if let Some(&clip) = s.clips.last() {
                                fit_mask_groups(&mut s.frame.items[start..], clip, s.scale);
                            }
                        });
                    }
                    Ok::<_, Error>(())
                };
                use crate::desktop::group::Group;
                let mix = match source.effects {
                    Effects::Mix { index, linear } if fading && standalone => Some((index, linear)),
                    _ => None,
                };
                if mix.is_some() && matches!(items.last().map(|item| &item.shape), Some(Shape::Group(Group::Mix(..), _))) {
                    replay(batch, 1.)?;
                    stage(|s| {
                        if let Some(item) = s.frame.items[start..].last_mut() && matches!(item.shape, Shape::Group(Group::Mix(..), _)) {
                            close_faded(&mut item.shape, opacity);
                        }
                    });
                } else if folds || closes_over {
                    // The exit's own fade goes into the group that the view closes with, as one layer does in Swift.
                    replay(batch, 1.)?;
                    if closes_over {
                        stage(|s| {
                            if let Some(item) = s.frame.items[start..].last_mut() && matches!(item.shape, Shape::Group(Group::Over(_), _)) {
                                close_faded(&mut item.shape, opacity);
                            }
                        });
                    }
                } else if fading && (single_blur || super::layer::loom_fade_begin()) {
                    if !single_blur {
                        replay(batch, 1.)?;
                    }
                    if single_blur || !end_fade(start, mix, opacity as f32) {
                        replay(batch, opacity)?;
                        #[cfg(feature = "capture")]
                        if let Some(frame) = batch.runtime {
                            for (owner, media) in frame.resources.grouped_media() {
                                if *owner == sample.id && media.picture.is_none() {
                                    batch.swapped_media.push(media.source.clone());
                                }
                            }
                        }
                    }
                } else {
                    if transformed && !soft::loom_turn_begin() {
                        return Err(Error::Effect);
                    }
                    replay(batch, if transformed { boost } else { boost * opacity })?;
                }
                if transformed {
                    if batch.depth != 0 {
                        let scale = stage(|s| f64::from(s.scale));
                        for clip in &batch.clips[..batch.depth] {
                            let shape = clip.points(scale);
                            let [x, y, w, h] = super::placement(shape.frame);
                            let [a, b, c, d] = shape.radii;
                            soft::loom_turn_clip(x, y, w, h, a, b, c, d);
                        }
                    }
                    if is_even {
                        soft::loom_turn_end(size as f32, 0., 0., size as f32, x as f32, y as f32, opacity as f32);
                    } else {
                        turned_layer(batch, start, turn, opacity, matches!(source.effects, Effects::Plain))?;
                    }
                }
                if blur {
                    soft::loom_blur_end((pose.blur_radius * to.a) as f32);
                }
            }
        }
        Ok(())
    }
}

fn end_fade(start: usize, mix: Option<(u8, bool)>, opacity: f32) -> bool {
    if let Some((index, linear)) = mix && stage(|s| {
        let items = &mut s.frame.items[start..];
        if !items.iter().all(|item| matches!(item.shape, Shape::Blend(..) | Shape::Quad(..) | Shape::Shadow(..))) {
            return false;
        }
        let mut blended = false;
        for item in items {
            if let Shape::Blend(_, bounds, radii, fill) = item.shape {
                item.shape = Shape::Quad(bounds, radii, fill, Default::default(), Default::default());
                blended = true;
            }
        }
        blended
    }) {
        super::layer::loom_mix_end(u32::from(index), linear, opacity)
    } else {
        super::layer::loom_fade_end(opacity)
    }
}

fn placed(from: Affine, pose: Pose, [x, y]: [f64; 2], to: Affine) -> Affine {
    let inner = from.inverse().unwrap_or(Affine::IDENTITY);
    let pose = Affine {
        a: pose.scale,
        d: pose.scale,
        tx: pose.offset.x + (1. - pose.scale) * x,
        ty: pose.offset.y + (1. - pose.scale) * y,
        ..Affine::IDENTITY
    };
    inner.then(pose).then(to)
}

fn turned_layer(batch: &mut Batch<'_>, start: usize, turn: Affine, opacity: f64, plain_pictures: bool) -> Result<(), Error> {
    use super::super::Fill;
    enum Piece {
        Quad(super::Quad),
        Path(Outline, gpui::Hsla),
        Image(super::media::Draw),
    }
    let packed = |color: gpui::Hsla| u32::from(gpui::Rgba::from(color));
    let pieces: Vec<_> = stage(|s| {
        let items = s.frame.items.get(start..).unwrap_or_default().iter();
        items.filter_map(|item| match &item.shape {
            Shape::Quad(bounds, radii, Fill::Solid(color), edges, border) => {
                let [x, y, width, height] = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(|v| f64::from(f32::from(v)));
                let radii = [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left].map(f32::from);
                Some(Piece::Quad(super::Quad {
                    shape: super::BoxShape { frame: Frame { x, y, width, height }, radii, ..Default::default() },
                    color: packed(*color),
                    border: edges.top.into(),
                    border_color: packed(*border),
                    ..Default::default()
                }))
            }
            Shape::Path(outline, Fill::Solid(color)) => Some(Piece::Path(outline.clone(), *color)),
            Shape::Image(image) if plain_pictures && turn.straight() && image.radii == Default::default() && covers(&item.clip, &item.shape) => {
                let at = drawing::Affine { tx: turn.tx, ty: turn.ty, ..drawing::Affine::scaled(turn.a, turn.d) };
                Some(Piece::Image(super::media::Draw {
                    bounds: placed_image(image.bounds, at),
                    image: placed_image(image.image, at),
                    radii: image.radii,
                    opacity: image.opacity * opacity as f32,
                    data: image.data.clone(),
                }))
            }
            _ => None,
        }).collect()
    });
    let [a, b, c, d, x, y] = [turn.a, turn.b, turn.c, turn.d, turn.tx, turn.ty].map(|v| v as f32);
    if soft::loom_turn_end(a, b, c, d, x, y, opacity as f32) {
        return Ok(());
    }
    for piece in pieces {
        match piece {
            Piece::Quad(quad) => batch.exact_quad(quad, turn, opacity)?,
            Piece::Path(path, color) => turned_path(&path, turn, super::faded(packed(color), opacity)),
            Piece::Image(draw) => stage(|s| s.push(Some(draw.bounds), Shape::Image(draw))),
        }
    }
    Ok(())
}

fn turned_path(path: &Outline, turn: Affine, color: u32) {
    let point = |x: f32, y: f32| {
        let (x, y) = turn.apply(x.into(), y.into());
        [x as f32, y as f32]
    };
    loom_path_begin();
    let size = turn.magnitude() as f32;
    stage(|s| {
        s.steps.extend(path.contours.steps.iter().map(|step| match *step {
            Step::Move(x, y) => {
                let [x, y] = point(x, y);
                Step::Move(x, y)
            }
            Step::Line(x, y) => {
                let [x, y] = point(x, y);
                Step::Line(x, y)
            }
            Step::Cubic([a, b, c, d, x, y]) => {
                let ([a, b], [c, d], [x, y]) = (point(a, b), point(c, d), point(x, y));
                Step::Cubic([a, b, c, d, x, y])
            }
            Step::Close => Step::Close,
        }));
        s.dash.extend(path.contours.dash.iter().map(|dash| dash * size));
    });
    match path.contours.style {
        PathStyleKey::Fill(even_odd) => super::super::loom_path_fill(color, even_odd),
        PathStyleKey::Stroke { width, cap, join, miter } => {
            super::super::loom_path_miter(f32::from_bits(miter));
            super::super::loom_path_stroke(color, f32::from_bits(width) * size, cap, join);
        }
    }
}

fn shadowed_image(batch: &Batch<'_>, items: &[Item], sample: &drawing::ExitSample, opacity: f64) -> bool {
    let [item] = items else { return false };
    let Shape::Image(image) = &item.shape else { return false };
    let Some(geometry) = sample.geometry else { return false };
    let Some(shadow) = geometry.shadow else { return false };
    let color = loom_render::runtime::packed(shadow.color, 1.);
    let [x, y] = batch.scroll_snap;
    let t = geometry.placed.then(drawing::Affine::moved(x, y));
    if color & 255 == 0 || sample.pose.scale != 1. || sample.pose.blur_radius != 0.
        || image.bounds != image.image || image.opacity != 1.
    {
        return false;
    }
    let paint = |[x, y, w, h]: [f32; 4], scale: f64, opacity: f64| {
        super::super::loom_shadow(
            x, y, w, h, 0., 0., 0., 0.,
            (shadow.offset[0] * scale) as f32,
            (shadow.offset[1] * scale) as f32,
            (shadow.radius * scale) as f32, 0., false,
            loom_render::runtime::packed(shadow.color, opacity),
        );
        let bounds = super::super::rect(x, y, w, h);
        let mut draw = crate::desktop::media::Draw::whole(bounds, image.data.clone());
        draw.opacity = opacity as f32;
        stage(|s| s.push(Some(bounds), Shape::Image(draw)));
    };
    if (t.a - t.d).abs() <= t.a * 1e-4 {
        let frame = t.bounds(shadow.frame);
        let frame = [frame.x + sample.pose.offset.x, frame.y + sample.pose.offset.y, frame.width, frame.height].map(|v| v as f32);
        let magnitude = (t.a * t.d).sqrt();
        if opacity != 1. && super::layer::loom_fade_begin() {
            paint(frame, magnitude, 1.);
            if super::layer::loom_fade_end(opacity as f32) {
                return true;
            }
        }
        paint(frame, magnitude, opacity);
        return true;
    }
    let detail = (t.a * t.d).sqrt().max(t.a.max(t.d).min(1.));
    let raster = ((detail * 16.).round() / 16.).max(1. / 16.);
    let frame = shadow.frame;
    if !soft::loom_turn_begin() {
        return false;
    }
    paint([frame.x, frame.y, frame.width, frame.height].map(|v| (v * raster) as f32), raster, 1.);
    let scale = stage(|s| f64::from(s.scale));
    for clip in &batch.clips[..batch.depth] {
        let shape = clip.points(scale);
        let [x, y, w, h] = super::placement(shape.frame);
        let [a, b, c, d] = shape.radii;
        soft::loom_turn_clip(x, y, w, h, a, b, c, d);
    }
    soft::loom_turn_end(
        (t.a / raster) as f32, 0., 0., (t.d / raster) as f32,
        (t.tx + sample.pose.offset.x) as f32,
        (t.ty + sample.pose.offset.y) as f32,
        opacity as f32,
    )
}

fn fit_mask_groups(items: &mut [Item], clip: gpui::Bounds<gpui::Pixels>, scale: f32) {
    use crate::desktop::group::{Group, MAX_DEPTH};
    type Area = gpui::Bounds<gpui::Pixels>;
    let include = |total: &mut Option<Area>, area: Area| {
        if !area.is_empty() {
            *total = Some(total.map_or(area, |prior| prior.union(&area)));
        }
    };
    #[derive(Clone, Copy, Default)]
    struct Kept {
        start: usize,
        ink: Option<Area>,
        extra: Option<Area>,
    }
    let mut open = [Kept::default(); 2 * MAX_DEPTH];
    let mut depth = 0usize;
    for at in 0..items.len() {
        let Shape::Group(group, bounds) = items[at].shape else {
            if let Some(kept) = open[..depth].last_mut()
                && let Some(area) = super::layer::drawn(&items[at])
            {
                include(&mut kept.ink, area.intersect(&clip));
            }
            continue;
        };
        if matches!(group, Group::Keep { .. }) {
            let Some(slot) = open.get_mut(depth) else { return };
            *slot = Kept { start: at, ..Default::default() };
            depth += 1;
            continue;
        }
        let Some(base) = depth.checked_sub(group.reads()) else { return };
        let mut extra = None;
        if group == Group::Mask && let Some(area) = open[depth - 1].ink && !area.is_contained_within(&bounds) {
            include(&mut extra, super::layer::whole_pixels(area, scale).intersect(&clip));
        }
        for index in base..depth {
            let kept = open[index];
            if let Some(area) = kept.extra {
                include(&mut extra, area);
            }
            if base != 0 && let Some(area) = kept.ink {
                include(&mut open[base - 1].ink, area);
            }
        }
        if let Some(area) = extra {
            for index in open[base..depth].iter().map(|part| part.start).chain([at]) {
                let item = &mut items[index];
                if let Shape::Group(_, bounds) = &mut item.shape {
                    *bounds = bounds.union(&area);
                    item.clip = *bounds;
                }
            }
            if base != 0 {
                include(&mut open[base - 1].extra, area);
            }
        }
        depth = base;
    }
}

fn mask_parts(items: &[Item]) -> Vec<Range<usize>> {
    use crate::desktop::group::Group;
    let (mut open, mut parts) = (Vec::new(), Vec::new());
    for (at, item) in items.iter().enumerate() {
        let Shape::Group(group, _) = item.shape else { continue };
        if matches!(group, Group::Keep { .. }) {
            open.push(at);
        } else {
            let last = open.last().copied();
            open.truncate(open.len().saturating_sub(group.reads()));
            parts.extend(last.filter(|_| group == Group::Mask).map(|start| start..at));
        }
    }
    parts
}

impl Source {
    fn freed(&self, clip: &gpui::Bounds<gpui::Pixels>) -> gpui::Bounds<gpui::Pixels> {
        let Some(outer) = &self.outer else { return *clip };
        let (outer, mut kept) = (sides(outer), sides(clip));
        for (at, side) in kept.iter_mut().enumerate().filter(|(at, side)| (outer[*at] - **side).abs() < 1e-3) {
            *side = if at < 2 { -1e6 } else { 1e6 };
        }
        let [left, top, right, bottom] = kept.map(gpui::px);
        gpui::Bounds::from_corners(gpui::point(left, top), gpui::point(right, bottom))
    }

    fn clip(&self, index: usize, clip: &gpui::Bounds<gpui::Pixels>, slid: drawing::Slid, time: f64, scale: f64, place: Place) -> Option<gpui::Bounds<gpui::Pixels>> {
        let mut kept = sides(clip);
        let cuts: Vec<_> = self.cuts.iter().filter(|(span, cut, _)| span.contains(&index) && cut.holds(kept, scale)).collect();
        cuts.iter().find(|(.., slide)| slide.is_some())?;
        let is_near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let outer = sides(&cuts[0].1.outer);
        for (at, side) in kept.iter_mut().enumerate() {
            if cuts.iter().any(|(_, cut, _)| is_near(cut.sides(Default::default(), scale)[at], *side)) {
                *side = outer[at];
            } else if !is_near(outer[at], *side) {
                *side += slid.by[at % 2] as f32;
                if let Some((factor, by)) = zoomed(slid) {
                    *side = (f64::from(*side) * factor + by[at % 2]) as f32;
                }
            }
        }
        for (_, cut, slide) in &cuts {
            let now = cut.sides_in(slide.as_ref().map(|slide| slide.at(time, self.space)).unwrap_or_default(), scale, slide.as_ref().map_or(HERE, |_| place));
            kept = std::array::from_fn(|at| if at < 2 { kept[at].max(now[at]) } else { kept[at].min(now[at]) });
        }
        let [left, top, right, bottom] = kept.map(gpui::px);
        Some(gpui::Bounds::from_corners(gpui::point(left, top), gpui::point(right.max(left), bottom.max(top))))
    }
}

impl Slide {
    fn at(&self, time: f64, space: Affine) -> drawing::Slid {
        let slid = self.motion.moved(self.part, self.since, time, !self.stays);
        let size = space.a;
        let by = slid.by.map(|side| side * size);
        let turn = slid.turn.map(|t| drawing::Affine {
            tx: t.tx * size + space.tx - space.tx * t.a - space.ty * t.c,
            ty: t.ty * size + space.ty - space.tx * t.b - space.ty * t.d,
            ..t
        });
        if !self.grows {
            return drawing::Slid { by, turn, ..Default::default() };
        }
        drawing::Slid {
            by,
            growth: slid.growth.map(|side| side * size),
            radii: slid.radii.map(|radii| radii.map(|corners| corners.map(|radius| radius * size))),
            sides: slid.sides.map(|sides| sides.scaled([size; 2])),
            turn,
            edge: slid.edge.map(|edge| edge.scaled(size)),
            blur: slid.blur * size,
        }
    }
}

fn zoomed(slid: drawing::Slid) -> Option<(f64, [f64; 2])> {
    let drawing::Affine { a, b, c, d, tx, ty } = slid.turn?;
    (b.abs() < 1e-9 && c.abs() < 1e-9 && (a - d).abs() < 1e-9 && a >= 0.).then_some((a, [tx, ty]))
}

fn shifted(slid: drawing::Slid, [x, y]: [f64; 2]) -> [f64; 2] {
    let by = drawing::Affine::moved(x + slid.by[0], y + slid.by[1]);
    let by = slid.turn.map_or(by, |turn| by.then(turn));
    [by.tx - x, by.ty - y]
}

fn lean(turned: &Rc<crate::desktop::turn::Turned>, slid: drawing::Slid, clip: gpui::Bounds<gpui::Pixels>) -> Rc<crate::desktop::turn::Turned> {
    let t = slid.turn.unwrap_or_else(|| drawing::Affine::moved(0., 0.));
    let turn = drawing::Affine::moved(slid.by[0], slid.by[1]).then(t);
    let place = turned.place.then([turn.a, turn.b, turn.c, turn.d, turn.tx, turn.ty].map(|v| v as f32));
    Rc::new(crate::desktop::turn::Turned::new(turned.id, place, turned.picture.clone(), turned.clips.clone(), turned.opacity, clip))
}

fn slide(shape: &mut Shape, slid: drawing::Slid, clip: gpui::Bounds<gpui::Pixels>) {
    if let Shape::Turned(turned) = shape {
        if slid.growth == [0.; 2] {
            *turned = lean(turned, slid, clip);
        }
        return;
    }
    if !shifts(shape) {
        return;
    }
    stretch(shape, 1., |value, axis| (f64::from(value) + slid.by[axis]) as f32);
    let grow = |bounds: &mut gpui::Bounds<gpui::Pixels>, radii: &mut gpui::Corners<gpui::Pixels>| {
        let size = [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)));
        let corners = [&mut radii.top_left, &mut radii.top_right, &mut radii.bottom_right, &mut radii.bottom_left];
        let ([width, height], grown) = grown(slid, size, corners.each_ref().map(|radius| f64::from(f32::from(**radius))));
        bounds.size = gpui::size(gpui::px(width as f32), gpui::px(height as f32));
        for (radius, grown) in corners.into_iter().zip(grown) {
            *radius = gpui::px(grown as f32);
        }
    };
    match shape {
        Shape::Quad(bounds, radii, ..) | Shape::Blend(_, bounds, radii, _) | Shape::Shadow(bounds, radii, _) => grow(bounds, radii),
        Shape::Backdrop(drop) => grow(&mut drop.bounds, &mut drop.radii),
        Shape::Image(image) => {
            if image.image == image.bounds {
                grow(&mut image.image, &mut image.radii.clone());
            }
            grow(&mut image.bounds, &mut image.radii);
        }
        Shape::Path(outline, _) => {
            if let Some(sides) = slid.sides {
                slide_sides(outline, sides);
            }
        }
        _ => {}
    }
    if let Some(edge) = slid.edge {
        line(shape, edge);
    }
    if let Some((factor, by)) = zoomed(slid) {
        stretch(shape, factor, |value, axis| (f64::from(value) * factor + by[axis]) as f32);
        if let Shape::Group(crate::desktop::group::Group::Blur(radius), _) = shape {
            *radius *= factor as f32;
        }
    } else if let Some(drawing::Affine { a, b, c, d, tx, ty }) = slid.turn {
        swing(shape, Affine { a, b, c, d, tx, ty });
    }
}

fn opener(items: &[Item]) -> Option<usize> {
    use crate::desktop::group::Group;
    let mut inner = 0;
    for (at, item) in items.iter().enumerate().rev() {
        match &item.shape {
            Shape::Group(Group::Keep { .. }, _) if inner == 0 => return Some(at),
            Shape::Group(Group::Keep { .. }, _) => inner -= 1,
            Shape::Group(group, _) => inner += group.reads(),
            _ => {}
        }
    }
    None
}

fn keep_region(items: &mut [Item], region: gpui::Bounds<gpui::Pixels>) {
    if let Some(at) = opener(items) && let Item { shape: Shape::Group(_, bounds), clip, .. } = &mut items[at] {
        (*bounds, *clip) = (region, region);
    }
}

fn line(shape: &mut Shape, edge: drawing::SlidEdge) {
    use super::super::Fill;
    let colored = |old: &mut gpui::Hsla| if let Some(color) = edge.color(f64::from(old.a)) {
        *old = gpui::rgba(loom_render::runtime::packed(color, 1.)).into();
    };
    match shape {
        Shape::Quad(_, _, _, edges, color) if *edges != Default::default() => {
            for side in [&mut edges.top, &mut edges.right, &mut edges.bottom, &mut edges.left] {
                *side = gpui::px((f64::from(f32::from(*side)) + edge.growth).max(0.) as f32);
            }
            colored(color);
        }
        Shape::Quad(_, _, Fill::Solid(color), ..) => colored(color),
        Shape::Path(outline, Fill::Solid(color)) => {
            colored(color);
            if edge.growth != 0. && !restroke(outline, edge.growth) {
                color.a = 0.;
            }
        }
        Shape::Masked(inner, _) => line(inner, edge),
        _ => {}
    }
}

fn restroke(outline: &mut Outline, wider: f64) -> bool {
    let PathStyleKey::Stroke { width, cap, join, miter } = outline.contours.style else { return true };
    let width = f64::from(f32::from_bits(width)) + wider;
    if width <= 0. {
        return false;
    }
    let steps = &outline.contours.steps;
    let (Some(&Step::Move(x, y)), Some(Step::Close)) = (steps.first(), steps.last()) else { return true };
    let ahead = steps.iter().filter_map(|step| match *step {
        Step::Line(x, y) | Step::Cubic([x, y, ..]) => Some([x, y]),
        _ => None,
    }).map(|to| [f64::from(to[0] - x), f64::from(to[1] - y)]).find(|[x, y]| x.hypot(*y) > 0.01);
    let Some([along, down]) = ahead else { return true };
    let (sin, cos) = down.atan2(along).sin_cos();
    let from = Affine { a: cos, b: sin, c: -sin, d: cos, tx: 0., ty: 0. };
    let to = Affine { b: -sin, c: sin, ..from };
    let flat = turned_steps(steps, to);
    let ends: Vec<_> = flat.iter().filter_map(|step| match *step {
        Step::Move(x, y) | Step::Line(x, y) | Step::Cubic([.., x, y]) => Some([x, y].map(f64::from)),
        Step::Close => None,
    }).collect();
    let [left, top, right, bottom] = ends.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |[left, top, right, bottom], &[x, y]| {
        [left.min(x), top.min(y), right.max(x), bottom.max(y)]
    });
    if (right - left).min(bottom - top) <= wider {
        return false;
    }
    let ([across, down], half) = ([left + right, top + bottom].map(|both| both / 2.), wider / 2.);
    let corner = |is_right: bool, is_low: bool| {
        let [x, y] = [if is_right { right } else { left }, if is_low { bottom } else { top }];
        let on_edge = ends.iter().filter(|end| (end[1] - y).abs() < 0.01).map(|end| (end[0] - x).abs());
        let radius = on_edge.fold(f64::MAX, f64::min).min((right - left).min(bottom - top) / 2.);
        ([x, y], if radius < 0.01 { 0. } else { radius })
    };
    let corners = [corner(false, false), corner(true, false), corner(false, true), corner(true, true)];
    let moved = |x: f32, y: f32| {
        let point = [x, y].map(f64::from);
        let far = [point[0] > across, point[1] > down];
        let (tip, radius) = corners[usize::from(far[0]) + 2 * usize::from(far[1])];
        let shrunk = if radius > 0. { (radius - half).max(0.) } else { 0. };
        [0, 1].map(|axis| {
            let inward = if far[axis] { -1. } else { 1. };
            let center = tip[axis] + inward * radius;
            let factor = if radius > 0. { shrunk / radius } else { 0. };
            (tip[axis] + inward * (half + shrunk) + (point[axis] - center) * factor) as f32
        })
    };
    let steps = turned_steps(&placed_steps(&flat, moved), from);
    let style = PathStyleKey::Stroke { width: (width as f32).to_bits(), cap, join, miter };
    outline.area = outline.area.dilate(gpui::px(wider.max(0.) as f32));
    outline.key = path_key(style, &outline.contours.dash, &steps);
    outline.contours = Contours::new(style, &steps, &outline.contours.dash);
    true
}

fn turned_steps(steps: &[Step], turn: Affine) -> Vec<Step> {
    placed_steps(steps, |x, y| {
        let (x, y) = turn.apply(x.into(), y.into());
        [x as f32, y as f32]
    })
}

fn placed_steps(steps: &[Step], point: impl Fn(f32, f32) -> [f32; 2]) -> Vec<Step> {
    steps.iter().map(|step| match *step {
        Step::Move(x, y) => { let [x, y] = point(x, y); Step::Move(x, y) }
        Step::Line(x, y) => { let [x, y] = point(x, y); Step::Line(x, y) }
        Step::Cubic([a, b, c, d, x, y]) => {
            let [[a, b], [c, d], [x, y]] = [point(a, b), point(c, d), point(x, y)];
            Step::Cubic([a, b, c, d, x, y])
        }
        Step::Close => Step::Close,
    }).collect()
}

fn swing(shape: &mut Shape, turn: Affine) {
    let placed = |bounds: &mut gpui::Bounds<gpui::Pixels>| {
        let [left, top, right, bottom] = sides(bounds).map(f64::from);
        let Frame { x, y, width, height } = turn.bounds(Frame { x: left, y: top, width: right - left, height: bottom - top });
        *bounds = gpui::bounds(gpui::point(gpui::px(x as f32), gpui::px(y as f32)), gpui::size(gpui::px(width as f32), gpui::px(height as f32)));
    };
    match shape {
        Shape::Path(outline, _) => {
            let steps = turned_steps(&outline.contours.steps, turn);
            let factor = (turn.a * turn.d - turn.b * turn.c).abs().sqrt();
            placed(&mut outline.bounds);
            placed(&mut outline.area);
            restyle(outline, factor, &steps);
        }
        Shape::Quad(bounds, ..) if turn.b.abs() < 1e-9 && turn.c.abs() < 1e-9 => placed(bounds),
        Shape::Image(image) => {
            placed(&mut image.bounds);
            placed(&mut image.image);
        }
        Shape::Group(_, bounds) => placed(bounds),
        Shape::Masked(inner, clips) => {
            swing(inner, turn);
            let moved = clips.iter().map(|clip| {
                let mut clip = *clip;
                placed(&mut clip);
                clip
            }).collect();
            *clips = moved;
        }
        _ => {}
    }
}

fn restyle(outline: &mut Outline, factor: f64, steps: &[Step]) {
    let dash: Vec<_> = outline.contours.dash.iter().map(|dash| dash * factor as f32).collect();
    let style = match outline.contours.style {
        PathStyleKey::Stroke { width, cap, join, miter } => {
            PathStyleKey::Stroke { width: (f32::from_bits(width) * factor as f32).to_bits(), cap, join, miter }
        }
        fill => fill,
    };
    outline.key = path_key(style, &dash, steps);
    outline.contours = Contours::new(style, steps, &dash);
}

fn slide_sides(outline: &mut Outline, sides: drawing::SlidSides) {
    let mut steps = outline.contours.steps.to_vec();
    let starts: Vec<_> = (0..steps.len()).filter(|&at| matches!(steps[at], Step::Move(..))).collect();
    for (side, &start) in starts.iter().enumerate() {
        let Some([x, y, width, height]) = sides.get(side) else { return };
        let end = starts.get(side + 1).copied().unwrap_or(steps.len());
        let Step::Move(left, top) = steps[start] else { return };
        for step in &mut steps[start..end] {
            *step = placed_step(*step, &|value, axis| {
                let (first, by, growth) = if axis == 0 { (left, x, width) } else { (top, y, height) };
                (f64::from(value) + by + if value > first { growth } else { 0. }) as f32
            });
        }
    }
    redraw_steps(outline, &steps);
}

fn rest_on_pixels(outline: &mut Outline, scale: f64) {
    let mut steps = outline.contours.steps.to_vec();
    for side in steps.chunk_by_mut(|_, next| !matches!(next, Step::Move(..))) {
        let [left, top, right, bottom] = reached(side).map(f64::from);
        let on = loom_render::geometry::Edges { left, top, right, bottom }.device(scale, false);
        for step in side {
            *step = placed_step(*step, &|value, axis| {
                let (first, start, end) = if axis == 0 { (left, on.left, on.right) } else { (top, on.top, on.bottom) };
                (if f64::from(value) > first { end } else { start } / scale) as f32
            });
        }
    }
    redraw_steps(outline, &steps);
}

fn reached(steps: &[Step]) -> [f32; 4] {
    let points = steps.iter().filter_map(|step| match *step {
        Step::Move(x, y) | Step::Line(x, y) => Some([x, y]),
        _ => None,
    });
    points.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |edges, [x, y]| {
        [edges[0].min(x), edges[1].min(y), edges[2].max(x), edges[3].max(y)]
    })
}

fn redraw_steps(outline: &mut Outline, steps: &[Step]) {
    let style = outline.contours.style;
    let [left, top, right, bottom] = reached(steps);
    let bounds = gpui::Bounds::from_corners(gpui::point(gpui::px(left), gpui::px(top)), gpui::point(gpui::px(right), gpui::px(bottom)));
    (outline.bounds, outline.area) = (bounds, bounds);
    outline.key = path_key(style, &[], steps);
    outline.contours = Contours::new(style, steps, &[]);
}

fn slide_drop(drop: &mut super::scene_batch::Frost, slid: drawing::Slid) {
    let own = &mut drop.own;
    let ([width, height], radii) = grown(slid, [own.frame.width, own.frame.height], own.radii.map(f64::from));
    own.frame = Frame { x: own.frame.x + slid.by[0], y: own.frame.y + slid.by[1], width, height };
    own.radii = radii.map(|radius| radius as _);
    if let Some((factor, [x, y])) = zoomed(slid) {
        own.frame = Frame { x: own.frame.x * factor + x, y: own.frame.y * factor + y, width: width * factor, height: height * factor };
        own.radii = own.radii.map(|radius| (f64::from(radius) * factor) as _);
        (drop.edge, drop.blur) = (drop.edge * factor, drop.blur * factor);
    }
}

fn grown(slid: drawing::Slid, size: [f64; 2], radii: [f64; 4]) -> ([f64; 2], [f64; 4]) {
    let Some([before, after]) = slid.radii else {
        return (size, radii);
    };
    let grown = [0, 1].map(|axis| (size[axis] + slid.growth[axis]).max(0.));
    let [old, new] = [size, grown].map(|[width, height]| width.min(height) / 2.);
    let round = |at: usize| if (radii[at] - before[at].min(old)).abs() < 1e-3 { after[at].min(new).max(0.) } else { radii[at] };
    (grown, std::array::from_fn(round))
}

fn rescale(shape: &mut Shape, factor: f64, center: [f64; 2]) {
    stretch(shape, factor, |value, axis| {
        (center[axis] + (f64::from(value) - center[axis]) * factor) as f32
    });
}

pub(super) fn outline_key(shape: &Shape) -> Option<u64> {
    match shape {
        Shape::Path(outline, _) => Some(outline.key),
        Shape::Masked(inner, _) => outline_key(inner),
        _ => None,
    }
}

fn recolor(shape: &mut Shape, color: impl Fn(f64) -> loom_render::runtime::Rgba) {
    use super::super::Fill;
    match shape {
        Shape::Quad(_, _, Fill::Solid(old), ..) | Shape::Path(_, Fill::Solid(old)) | Shape::Blend(.., Fill::Solid(old)) => {
            *old = gpui::rgba(loom_render::runtime::packed(color(f64::from(old.a)), 1.)).into();
        }
        Shape::Masked(inner, _) => recolor(inner, color),
        _ => {}
    }
}

fn redraw(shape: &mut Shape, outline: &Outline) {
    match shape {
        Shape::Path(old, _) => *old = outline.clone(),
        Shape::Masked(inner, _) => redraw(inner, outline),
        _ => {}
    }
}

fn shifts(shape: &Shape) -> bool {
    match shape {
        Shape::Masked(inner, _) => shifts(inner),
        Shape::Quad(..) | Shape::Text(..) | Shape::Image(_) | Shape::Shadow(..) | Shape::Backdrop(_) | Shape::Blend(..) | Shape::Pattern(_) | Shape::Group(..) | Shape::Path(..) => true,
        _ => false,
    }
}

fn covers(clip: &gpui::Bounds<gpui::Pixels>, shape: &Shape) -> bool {
    match shape {
        Shape::Quad(bounds, ..) => clip.intersect(bounds) == *bounds,
        Shape::Image(image) => clip.intersect(&image.bounds) == image.bounds,
        _ => false,
    }
}

fn placed_image(
    mut bounds: gpui::Bounds<gpui::Pixels>,
    placement: drawing::Affine,
) -> gpui::Bounds<gpui::Pixels> {
    bounds.origin.x =
        gpui::px((f64::from(f32::from(bounds.origin.x)) * placement.a + placement.tx) as f32);
    bounds.origin.y =
        gpui::px((f64::from(f32::from(bounds.origin.y)) * placement.d + placement.ty) as f32);
    bounds.size.width *= placement.a as f32;
    bounds.size.height *= placement.d as f32;
    bounds
}

fn stretched(
    bounds: &gpui::Bounds<gpui::Pixels>,
    factor: f64,
    place: impl Fn(f32, usize) -> f32,
) -> gpui::Bounds<gpui::Pixels> {
    let mut bounds = *bounds;
    bounds.origin.x = gpui::px(place(bounds.origin.x.into(), 0));
    bounds.origin.y = gpui::px(place(bounds.origin.y.into(), 1));
    bounds.size.width *= factor as f32;
    bounds.size.height *= factor as f32;
    bounds
}

fn stretch(shape: &mut Shape, factor: f64, place: impl Fn(f32, usize) -> f32) {
    stretch_by(shape, factor, &place);
}

fn stretch_by(shape: &mut Shape, factor: f64, place: &dyn Fn(f32, usize) -> f32) {
    use gpui::{Bounds, Pixels};
    let scaled = |bounds: &mut Bounds<Pixels>| *bounds = stretched(bounds, factor, place);
    match shape {
        Shape::Quad(bounds, radii, _, edges, _) => {
            scaled(bounds);
            *radii *= factor as f32;
            *edges *= factor as f32;
        }
        Shape::Image(image) => {
            scaled(&mut image.bounds);
            scaled(&mut image.image);
            image.radii *= factor as f32;
        }
        Shape::Shadow(bounds, radii, shadow) => {
            scaled(bounds);
            *radii *= factor as f32;
            shadow.offset.x *= factor as f32;
            shadow.offset.y *= factor as f32;
            shadow.blur_radius *= factor as f32;
            shadow.spread_radius *= factor as f32;
        }
        Shape::Group(_, bounds) => scaled(bounds),
        Shape::Blend(_, bounds, radii, _) => {
            scaled(bounds);
            *radii *= factor as f32;
        }
        Shape::Pattern(pattern) => {
            scaled(&mut pattern.bounds);
            scaled(&mut pattern.tile);
            pattern.radii *= factor as f32;
        }
        Shape::Backdrop(drop) => drop.place(stretched(&drop.bounds, factor, place), factor as f32, 1.),
        Shape::Path(outline, _) => {
            let steps: Vec<_> = outline.contours.steps.iter().map(|step| placed_step(*step, place)).collect();
            scaled(&mut outline.bounds);
            scaled(&mut outline.area);
            restyle(outline, factor, &steps);
        }
        Shape::Masked(inner, clips) => {
            stretch_by(inner, factor, place);
            *clips = clips.iter().map(|clip| stretched(clip, factor, place)).collect();
        }
        Shape::Text(_, _, x, baseline, scale, _, _, _) => {
            *x = place(*x, 0);
            *baseline = place(*baseline, 1);
            *scale = (f64::from(*scale) * factor) as f32;
        }
        _ => {}
    }
}

fn placed_step(step: Step, place: &dyn Fn(f32, usize) -> f32) -> Step {
    match step {
        Step::Move(x, y) => Step::Move(place(x, 0), place(y, 1)),
        Step::Line(x, y) => Step::Line(place(x, 0), place(y, 1)),
        Step::Cubic(points) => Step::Cubic(std::array::from_fn(|at| place(points[at], at % 2))),
        Step::Close => Step::Close,
    }
}

pub(super) fn adjust_opacity(
    shape: &mut Shape,
    stops: &mut [(f32, gpui::Hsla)],
    factor: f64,
) -> bool {
    use super::super::Fill;
    let adjust = |a: &mut f32| *a = (*a * factor as f32).clamp(0., 1.);
    let packed = |a: &mut f32| {
        let alpha = f64::from(*a * 255.) / 255.;
        *a = ((alpha * factor).clamp(0., 1.) * 255.).round() as f32 / 255.;
    };
    let adjust_fill = |fill: &mut Fill, stops: &mut [(f32, gpui::Hsla)]| match fill {
        Fill::Solid(color) => packed(&mut color.a),
        Fill::FadeSheet { color, .. } => {
            let mut color = *color;
            packed(&mut color.a);
            *fill = Fill::Solid(color);
        }
        Fill::Gradient { start, len, .. } => {
            let range = *start as usize..(*start as usize).saturating_add(usize::from(*len));
            if let Some(slice) = stops.get_mut(range) {
                for (_, color) in slice {
                    packed(&mut color.a);
                }
            }
        }
    };
    match shape {
        Shape::Quad(_, _, fill, _, border) => {
            adjust_fill(fill, stops);
            packed(&mut border.a);
        }
        Shape::Path(_, fill) | Shape::Blend(.., fill) => adjust_fill(fill, stops),
        Shape::Shadow(_, _, shadow) => packed(&mut shadow.color.a),
        Shape::Text(_, _, _, _, _, _, opacity, _) => adjust(opacity),
        Shape::Image(draw) => adjust(&mut draw.opacity),
        Shape::Pattern(pattern) => adjust(&mut pattern.opacity),
        Shape::Turned(turned) => adjust(&mut Rc::make_mut(turned).opacity),
        Shape::Backdrop(drop) => drop.place(drop.bounds, 1., factor as f32),
        Shape::Glass(glass) => return replay::fade_glass(glass, factor),
        Shape::Masked(inner, _) => return adjust_opacity(inner, stops, factor),
        _ => return false,
    }
    true
}

pub(super) fn copy_shape(
    shape: &Shape,
    old: &Recorded,
    next: &mut Recorded,
    depth: usize,
    by: gpui::Point<gpui::Pixels>,
    scale: f32,
) -> Result<Shape, Error> {
    if depth > super::MAX_GROUP_DEPTH {
        return Err(Error::Limit);
    }
    let still = by == Default::default();
    let mut valid = true;
    let copy_stops = |start: u32, len: u16| {
        let at = next.stops.len();
        let range = start as usize..(start as usize).saturating_add(len as usize);
        if let Some(stops) = old.stops.get(range)
            && at <= (u32::MAX - u32::from(len)) as usize
        {
            next.stops.extend_from_slice(stops);
        } else {
            valid = false;
        }
        at as u32
    };
    let copied = match shape {
        Shape::Glass(glass) => Shape::Glass(replay::place_glass(glass, by, scale).ok_or(Error::Effect)?),
        Shape::Turned(v) if still => Shape::Turned(v.clone()),
        Shape::Backdrop(v) if still => Shape::Backdrop(v.clone()),
        Shape::Specks(v) if still => Shape::Specks(v.clone()),
        Shape::Masked(value, clips) if still => Shape::Masked(
            Box::new(copy_shape(value, old, next, depth + 1, by, scale)?),
            clips.clone(),
        ),
        other => replay::moved(other, by, copy_stops).ok_or(Error::Effect)?,
    };
    valid.then_some(copied).ok_or(Error::Index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::group::Group;

    #[test]
    fn an_exit_keeps_one_alpha_inline_and_rebases_larger_ranges() {
        use std::mem::size_of;
        assert!(size_of::<Alphas>() <= size_of::<std::collections::BTreeMap<usize, Alpha>>());
        let mut alphas = Alphas::default();
        assert!(matches!(alphas.capture(0..8), Alphas::Empty));
        alphas.insert(6, Alpha::Fill(0.1));
        assert!(matches!(alphas, Alphas::One((Alpha::Fill(0.1), 6))));
        alphas.insert(6, Alpha::Shadow(0.3));
        assert!(matches!(alphas.capture(2..7), Alphas::One((Alpha::Shadow(0.3), 4))));
        alphas.insert(2, Alpha::Fill(0.7));
        alphas.insert(4, Alpha::Fill(0.4));
        alphas.insert(8, Alpha::Shadow(0.8));
        alphas.insert(4, Alpha::Fill(0.1));
        assert_eq!(alphas.len(), 4);
        let part = alphas.capture(3..8);
        assert_eq!(part.len(), 2);
        assert!(matches!(part.get(1), Some(Alpha::Fill(0.1))));
        assert!(matches!(part.get(3), Some(Alpha::Shadow(0.3))));
        assert!(part.get(5).is_none());
        let tail = alphas.take_from(4);
        assert!(matches!(alphas, Alphas::One((Alpha::Fill(0.7), 2))));
        assert_eq!(tail.len(), 3);
        assert!(matches!(tail.get(0), Some(Alpha::Fill(0.1))));
        assert!(matches!(tail.get(4), Some(Alpha::Shadow(0.8))));
        let mut joined = tail;
        joined.insert(6, Alpha::Fill(0.6));
        assert!(matches!(joined.get(4), Some(Alpha::Shadow(0.8))));
        joined.truncate(4);
        assert_eq!(joined.len(), 2);
        assert!(joined.get(4).is_none());
        alphas.truncate(2);
        assert!(matches!(alphas, Alphas::Empty));
    }

    #[test]
    fn a_path_moves_and_grows_with_the_element_that_leaves() {
        use super::super::super::Outline;
        use gpui::{Bounds, point, px, size};
        let stroke = |width: f32| PathStyleKey::Stroke { width: width.to_bits(), cap: 0, join: 0, miter: 10_f32.to_bits() };
        let outline = |style, steps: &[Step], dash: &[f32], bounds| Outline {
            contours: Contours::new(style, steps, dash), bounds, area: bounds, key: path_key(style, dash, steps),
        };
        let steps = [Step::Move(10., 20.), Step::Cubic([10., 20., 30., 20., 30., 40.]), Step::Line(10., 40.), Step::Close];
        let bounds = Bounds { origin: point(px(10.), px(20.)), size: size(px(20.), px(20.)) };
        let ink = super::super::super::Fill::Solid(gpui::black());
        let mut shape = Shape::Path(outline(stroke(2.), &steps, &[4.], bounds), ink);
        assert!(shifts(&shape));
        stretch(&mut shape, 0.5, |value, axis| value * 0.5 + [3., -5.][axis]);
        let steps = [Step::Move(8., 5.), Step::Cubic([8., 5., 18., 5., 18., 15.]), Step::Line(8., 15.), Step::Close];
        let bounds = Bounds { origin: point(px(8.), px(5.)), size: size(px(10.), px(10.)) };
        let Shape::Path(moved, _) = shape else { panic!() };
        assert!(moved == outline(stroke(1.), &steps, &[2.], bounds));
        assert!(moved.contours.steps == steps);
        assert_eq!((moved.bounds, moved.area), (bounds, bounds));
    }

    #[test]
    fn a_wallpaper_pattern_moves_grows_and_fades_with_the_view_that_leaves() {
        use super::super::super::Pattern;
        use super::super::rect;
        use crate::desktop::blend::Blend;
        use gpui::{Corners, EffectContents, EffectFormat, EffectImage, EffectTexture, point, px};
        let texture = EffectTexture { size: [1, 1], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
        let picture = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(vec![255; 4]) });
        let pattern = |bounds, tile, radius, opacity| {
            Shape::Pattern(Box::new(Pattern {
                blend: Blend::new(8, false).unwrap(),
                bounds,
                radii: Corners::all(px(radius)),
                tile,
                columns: 3,
                opacity,
                id: 1,
                picture: Rc::clone(&picture),
            }))
        };
        let shown = pattern(rect(10., 20., 200., 100.), rect(10., 20., 80., 100.), 8., 0.5);
        let mut next = Recorded::default();
        let mut leaving = copy_shape(&shown, &Recorded::default(), &mut next, 0, point(px(4.), px(6.)), 1.).unwrap();
        assert!(leaving == pattern(rect(14., 26., 200., 100.), rect(14., 26., 80., 100.), 8., 0.5));
        assert!(shifts(&leaving));
        stretch(&mut leaving, 0.5, |value, axis| value * 0.5 + [3., -5.][axis]);
        assert!(adjust_opacity(&mut leaving, &mut [], 0.5));
        assert!(leaving == pattern(rect(10., 8., 100., 50.), rect(10., 8., 40., 50.), 4., 0.25));
    }

    #[test]
    fn the_region_of_a_layer_moves_and_turns_with_its_view_and_covers_whole_pixels() {
        let bounds = gpui::bounds(gpui::point(gpui::px(0.), gpui::px(0.)), gpui::size(gpui::px(100.), gpui::px(100.)));
        let cut = |is_layer| Cut { at: 0, items: 0..1, frame: Frame { x: 10., y: 20., width: 30., height: 10. }, radii: [0.; 4], outer: bounds, is_layer, round: None, opens: false };
        let moved = drawing::Slid { by: [2.25, 0.], ..Default::default() };
        let turned = drawing::Slid { turn: Some(drawing::Affine { a: 0., b: 1., c: -1., d: 0., tx: 50., ty: 0. }), ..Default::default() };
        assert_eq!(cut(true).sides(Default::default(), 2.), [9.5, 19.5, 40.5, 30.5]);
        assert_eq!(cut(true).sides(moved, 2.), [11.5, 19.5, 42.5, 30.5]);
        assert_eq!(cut(true).sides(turned, 2.), [19.5, 9.5, 30.5, 40.5]);
        assert_eq!(cut(false).sides(moved, 2.), [12.25, 20., 42.25, 30.]);
        assert_eq!(cut(false).sides(turned, 2.), [10., 20., 40., 30.]);
    }

    #[test]
    fn a_replayed_mask_grows_only_to_its_visible_stencil() {
        use super::super::rect;
        let old = rect(10., 20., 40., 6.);
        let viewport = rect(0., 0., 320., 40.);
        let group = |kind| Item { clip: old, shape: Shape::Group(kind, old), curve: Default::default() };
        let keep = || group(Group::Keep { clears: true });
        let stencil = |area| Item {
            clip: area,
            shape: Shape::Quad(area, Default::default(),
                super::super::super::Fill::Solid(gpui::black()), Default::default(), Default::default()),
            curve: Default::default(),
        };
        for (area, visible) in [
            (rect(10., 20., 40., 30.), rect(10., 20., 40., 20.)),
            (rect(100., 70., 10., 10.), old),
        ] {
            let mut items = [
                keep(), group(Group::Blur(2.)),
                keep(), group(Group::Keep { clears: false }),
                group(Group::Keep { clears: false }), keep(), stencil(area), group(Group::Mask),
                keep(), stencil(old), group(Group::Mask), group(Group::Over(0.5)),
                keep(), group(Group::Over(0.5)),
            ];
            fit_mask_groups(&mut items, viewport, 1.);
            for (at, item) in items.iter().enumerate() {
                let Shape::Group(_, area) = item.shape else { continue };
                let expected = if (2..12).contains(&at) { visible } else { old };
                assert_eq!((area, item.clip), (expected, expected), "at {at}");
            }
        }
    }

    #[test]
    fn only_the_stencil_of_a_mask_keeps_its_opacity() {
        let bounds = gpui::Bounds::default();
        let keep = Group::Keep { clears: true };
        let items = |groups: &[Option<Group>]| -> Vec<Item> {
            let quad = || Shape::Quad(bounds, Default::default(), super::super::super::Fill::Solid(Default::default()), Default::default(), Default::default());
            let shape = |group: &Option<Group>| group.map_or_else(quad, |group| Shape::Group(group, bounds));
            groups.iter().map(|group| Item { clip: bounds, shape: shape(group), curve: Default::default() }).collect()
        };
        assert!(mask_parts(&items(&[None, Some(keep), None, Some(Group::Over(0.5))])).is_empty());
        assert_eq!(mask_parts(&items(&[Some(keep), None, Some(keep), None, Some(Group::Mask), None])), [2..4]);
        let nested = [Some(keep), Some(keep), None, Some(Group::Over(1.)), Some(keep), None, Some(Group::Mask)];
        assert_eq!(mask_parts(&items(&nested)), [4..6]);
        assert!(mask_parts(&items(&[Some(Group::Mask)])).is_empty());
    }

    #[test]
    fn replay_rounds_packed_alpha_only_after_applying_the_exit_opacity() {
        use super::super::super::Fill;
        let replay = |alpha, opacity| {
            let mut quad = Shape::Quad(
                Default::default(),
                Default::default(),
                Fill::Solid(gpui::Hsla { a: alpha, ..gpui::white() }),
                Default::default(),
                Default::default(),
            );
            assert!(adjust_opacity(&mut quad, &mut [], opacity));
            let Shape::Quad(_, _, Fill::Solid(fill), ..) = quad else { panic!() };
            fill.a
        };
        let below_half = 0.49999999999999956;
        assert_eq!(replay(1., below_half), 127. / 255.);
        assert_eq!(replay(51. / 255., below_half), 25. / 255.);
        assert_eq!(replay(1., 0.5), 128. / 255.);
        assert_eq!(replay(22. / 255., 0.75), 16. / 255.);
    }

    #[test]
    fn replayed_gradients_share_the_cut_stop_limit() {
        let limit = 1 << 20;
        assert_eq!(gradient_start(limit - 2, 2), Ok((limit - 2) as u32));
        assert_eq!(gradient_start(limit - 1, 2), Err(Error::Limit));
        assert_eq!(gradient_start(usize::MAX, 1), Err(Error::Limit));
    }

    #[test]
    fn adjust_opacity_scales_gradient_stops_for_quads_and_paths() {
        use super::super::super::Fill;
        let mut stops = vec![
            (0., gpui::Hsla { h: 0., s: 1., l: 0.5, a: 1. }),
            (1., gpui::Hsla { h: 0.5, s: 1., l: 0.5, a: 0.5 }),
        ];
        let mut quad = Shape::Quad(
            Default::default(),
            Default::default(),
            Fill::Gradient { angle: 0., start: 0, len: 2 },
            Default::default(),
            gpui::Hsla { h: 0., s: 0., l: 0., a: 0.8 },
        );
        assert!(adjust_opacity(&mut quad, &mut stops, 0.5));
        assert_eq!(stops[0].1.a, 128. / 255.);
        assert_eq!(stops[1].1.a, 64. / 255.);
        let Shape::Quad(_, _, _, _, border) = quad else { panic!() };
        assert_eq!(border.a, 102. / 255.);
    }

    #[test]
    fn a_border_that_rests_lies_on_whole_pixels() {
        let style = PathStyleKey::Fill(false);
        let side = |x: f32, y: f32, right: f32, bottom: f32| [Step::Move(x, y), Step::Line(right, y), Step::Line(right, bottom), Step::Line(x, bottom), Step::Close];
        let steps = [side(0., 34., 200., 40.), side(0., 0., 4., 34.)].concat();
        let mut outline = super::super::super::Outline {
            key: path_key(style, &[], &steps),
            bounds: Default::default(),
            area: Default::default(),
            contours: Contours::new(style, &steps, &[]),
        };
        rest_on_pixels(&mut outline, 1.25);
        let on = [side(0., 33.6, 200., 40.), side(0., 0., 4., 33.6)].concat();
        assert!(outline.contours.steps[..] == on[..]);
    }

    #[test]
    fn recolor_changes_solid_fills_only() {
        use super::super::super::Fill;
        let blue = |alpha: f64| [0., 0., 1., alpha * 0.5];
        let shown = gpui::Hsla::from(gpui::rgba(0x0000ff80));
        let quad = |fill| Shape::Quad(Default::default(), Default::default(), fill, Default::default(), gpui::red());
        let mut plain = quad(Fill::Solid(gpui::red()));
        recolor(&mut plain, blue);
        assert!(matches!(plain, Shape::Quad(_, _, Fill::Solid(color), _, edge) if color == shown && edge == gpui::red()));
        let mut masked = Shape::Masked(Box::new(quad(Fill::Solid(gpui::red()))), Vec::new().into());
        recolor(&mut masked, blue);
        let Shape::Masked(inner, _) = masked else { panic!() };
        assert!(matches!(*inner, Shape::Quad(_, _, Fill::Solid(color), ..) if color == shown));
        let mut gradient = quad(Fill::Gradient { angle: 0., start: 0, len: 2 });
        recolor(&mut gradient, blue);
        assert!(matches!(gradient, Shape::Quad(_, _, Fill::Gradient { len: 2, .. }, ..)));
    }

    #[test]
    fn a_wider_outline_of_a_border_stays_inside_its_box() {
        let traced = |[width, height]: [f64; 2], radius: f64, line: f64, turn: Affine| {
            let mut stroke = loom_render::stroke::Stroke::default();
            let half = line / 2.;
            let frame = Frame { x: 10. + half, y: 20. + half, width: width - line, height: height - line };
            loom_render::border::contour(&mut stroke, frame, [(radius - half).max(0.); 4], 0.5522847498);
            let (mut steps, mut points) = (Vec::new(), &stroke.points[..]);
            let mut take = |count: usize| {
                let (taken, rest) = points.split_at(count);
                points = rest;
                taken.to_vec()
            };
            for verb in &stroke.verbs {
                steps.push(match verb {
                    0 => { let to = take(2); Step::Move(to[0], to[1]) }
                    1 => { let to = take(2); Step::Line(to[0], to[1]) }
                    3 => Step::Cubic(take(6).try_into().unwrap()),
                    _ => Step::Close,
                });
            }
            let steps = turned_steps(&steps, turn);
            let style = PathStyleKey::Stroke { width: (line as f32).to_bits(), cap: 0, join: 0, miter: 10f32.to_bits() };
            let bounds = super::super::rect(0., 0., 100., 100.);
            Outline { contours: Contours::new(style, &steps, &[]), bounds, area: bounds, key: path_key(style, &[], &steps) }
        };
        let flat = |step: &Step| match *step {
            Step::Move(x, y) | Step::Line(x, y) => vec![x, y],
            Step::Cubic(points) => points.to_vec(),
            Step::Close => Vec::new(),
        };
        for (size, radius) in [([44., 36.], 0.), ([40., 40.], 20.), ([20., 60.], 10.), ([60., 20.], 10.), ([44., 36.], 12.)] {
            for degrees in [0f64, 20., 45., 130.] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let turn = Affine { a: cos, b: sin, c: -sin, d: cos, tx: 5., ty: 7. };
                for (from, to) in [(2., 8.), (8., 2.)] {
                    let mut shown = traced(size, radius, from, turn);
                    assert!(super::restroke(&mut shown, to - from));
                    let wanted = traced(size, radius, to, turn);
                    assert!(shown.contours.style == wanted.contours.style);
                    let points = shown.contours.steps.iter().zip(&wanted.contours.steps).flat_map(|(shown, wanted)| flat(shown).into_iter().zip(flat(wanted)));
                    assert!(points.into_iter().all(|(shown, wanted)| (shown - wanted).abs() < 0.01), "{size:?} {degrees} {from} {to}");
                }
                assert!(!super::restroke(&mut traced(size, radius, 2., turn), -2.));
            }
        }
        let steps = [Step::Move(1., 0.), Step::Line(5., 0.), Step::Move(9., 0.), Step::Line(15., 0.), Step::Move(44., 3.), Step::Line(44., 9.)];
        let style = PathStyleKey::Stroke { width: 2f32.to_bits(), cap: 0, join: 0, miter: 10f32.to_bits() };
        let bounds = super::super::rect(0., 0., 44., 36.);
        let mut dashes = Outline { contours: Contours::new(style, &steps, &[]), bounds, area: bounds, key: path_key(style, &[], &steps) };
        assert!(super::restroke(&mut dashes, 6.));
        assert!(dashes.contours.steps == steps && dashes.contours.style == style);
        assert!(!super::restroke(&mut dashes, -2.));
    }

    #[test]
    fn a_blended_fill_moves_fades_and_changes_its_color_like_a_plain_one() {
        use super::super::super::{Blend, Fill};
        let blend = Blend::new(2, false).unwrap();
        let bounds = super::super::rect(1., 2., 4., 8.);
        let by = gpui::point(gpui::px(3.), gpui::px(5.));
        let blended = |fill| Shape::Blend(blend, bounds, Default::default(), fill);
        let old = Recorded { stops: vec![(0., gpui::red()), (1., gpui::blue())], ..Default::default() };
        let mut next = Recorded { stops: vec![(0., gpui::black())], ..Default::default() };
        let gradient = blended(Fill::Gradient { angle: 0., start: 0, len: 2 });
        let mut moved = copy_shape(&gradient, &old, &mut next, 0, by, 1.).unwrap();
        assert!(moved == Shape::Blend(blend, bounds + by, Default::default(), Fill::Gradient { angle: 0., start: 1, len: 2 }));
        assert!(adjust_opacity(&mut moved, &mut next.stops, 0.5));
        assert_eq!(next.stops.iter().map(|(_, ink)| ink.a).collect::<Vec<_>>(), [1., 128. / 255., 128. / 255.]);
        let mut solid = blended(Fill::Solid(gpui::red()));
        recolor(&mut solid, |alpha| [0., 0., 1., alpha * 0.5]);
        assert!(solid == blended(Fill::Solid(gpui::rgba(0x0000ff80).into())));
    }

    #[test]
    fn preserve_keeps_exit_items_when_stage_frame_is_mutated() {
        use super::super::super::{STAGE, begin, loom_quad, reset};
        use crate::desktop::media::tests::exclusive;
        let _guard = exclusive();
        reset();
        begin(super::super::rect(0., 0., 100., 100.), 1.);
        loom_quad(0., 0., 5., 5., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        loom_quad(10., 10., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        let t = loom_render::geometry::Affine::IDENTITY;
        let mut sources = vec![Source {
            session: 0,
            wholes: Vec::new(),
            uncut: Vec::new(),
            exact: Vec::new(),
            waves: vec![(1, Wave { id: 5, layer: 0, offset: [0.; 2], t, key: 9 })],
            space: Affine::IDENTITY,
            page_alpha: 1.,
            scroll_snap: [0.; 2],
            lenses: Vec::new(),
            joined: Vec::new(),
            alpha: 1.,
            id: 7,
            effects: Effects::Plain,
            stops: Vec::new(),
            items: 1..2,
            arrivals: Vec::new(),
            paths: Default::default(),
            drops: Default::default(),
            media: Default::default(),
            blurs: Vec::new(),
            alphas: Default::default(),
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: vec![(1..2, 42)],
            slides: vec![(1..2, Default::default())],
            dims: Vec::new(),
            cuts: Vec::new(),
            sweeps: Vec::new(),
            outer: None,
            saved: None,
            ghosts: Vec::new(),
            lifts: false,
            entered: None,
        }];
        preserve(&mut sources);
        STAGE.with_borrow_mut(|s| s.frame.items.clear());
        let saved = sources[0].saved.as_ref().unwrap();
        assert_eq!(sources[0].items, 0..1);
        assert_eq!(sources[0].matched, vec![(0..1, 42)]);
        assert_eq!(sources[0].waves[0].0, 0);
        assert_eq!(sources[0].slides[0].0, 0..1);
        assert_eq!(saved.items.len(), 1);
        reset();
    }

    fn replay_source(scroll_snap: [f64; 2]) -> Source {
        let source = Source {
            session: 0,
            wholes: Vec::new(),
            uncut: Vec::new(),
            exact: Vec::new(),
            waves: Vec::new(),
            colors: Vec::new(),
            space: Affine::IDENTITY,
            page_alpha: 1.,
            scroll_snap: [0.; 2],
            lenses: Vec::new(),
            arrivals: Vec::new(),
            paths: Default::default(),
            drops: Default::default(),
            media: Default::default(),
            blurs: Vec::new(),
            alphas: Default::default(),
            joined: Vec::new(),
            alpha: 1.,
            id: 42,
            effects: Effects::Plain,
            stops: Vec::new(),
            items: 0..1,
            scales: Vec::new(),
            fades: Vec::new(),
            matched: Vec::new(),
            slides: Vec::new(),
            dims: Vec::new(),
            cuts: Vec::new(),
            sweeps: Vec::new(),
            outer: None,
            saved: None,
            ghosts: Vec::new(),
            lifts: false,
            entered: None,
        };
        Source { scroll_snap, ..source }
    }

    #[test]
    fn the_focus_ring_is_drawn_after_the_content_that_leaves() {
        use super::super::super::{self as host, Fill};
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{Command, ExitSample, Scene as DrawingScene, Shell, Step as SceneStep, Stroke};
        let frame = Frame { x: 0., y: 0., width: 24., height: 24. };
        let bounds = rect(0., 0., 24., 24.);
        let red = gpui::red();
        let quad = Shape::Quad(bounds, Default::default(), Fill::Solid(red), Default::default(), Default::default());
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 64., 64.), 1.);
        host::stage(|s| s.frame.items.push(Item { clip: bounds, curve: Default::default(), shape: quad }));
        let recorded = host::end().frame.clone().unwrap();
        let groups = Groups { previous: vec![(replay_source([0.; 2]), recorded)] };
        let mut scene = DrawingScene::default();
        scene.exits.samples.push(ExitSample {
            id: 42,
            scope: None,
            host: None,
            inside: None,
            before: None,
            frame,
            anchor: [0.5; 2],
            pose: loom_render::motion::element_transition::Pose {
                offset: loom_render::motion::Point { x: 0., y: 0. },
                scale: 1.,
                opacity: 1.,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: None,
            time: 0.05,
        });
        let step = SceneStep::Border {
            shell: Shell { frame, radii: [6.; 4], smooth: false },
            stroke: Stroke {
                width: 2.,
                color: [0., 0., 1., 0.6],
                dash: Default::default(),
                phase: 0.,
                trim: None,
                cap: Default::default(),
                join: Default::default(),
            },
        };
        scene.commands.push(Command { element: 0, instance: 0, step });
        scene.front = 1;
        let display = loom_render::runtime::Display::default();
        let input = RuntimeFrame { display: &display, resources: &() };
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        super::super::scene_batch::page(&mut batch, input, &scene, loom_render::geometry::Affine::IDENTITY, 1.).unwrap();
        assert!(host::end().items().is_empty());
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        groups.layered(&scene, input, &mut batch, None).unwrap();
        let built = host::end();
        host::swap(&mut local);
        let leaves = |item: &Item| matches!(item.shape, Shape::Quad(_, _, Fill::Solid(ink), ..) if ink == red);
        let order: Vec<_> = built.items().iter().map(leaves).collect();
        assert_eq!(order, [true, false]);
    }

    #[test]
    fn a_replayed_image_removes_the_old_scroll_snap_at_its_new_scale() {
        use super::super::super as host;
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{
            Affine, ExitPlacementSample, ExitSample, Scene as DrawingScene,
        };
        use loom_render::motion::{Point, element_transition::Pose};

        let pixels = gpui::BgraImage::from_bgra(1, 1, vec![0, 0, 255, 255]).unwrap();
        let data = std::sync::Arc::new(gpui::RenderImage::from_frames([gpui::ImageFrame {
            image: pixels,
            delay: std::time::Duration::ZERO,
        }]));
        let old = [1.625, 2.375];
        let current = [2.25, 1.75];
        let old_position = Affine::moved(20. - old[0], 12. - old[1]);
        let current_position = Affine::moved(20. - current[0], 12. - current[1]);
        let placed = Affine::scaled(1.5, 0.75).then(current_position);
        let delta = old_position.inverse().unwrap().then(placed);
        let frame = current_position.bounds(Frame {
            x: 0.,
            y: 0.,
            width: 24.,
            height: 24.,
        });
        let mut scene = DrawingScene::default();
        scene.exits.samples.push(ExitSample {
            id: 42,
            scope: Some(0),
            host: None,
            inside: None,
            before: None,
            frame,
            anchor: [0.5; 2],
            pose: Pose {
                offset: Point { x: 0., y: 0. },
                scale: 1.,
                opacity: 1.,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: Some(ExitPlacementSample {
                frame,
                placed,
                delta,
                shadow: None,
            }),
            time: 0.05,
        });
        let display = loom_render::runtime::Display::default();
        let input = RuntimeFrame { display: &display, resources: &() };
        let mut local = Stage::default();
        host::swap(&mut local);
        let screen = rect(0., 0., 64., 64.);
        for (scale, x, y) in [(1., 18., 10.), (2., 17.5, 10.)] {
            let snap = |offset| {
                loom_render::clip::scroll_shift(
                    loom_render::geometry::Affine::IDENTITY,
                    offset,
                    scale,
                )
            };
            let [old_x, old_y] = snap(old);
            let bounds = rect(
                (old_position.tx + old_x) as f32,
                (old_position.ty + old_y) as f32,
                24.,
                24.,
            );
            host::begin(screen, scale as f32);
            host::stage(|s| {
                s.frame.items.push(Item {
                    clip: screen,
                    curve: Default::default(),
                    shape: Shape::Image(crate::desktop::media::Draw::whole(bounds, data.clone())),
                })
            });
            let recorded = host::end().frame.clone().unwrap();
            let groups = Groups {
                previous: vec![(replay_source([old_x, old_y]), recorded)],
            };

            host::begin(screen, scale as f32);
            let mut batch = Batch::new(DisplayList::default(), false);
            batch.scroll_snap = snap(current);
            groups
                .layered(&scene, input, &mut batch, None)
                .unwrap();
            let rendered = host::end();
            let [item] = rendered.items() else {
                panic!("expected one replayed image")
            };
            let Shape::Image(image) = &item.shape else {
                panic!("expected a replayed image")
            };
            let expected = rect(x, y, 36., 18.);
            assert_eq!(image.bounds, expected, "backing {scale}");
            assert_eq!(image.image, expected, "backing {scale}");

            host::begin(screen, scale as f32);
            batch.depth = 1;
            batch.clips[0] = loom_render::clip::RoundedRect::pixels(
                super::super::BoxShape {
                    frame: Frame { x: 7., y: 0., width: 57., height: 64. },
                    radii: [12.; 4],
                    smooth: false,
                },
                scale,
            );
            groups
                .layered(&scene, input, &mut batch, None)
                .unwrap();
            let clipped = host::end();
            let [item] = clipped.items() else {
                panic!("expected one clipped replay");
            };
            assert!(matches!(item.shape, Shape::Turned(_)), "backing {scale}");
        }
        host::swap(&mut local);
    }

    #[test]
    fn a_leaving_backdrop_rounds_blur_only_after_scaling() {
        use super::super::super as host;
        use super::super::{BoxShape, DisplayList, Stage, rect, scene_batch::Frost};
        use crate::desktop::{
            backdrop::{LoomBackdrop, loom_backdrop},
            glass::{loom_glass_supported, set_window_effects},
            media::tests::exclusive,
        };
        let _guard = exclusive();
        let effects = loom_glass_supported();
        set_window_effects(true);
        let mut local = Stage::default();
        host::swap(&mut local);
        let viewport = rect(0., 0., 64., 64.);
        let frame = Frame { x: 0., y: 0., width: 40., height: 40. };
        let blur = 12.0_f64;
        let scale = 0.9_f64;
        let look = LoomBackdrop { blur: blur as f32, saturation: 1., opacity: 1., ..Default::default() };
        host::begin(viewport, 1.);
        assert!(loom_backdrop(0., 0., 40., 40., 0., 0., 0., 0., look, (&[][..]).into()));
        let recorded = host::end().frame.clone().unwrap();
        let own = BoxShape { frame, radii: [0.; 4], smooth: false };
        let source = Source {
            session: 0,
            id: 42,
            effects: Effects::Plain,
            stops: Vec::new(),
            items: 0..1,
            paths: Default::default(),
            drops: [(0, Frost { own, look, blur, edge: 0. })].into(),
            wholes: Vec::new(),
            uncut: Vec::new(),
            exact: Vec::new(),
            waves: Vec::new(),
            space: Affine::IDENTITY,
            page_alpha: 1.,
            scroll_snap: [0.; 2],
            lenses: Vec::new(),
            joined: Vec::new(),
            alpha: 1.,
            arrivals: Vec::new(),
            media: Default::default(),
            blurs: Vec::new(),
            alphas: Default::default(),
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: Vec::new(),
            slides: Vec::new(),
            dims: Vec::new(),
            cuts: Vec::new(),
            sweeps: Vec::new(),
            outer: None,
            saved: None,
            ghosts: Vec::new(),
            lifts: false,
            entered: None,
        };
        let groups = Groups { previous: vec![(source, recorded)] };
        let mut scene = drawing::Scene::default();
        scene.exits.samples.push(drawing::ExitSample {
            id: 42,
            scope: None,
            host: None,
            inside: None,
            before: None,
            frame,
            anchor: [0.5; 2],
            pose: loom_render::motion::element_transition::Pose {
                offset: loom_render::motion::Point { x: 0., y: 0. },
                scale,
                opacity: 0.5,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: None,
            time: 0.05,
        });
        host::begin(viewport, 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        groups.draw(&scene, &mut batch, None, None, |_| true).unwrap();
        let direct = LoomBackdrop { blur: (blur * scale) as f32, opacity: 0.5, ..look };
        assert!(loom_backdrop(2., 2., 36., 36., 0., 0., 0., 0., direct, (&[][..]).into()));
        let built = host::end();
        host::swap(&mut local);
        set_window_effects(effects);
        let [replayed, expected] = built.items() else { panic!("expected two backdrops") };
        let (Shape::Backdrop(a), Shape::Backdrop(b)) = (&replayed.shape, &expected.shape) else { panic!("expected backdrops") };
        assert_eq!(a.bounds, b.bounds);
        assert!(a == b);
    }

    #[test]
    fn a_leaving_shape_follows_the_motion_of_its_element() {
        use gpui::{Bounds, Corners, point, px, size};
        let bounds = |x: f32, y: f32, width: f32, height: f32| Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) };
        let quad = |bounds, radius: f32| {
            Shape::Quad(bounds, Corners::all(px(radius)), super::super::super::Fill::Solid(gpui::red()), Default::default(), Default::default())
        };
        let slid = drawing::Slid { by: [3., -2.], growth: [4., 6.], radii: Some([[20.; 4], [20.; 4]]), ..Default::default() };
        for radius in [8., 4.] {
            let mut shape = quad(bounds(10., 20., 40., 20.), radius);
            slide(&mut shape, slid, Default::default());
            let Shape::Quad(place, radii, ..) = shape else { panic!() };
            assert_eq!(place, bounds(13., 18., 44., 26.));
            assert_eq!(radii, Corners::all(px(radius)));
        }
        let mut capsule = quad(bounds(10., 20., 40., 20.), 10.);
        slide(&mut capsule, slid, Default::default());
        assert!(matches!(capsule, Shape::Quad(_, radii, ..) if radii == Corners::all(px(13.))));
        let mut text = Shape::Text(7, 0, 5., 9., 1., false, 1., None);
        slide(&mut text, slid, Default::default());
        assert!(matches!(text, Shape::Text(7, 0, x, y, ..) if (x, y) == (8., 7.)));
    }

    #[test]
    fn a_leaving_quad_follows_the_difference_of_two_snapped_scroll_offsets() {
        assert_eq!(replay_quad(2.375, 1.625, 1.), gpui::px(0.));
        assert_eq!(replay_quad(2.375, 1.625, 2.), gpui::px(1.));
    }

    #[test]
    fn a_leaving_image_and_its_rebuilt_shadow_follow_the_snapped_scroll_offset() {
        use super::super::super as host;
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{Affine, ExitPlacementSample, ExitSample, ExitShadowSample};
        use loom_render::motion::{Point, element_transition::Pose};

        let frame = Frame { x: 0., y: 0., width: 24., height: 24. };
        let position = Affine::moved(20. - 1.625, 12. - 1.625);
        let sample = ExitSample {
            id: 1,
            scope: Some(0),
            host: None,
            inside: None,
            before: None,
            frame: position.bounds(frame),
            anchor: [0.5; 2],
            pose: Pose { offset: Point { x: 0., y: 0. }, scale: 1., opacity: 1., blur_radius: 0., blur_own: 0. },
            zoom: None,
            geometry: Some(ExitPlacementSample {
                frame: position.bounds(frame),
                placed: position,
                delta: Affine::moved(0., 0.),
                shadow: Some(ExitShadowSample {
                    frame,
                    offset: [1., 2.],
                    radius: 3.,
                    color: [0., 0., 0., 1.],
                }),
            }),
            time: 0.05,
        };
        let bounds = rect(18., 10., 24., 24.);
        let data = std::sync::Arc::new(gpui::RenderImage::from_frames(std::iter::empty()));
        let item = Item {
            clip: bounds,
            curve: Default::default(),
            shape: Shape::Image(crate::desktop::media::Draw::whole(bounds, data)),
        };
        let mut local = Stage::default();
        host::swap(&mut local);
        for (scale, x, y) in [(1., 18., 10.), (2., 18.5, 10.5)] {
            host::begin(rect(0., 0., 64., 64.), scale as f32);
            let mut batch = Batch::new(DisplayList::default(), false);
            batch.scroll_snap = loom_render::clip::scroll_shift(
                loom_render::geometry::Affine::IDENTITY, [1.625; 2], scale,
            );
            assert!(shadowed_image(&batch, std::slice::from_ref(&item), &sample, sample.pose.opacity));
            let built = host::end();
            let [shadow, image] = built.items() else { panic!("expected shadow and image") };
            let Shape::Shadow(shadow, ..) = shadow.shape else { panic!("expected shadow") };
            let Shape::Image(image) = &image.shape else { panic!("expected image") };
            let expected = rect(x, y, 24., 24.);
            assert_eq!(shadow, expected);
            assert_eq!(image.bounds, expected);
        }
        host::swap(&mut local);
    }

    #[test]
    fn a_leaving_picture_that_its_row_places_is_not_moved_again() {
        let (mut motion, mut sample) = (None, None);
        super::super::tests::page_tests::leaving_row(10, false, |snapshot| {
            let exits = &snapshot.display.drawing().unwrap().exits;
            for source in &exits.sources {
                let part = source.slides.clone().find(|&part| exits.slides.at(part, 1., 1.5).by == [5., 0.]);
                motion = part.map(|part| (exits.slides.clone(), part)).or(motion.take());
            }
            sample = exits.samples.first().copied();
        });
        let ((motion, part), sample) = (motion.unwrap(), sample.unwrap());
        assert!(sample.geometry.is_some());
        let image = |bounds| {
            let data = std::sync::Arc::new(gpui::RenderImage::from_frames(std::iter::empty()));
            Shape::Image(crate::desktop::media::Draw::fitted(bounds, Default::default(), data))
        };
        let shown = replay(image, [[0.; 2]; 2], |source, shown| {
            source.id = sample.id;
            source.slides = vec![(0..1, Slide { motion, part, since: 1., grows: true, stays: false })];
            *shown = sample;
        });
        let [Item { shape: Shape::Image(image), .. }] = &shown.items[..] else { panic!("expected only the picture") };
        assert_eq!(image.bounds.origin.x, gpui::px(5.));
    }

    #[test]
    fn the_shadow_of_a_view_that_shrinks_away_shrinks_with_it() {
        let shadow = |bounds| Shape::Shadow(bounds, gpui::Corners::all(gpui::px(8.)), gpui::BoxShadow {
            color: gpui::black(),
            offset: gpui::point(gpui::px(2.), gpui::px(4.)),
            blur_radius: gpui::px(6.),
            spread_radius: gpui::px(3.),
            inset: false,
        });
        let shown = replay(shadow, [[0.; 2]; 2], |_, sample| sample.pose.scale = 0.5);
        let [Item { shape: Shape::Shadow(bounds, radii, shadow), .. }] = &shown.items[..] else { panic!("expected only the shadow") };
        assert_eq!(*bounds, super::super::rect(6., 6., 12., 12.));
        assert_eq!(*radii, gpui::Corners::all(gpui::px(4.)));
        assert_eq!(shadow.offset, gpui::point(gpui::px(1.), gpui::px(2.)));
        assert_eq!([shadow.blur_radius, shadow.spread_radius], [gpui::px(3.), gpui::px(1.5)]);
    }

    fn replay_quad(old: f64, new: f64, scale: f64) -> gpui::Pixels {
        let shift = |x| loom_render::clip::scroll_shift(loom_render::geometry::Affine::IDENTITY, [x, 0.], scale);
        let quad = |bounds| Shape::Quad(bounds, Default::default(), super::super::super::Fill::Solid(gpui::black()), Default::default(), Default::default());
        let shown = replay(quad, [shift(old), shift(new)], |_, sample| sample.pose.offset.x = old - new);
        let [Item { shape: Shape::Quad(bounds, ..), .. }] = &shown.items[..] else { panic!("expected only the quad") };
        bounds.origin.x
    }

    fn replay(
        shape: impl FnOnce(gpui::Bounds<gpui::Pixels>) -> Shape,
        snaps: [[f64; 2]; 2],
        edit: impl FnOnce(&mut Source, &mut loom_render::drawing::ExitSample),
    ) -> Rc<Recorded> {
        use super::super::super as host;
        use super::super::{DisplayList, Stage, rect};
        use loom_render::drawing::{ExitSample, Scene as DrawingScene};
        let bounds = gpui::Bounds {
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
            size: gpui::size(gpui::px(24.), gpui::px(24.)),
        };
        let mut local = Stage::default();
        host::swap(&mut local);
        host::begin(rect(0., 0., 64., 64.), 1.);
        let shape = shape(bounds);
        host::stage(|s| {
            s.frame.items.push(Item { clip: bounds, curve: Default::default(), shape });
        });
        let recorded = host::end().frame.clone().unwrap();
        let pic_frame = Frame { x: 0., y: 0., width: 24., height: 24. };
        let mut source = Source {
            session: 0,
            wholes: Vec::new(),
            uncut: Vec::new(),
            exact: Vec::new(),
            waves: Vec::new(),
            space: Affine::IDENTITY,
            page_alpha: 1.,
            scroll_snap: snaps[0],
            lenses: Vec::new(),
            joined: Vec::new(),
            alpha: 1.,
            id: 42,
            effects: Effects::Plain,
            stops: Vec::new(),
            items: 0..1,
            paths: Default::default(),
            drops: Default::default(),
            arrivals: Vec::new(),
            media: Default::default(),
            blurs: Vec::new(),
            alphas: Default::default(),
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: Vec::new(),
            slides: Vec::new(),
            dims: Vec::new(),
            cuts: Vec::new(),
            sweeps: Vec::new(),
            outer: None,
            saved: None,
            ghosts: Vec::new(),
            lifts: false,
            entered: None,
        };
        let mut scene = DrawingScene::default();
        let mut sample = ExitSample {
            id: 42,
            scope: Some(0),
            host: None,
            inside: None,
            before: None,
            frame: pic_frame,
            anchor: [0.5; 2],
            pose: loom_render::motion::element_transition::Pose {
                offset: loom_render::motion::Point { x: 0., y: 0. },
                scale: 1.,
                opacity: 0.5,
                blur_radius: 0.,
                blur_own: 0.,
            },
            zoom: None,
            geometry: None,
            time: 0.05,
        };
        edit(&mut source, &mut sample);
        let groups = Groups { previous: vec![(source, recorded)] };
        scene.exits.samples.push(sample);
        host::begin(rect(0., 0., 64., 64.), 1.);
        let mut batch = Batch::new(DisplayList::default(), false);
        batch.scroll_snap = snaps[1];
        groups.draw(&scene, &mut batch, None, None, |_| true).unwrap();
        let built = host::end();
        host::swap(&mut local);
        built.frame.clone().unwrap()
    }
}
