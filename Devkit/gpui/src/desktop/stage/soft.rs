mod below;
mod flat;
mod glyphs;
mod lens;
pub(super) mod panel;
mod sprite;
mod still;
mod stretch;

pub(super) use below::{mix_below, paint_below};
pub(in crate::desktop) use below::{Look, Place, Texels};
pub(super) use flat::{cut_corners, flatten, split_fade};
pub use glyphs::with_glyphs;
use still::EDGE_CELLS;
use super::{Contours, Group as Layer, Fill, PathStyleKey, Shape, Step, Stop, as_painted, corners, hidden, layer, loom_glass_supported, media, rect, replay::Pictures, stage};
use crate::desktop::{
    blend::{self, Blend, Tint},
    blur::{self, MAX_TURNED_SIDE, blur, blur_last},
    passes,
    shade::{Content, Kind, Shade},
    shader,
    shader_code::in_parts,
    shader_texture,
    text::{self, Mark, finite},
    turn::{MAX_CLIPS, Placement, Turned},
    window::loom_host_redraw,
};
use gpui::{BgraImage, Bounds, CornerCurve, Corners, DevicePixels, Edges, EffectContents, EffectFormat, EffectImage, EffectTexture, GlyphCorrection, Hsla, ImageFrame, ImageId, Pixels, RenderGlyphParams, RenderImage, Rgba, point, px, rgba};
use safer_ffi::prelude::*;
use std::{
    array::from_fn,
    collections::{HashMap, hash_map::Entry},
    hash::{BuildHasherDefault, Hash, Hasher},
    rc::Rc,
    sync::{Arc, LazyLock},
    time::Duration,
};

fn is_painted(items: &[super::Item], stops: &[Stop], area: &Bounds<Pixels>) -> bool {
    let holds = |bounds: Bounds<Pixels>, clip: &Bounds<Pixels>| bounds.intersect(clip).intersect(area) == *area;
    let mut painted = vec![false];
    for item in items {
        match &item.shape {
            Shape::Group(Layer::Keep { .. }, _) => painted.push(false),
            Shape::Group(layer, _) => {
                let Some(open) = painted.len().checked_sub(layer.reads()).filter(|open| *open > 0) else { return false };
                painted.truncate(open);
            }
            Shape::Quad(bounds, radii, fill, border, _) => {
                let is_opaque = match *fill {
                    Fill::Solid(color) => color.a >= 1.,
                    Fill::Gradient { start, len, .. } => stops[start as usize..start as usize + usize::from(len)].iter().all(|stop| stop.1.a >= 1.),
                    _ => false,
                };
                if is_opaque && *radii == Corners::default() && *border == Edges::default() && holds(*bounds, &item.clip) {
                    *painted.last_mut().expect("one level") = true;
                }
            }
            Shape::Image(draw) => {
                if draw.opacity >= 1. && draw.radii == Corners::default() && holds(draw.bounds.intersect(&draw.image), &item.clip) && media::is_opaque(&draw.data) {
                    *painted.last_mut().expect("one level") = true;
                }
            }
            _ => {}
        }
    }
    painted.contains(&true)
}

#[derive(Default)]
struct FastHash(u64);

fn mix_word(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95)
}

impl Hasher for FastHash {
    fn write(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        let (blocks, rest) = bytes.as_chunks::<32>();
        if !blocks.is_empty() {
            let mut lanes = [hash; 4];
            for block in blocks {
                for (lane, word) in lanes.iter_mut().zip(block.as_chunks::<8>().0) {
                    *lane = mix_word(*lane, u64::from_le_bytes(*word));
                }
            }
            hash = lanes.into_iter().fold(hash, mix_word);
        }
        let (words, tail) = rest.as_chunks::<8>();
        for word in words {
            hash = mix_word(hash, u64::from_le_bytes(*word));
        }
        let mut last = [0; 8];
        last[..tail.len()].copy_from_slice(tail);
        self.0 = mix_word(hash, u64::from_le_bytes(last) ^ (bytes.len() as u64) << 56);
    }

    fn write_usize(&mut self, value: usize) {
        self.0 = mix_word(self.0, value as u64);
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = mix_word(self.0, u64::from(value));
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHash>>;
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, IntSize, LineCap, LineJoin, LinearGradient, Mask, Paint, PathBuilder, Pattern, Pixmap, PixmapPaint, PixmapRef, Point, Rect, Shader, SpreadMode,
    Stroke, StrokeDash, Transform,
};

const CELLS_PER_SIGMA: f32 = 4.;
const MOVING_CELLS_PER_SIGMA: f32 = 3.;
const BLURRED: usize = 2;
const MAX_SIDE: f32 = 1024.;
const MIN_SIGMA: f32 = 0.25;
const MAX_PARTS: usize = 4096;
const SHADOW_AREA: usize = 1 << 20;
const TAPS: [[f32; 2]; 4] = [[0.125, 0.375], [-0.125, -0.375], [0.375, -0.125], [-0.375, 0.125]];
const ALPHA_SHADOW_BYTES: usize = 4 << 20;
const STRETCHED_AREA: usize = 1 << 20;
const WHOLE_FLOATS: f32 = 12_582_912.;
const LEVEL: f32 = 1. / 255.;
const NOT_ONE: f32 = 1.000_001;
const MAX_TURNED_AREA: f32 = 8_388_608.;
const PARALLEL_AREA: u32 = 65_536;
const BOUNDLESS: f32 = 65_536.;
const FAR: f32 = 1e5;
const STILL_AREA: f32 = 4. * MAX_SIDE * MAX_SIDE;
const FLAT_AREA_PER_FRAME: usize = 4 * STILL_AREA as usize;
const TURNING_AREA: f32 = MAX_SIDE * MAX_SIDE;
const MOVING_AREA: f32 = MAX_SIDE * MAX_SIDE / 2.;
const MIXED_AREA: f32 = 2. * MAX_SIDE * MAX_SIDE;
const KAPPA: f32 = 0.552_284_8;
const GRID: f32 = 64.;

pub(super) struct Drawn {
    item: usize,
    contours: Rc<Contours>,
}

#[derive(Clone)]
enum Ink {
    Solid(Hsla),
    Gradient(f32, Vec<Stop>),
}

enum Part {
    Quad(Bounds<Pixels>, Corners<Pixels>, Ink, f32, Hsla),
    Path(usize, Bounds<Pixels>, Ink),
    Glyph { origin: [f32; 2], params: RenderGlyphParams, color: Hsla, zooms: bool },
    Shadow(Bounds<Pixels>, Corners<Pixels>, f32, Hsla),
    Picture(Bounds<Pixels>, Bounds<Pixels>, Corners<Pixels>, f32, Arc<RenderImage>),
    Turned(Rc<Turned>),
    Blend(Blend, Bounds<Pixels>, Corners<Pixels>, Ink),
    Layer(Layer, Bounds<Pixels>),
}

impl Part {
    fn is_clear(&self) -> bool {
        matches!(self, Self::Quad(_, _, Ink::Solid(fill), border, color) if fill.a == 0. && (*border == 0. || color.a == 0.))
    }
}

struct Held<T> {
    image: T,
    painted: bool,
}

struct Capture {
    start: usize,
    outer: Option<Vec<Bounds<Pixels>>>,
}

struct Source {
    map: Pixmap,
    used: bool,
}

struct Haze {
    map: Pixmap,
    used: bool,
}

struct AlphaShadow {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

struct AlphaHaze {
    shadow: AlphaShadow,
    used: bool,
}

#[derive(Default)]
struct Sources {
    pictures: HashMap<(usize, u32), Source>,
    stretched: HashMap<[u64; 5], Source>,
    stretched_pixels: usize,
    shadows: HashMap<[u32; 9], Haze>,
    shadow_pixels: usize,
    alpha_shadows: HashMap<[u32; 9], AlphaHaze>,
    alpha_shadow_bytes: usize,
}

struct Glyph {
    place: Bounds<DevicePixels>,
    pixels: Vec<u8>,
    used: bool,
}

type Glyphs = HashMap<(RenderGlyphParams, u32), Glyph>;

struct Canvas {
    map: Pixmap,
    resolution: f32,
    sigma: f32,
    used: bool,
    marks: Vec<still::Mark>,
    is_patched: bool,
}

#[derive(Default)]
pub(super) struct Layers {
    open: Vec<Capture>,
    lenses: lens::Lenses,
    drawn: Vec<Drawn>,
    held: FastMap<Vec<u32>, Held<Arc<RenderImage>>>,
    fills: FastMap<ImageId, below::Fill>,
    turned: FastMap<Vec<u32>, Held<(u64, Rc<EffectImage>)>>,
    stencils: blend::soft::Stencils,
    canvases: FastMap<Vec<u32>, Canvas>,
    flats: FastMap<Vec<u32>, still::Flat>,
    is_moving: bool,
    sources: Sources,
    glyphs: Glyphs,
    sprites: sprite::Sprites,
    panels: panel::Panels,
    panel_crops: Vec<Option<tiny_skia::IntRect>>,
    region_page: Option<(Vec<u32>, Pixmap)>,
    clips: Vec<(Bounds<Pixels>, [f32; 4])>,
    depth: Option<[f32; 3]>,
    passes: Vec<f32>,
    fill_pixels: usize,
    flat_pixels: usize,
    turns: [bool; 2],
    read_areas: [Vec<(usize, Bounds<Pixels>)>; 2],
    reads_unpainted: bool,
    mixed: Option<usize>,
    softened: [Vec<(u64, bool)>; 2],
    scratch_key: Vec<u32>,
    slid: Vec<below::Slid>,
}

const MAX_SCRATCH_KEY: usize = 4096;

impl Layers {
    #[cfg(test)]
    pub(super) fn held_pictures(&self) -> Vec<gpui::ImageId> {
        self.held.values().map(|held| held.image.id).collect()
    }

    #[cfg(test)]
    pub(super) fn cached_things(&self) -> [usize; 13] {
        let sources = &self.sources;
        [
            self.held.len(), self.turned.len(), self.lenses.len(), self.stencils.len(), self.canvases.len(), self.flats.len(), sources.pictures.len(),
            sources.stretched.len(), sources.shadows.len(), sources.alpha_shadows.len(), self.glyphs.len(), self.sprites.len(), self.slid.len(),
        ]
    }

    #[cfg(test)]
    pub(super) fn cached_held_pictures(&self) -> usize {
        self.held.len()
    }

    fn put_scratch_key(&mut self, mut key: Vec<u32>) {
        if key.capacity() > MAX_SCRATCH_KEY {
            key.shrink_to(MAX_SCRATCH_KEY);
        }
        self.scratch_key = key;
    }
    pub(super) fn start(&self) -> Option<usize> {
        self.open.last().map(|capture| capture.start)
    }

    fn made(&self, picture: &Arc<RenderImage>) -> bool {
        self.held.values().any(|held| Arc::ptr_eq(&held.image, picture))
    }

    pub(super) fn is_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub(super) fn is_in_panel(&self) -> bool {
        !self.panel_crops.is_empty()
    }

    fn changes(&mut self, key: &[u32]) -> bool {
        let mut hasher = FastHash::default();
        key.hash(&mut hasher);
        let now = hasher.finish();
        let [frame, last] = &mut self.softened;
        let is_moving = last.get(frame.len()).is_some_and(|(before, moved)| *moved || *before != now);
        frame.push((now, is_moving));
        is_moving
    }

    pub(super) fn mix(&mut self, item: usize) {
        self.mixed = Some(item);
    }

    pub(super) fn mixes(&self, start: usize) -> bool {
        self.mixed.is_some_and(|item| item >= start)
    }

    pub(super) fn reads_below(&self) -> bool {
        self.reads_unpainted
    }

    pub(super) fn asks_again(&mut self) -> bool {
        std::mem::take(&mut self.is_moving)
    }

    pub(super) fn reads(&self, area: &Bounds<Pixels>) -> bool {
        self.read_areas.iter().flatten().any(|(_, read)| read.intersects(area))
    }

    pub(super) fn reads_item(&self, item: usize, area: &Bounds<Pixels>) -> bool {
        self.read_areas[0].iter().any(|(end, read)| item <= *end && read.intersects(area))
    }

    pub(super) fn shift(&mut self, start: usize) {
        let first = self.drawn.partition_point(|drawn| drawn.item < start);
        for drawn in &mut self.drawn[first..] {
            drawn.item += 1;
        }
    }

    pub(super) fn forget(&mut self, start: usize) {
        let keep = self.drawn.partition_point(|drawn| drawn.item < start);
        self.drawn.truncate(keep);
        self.mixed = self.mixed.filter(|item| *item < start);
    }

    pub(super) fn begin(&mut self) {
        self.open.clear();
        self.panel_crops.clear();
        self.region_page = None;
        self.lenses.begin();
        self.fill_pixels = 0;
        self.flat_pixels = 0;
        self.turns = [false, self.turns[0]];
        self.read_areas.swap(0, 1);
        self.read_areas[0].clear();
        self.reads_unpainted = false;
        self.mixed = None;
        self.softened.swap(0, 1);
        self.softened[0].clear();
        self.drawn.clear();
        self.clips.clear();
    }

    pub(super) fn begin_step(&mut self, page: &mut Self) {
        self.begin();
        (self.turns, self.softened) = Default::default();
        std::mem::swap(&mut self.read_areas, &mut page.read_areas);
        std::mem::swap(&mut self.reads_unpainted, &mut page.reads_unpainted);
    }

    pub(super) fn end_step(&mut self, page: &mut Self) {
        std::mem::swap(&mut self.read_areas, &mut page.read_areas);
        std::mem::swap(&mut self.reads_unpainted, &mut page.reads_unpainted);
    }

    pub(super) fn record(&mut self, holds: bool, item: usize, contours: &Rc<Contours>) {
        if holds || !self.open.is_empty() {
            self.drawn.push(Drawn { item, contours: Rc::clone(contours) });
        }
    }

    pub(super) fn forget_glyphs(&mut self) {
        self.glyphs.clear();
    }

    pub(super) fn keep(&mut self, pictures: &Pictures) {
        self.held.values_mut().for_each(|held| held.painted |= pictures.contains(&held.image.id));
        self.slid.iter_mut().for_each(|slid| slid.painted |= slid.strips.iter().any(|(_, image)| pictures.contains(&image.id)));
    }

    pub(super) fn sweep(&mut self, mut retire: impl FnMut(Arc<RenderImage>)) {
        for (_, held) in self.held.extract_if(|_, held| !std::mem::take(&mut held.painted)) {
            self.fills.remove(&held.image.id);
            retire(held.image);
        }
        self.slid.retain_mut(|slid| std::mem::take(&mut slid.painted));
        self.region_page = None;
        self.lenses.sweep();
        self.turned.retain(|_, held| std::mem::take(&mut held.painted));
        self.stencils.sweep();
        self.canvases.retain(|_, canvas| std::mem::take(&mut canvas.used));
        self.flats.retain(|_, flat| std::mem::take(&mut flat.used));
        self.sources.sweep();
        self.glyphs.retain(|_, glyph| std::mem::take(&mut glyph.used));
        self.sprites.sweep();
    }
}

fn channels(color: Hsla) -> [f32; 4] {
    let color = Rgba::from(color);
    [color.r, color.g, color.b, color.a].map(|v| v.clamp(0., 1.))
}

pub(super) fn skia(color: Hsla) -> Color {
    let [r, g, b, a] = channels(color);
    Color::from_rgba(r, g, b, a).unwrap_or(Color::TRANSPARENT)
}

pub(super) fn rule(even_odd: bool) -> FillRule {
    if even_odd { FillRule::EvenOdd } else { FillRule::Winding }
}

pub(super) fn outline(steps: &[Step]) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();
    for step in steps {
        match *step {
            Step::Move(x, y) => path.move_to(x, y),
            Step::Line(x, y) => path.line_to(x, y),
            Step::Cubic([ax, ay, bx, by, x, y]) => path.cubic_to(ax, ay, bx, by, x, y),
            Step::Close => path.close(),
        }
    }
    path.finish()
}

pub(super) fn stroke(width: f32, miter_limit: f32, cap: u32, join: u32, dash: &[f32], offset: f32) -> Stroke {
    Stroke {
        width,
        miter_limit,
        line_cap: [LineCap::Butt, LineCap::Round, LineCap::Square][cap.min(2) as usize],
        line_join: [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel][join.min(2) as usize],
        dash: StrokeDash::new(if dash.len() % 2 == 0 { dash.to_vec() } else { dash.repeat(2) }, offset),
    }
}

fn edges(b: &Bounds<Pixels>) -> [f32; 4] {
    [b.left(), b.top(), b.right(), b.bottom()].map(f32::from)
}

pub(super) fn rounded(path: &mut PathBuilder, [l, t, r, b]: [f32; 4], radii: [f32; 4]) {
    let most = (r - l).min(b - t) / 2.;
    let [tl, tr, br, bl] = radii.map(|v| v.clamp(0., most.max(0.)));
    let k = 1. - KAPPA;
    path.move_to(l + tl, t);
    path.line_to(r - tr, t);
    path.cubic_to(r - tr * k, t, r, t + tr * k, r, t + tr);
    path.line_to(r, b - br);
    path.cubic_to(r, b - br * k, r - br * k, b, r - br, b);
    path.line_to(l + bl, b);
    path.cubic_to(l + bl * k, b, l, b - bl * k, l, b - bl);
    path.line_to(l, t + tl);
    path.cubic_to(l, t + tl * k, l + tl * k, t, l + tl, t);
    path.close();
}

pub(super) fn sides(radii: &Corners<Pixels>) -> [f32; 4] {
    [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left].map(f32::from)
}

impl Ink {
    fn new(fill: Fill, stops: &[Stop]) -> Self {
        match fill {
            Fill::Solid(color) | Fill::FadeSheet { color, .. } => Ink::Solid(color),
            Fill::Gradient { angle, start, len } => Ink::Gradient(angle, stops[start as usize..start as usize + usize::from(len)].to_vec()),
        }
    }

    fn paint(&self, bounds: &Bounds<Pixels>) -> Option<Paint<'static>> {
        let shader = match self {
            Ink::Solid(color) => Shader::SolidColor(skia(*color)),
            Ink::Gradient(angle, stops) => {
                let (first, last) = (stops.first()?, stops.last()?);
                let span = last.0 - first.0;
                let [l, t, r, b] = edges(bounds);
                let (sin, cos) = angle.to_radians().sin_cos();
                let length = ((r - l) * sin).abs() + ((b - t) * cos).abs();
                let at = |v: f32| Point::from_xy((l + r) / 2. + sin * (v - 0.5) * length, (t + b) / 2. - cos * (v - 0.5) * length);
                if span <= 0. || length <= 0. {
                    Shader::SolidColor(skia(last.1))
                } else {
                    let stops = stops.iter().map(|(v, color)| GradientStop::new((v - first.0) / span, skia(*color))).collect();
                    LinearGradient::new(at(first.0), at(last.0), stops, SpreadMode::Pad, Transform::identity())?
                }
            }
        };
        Some(Paint { shader, anti_alias: true, ..Paint::default() })
    }

    fn is_level(&self) -> bool {
        match self {
            Ink::Solid(_) => true,
            Ink::Gradient(angle, _) => angle.to_radians().cos().abs() < 1e-7,
        }
    }

    fn sign(&self, key: &mut Vec<u32>) {
        match self {
            Ink::Solid(color) => key.extend([0, u32::from(Rgba::from(*color))]),
            Ink::Gradient(angle, stops) => {
                key.extend([1, angle.to_bits(), stops.len() as u32]);
                key.extend(stops.iter().flat_map(|(at, color)| [at.to_bits(), u32::from(Rgba::from(*color))]));
            }
        }
    }
}

struct Group {
    fit_pixels: bool,
    is_sharp: bool,
    lacks_steps: bool,
    is_partial: bool,
    start: Option<[i32; 2]>,
    parts: Vec<(Bounds<Pixels>, Part)>,
    areas: Vec<Bounds<Pixels>>,
    bounds: Bounds<Pixels>,
}

fn blended(t: Transform) -> Transform {
    let is_moved = t.sx > 0. && t.sx == t.sy && t.kx == 0. && t.ky == 0.;
    if is_moved { t.pre_scale(NOT_ONE, NOT_ONE) } else { t }
}

fn grid(v: f32) -> u32 {
    (v * GRID).round() as i32 as u32
}

impl Group {
    fn gather(items: &[super::Item], start: usize, stops: &[Stop], drawn: &[Drawn]) -> Option<Self> {
        Self::gather_within(&boundless(), items, start, stops, drawn)
    }

    fn gather_within(area: &Bounds<Pixels>, items: &[super::Item], start: usize, stops: &[Stop], drawn: &[Drawn]) -> Option<Self> {
        Self::collect(area, items, start, stops, drawn, false, 0)
    }

    fn collect(area: &Bounds<Pixels>, items: &[super::Item], start: usize, stops: &[Stop], drawn: &[Drawn], partial: bool, spare: usize) -> Option<Self> {
        let mut group = Self { fit_pixels: false, is_sharp: false, lacks_steps: false, is_partial: false, start: None, parts: Vec::new(), areas: Vec::new(), bounds: Bounds::default() };
        let mut cursor: Option<usize> = None;
        let mut letters = 0;
        for (index, item) in items.iter().enumerate() {
            let is_seen = item.clip.intersects(area) && layer::drawn(item).is_none_or(|drawn| drawn.intersects(area));
            if !is_seen && !matches!(item.shape, Shape::Group(..)) {
                continue;
            }
            match &item.shape {
                Shape::Quad(bounds, radii, fill, border, color) => {
                    let part = Part::Quad(*bounds, *radii, Ink::new(*fill, stops), f32::from(border.top), *color);
                    group.add(item.clip, *bounds, part);
                }
                Shape::Specks(specks) => {
                    for speck in specks {
                        let (bounds, color) = (speck.bounds(), gpui::rgba(speck.color).into());
                        group.add(item.clip, bounds, Part::Quad(bounds, Corners::default(), Ink::Solid(color), 0., color));
                    }
                }
                Shape::Path(outline, fill) => {
                    let target = start + index;
                    let mut at = cursor.unwrap_or_else(|| drawn.partition_point(|d| d.item < target));
                    while at < drawn.len() && drawn[at].item < target {
                        at += 1;
                    }
                    if drawn.get(at).is_none_or(|d| d.item != target) {
                        if !partial {
                            return None;
                        }
                        group.lacks_steps = true;
                        continue;
                    }
                    cursor = Some(at + 1);
                    group.add(item.clip, outline.area, Part::Path(at, outline.bounds, Ink::new(*fill, stops)));
                }
                Shape::Text(id, line, x, baseline, scale, zooms, opacity, ink) => {
                    let marks = text::block(*id).and_then(|block| block.marks(*line as usize, *x, *baseline, *scale, *opacity, *ink));
                    if marks.is_none() {
                        if !partial {
                            return None;
                        }
                        group.is_partial = true;
                    }
                    for mark in marks.into_iter().flatten() {
                        match mark {
                            Mark::Rect(bounds, color) => {
                                group.add(item.clip, bounds, Part::Quad(bounds, Corners::default(), Ink::Solid(color), 0., color));
                            }
                            Mark::Glyph { origin, font_id, glyph_id, size, color, is_emoji } => {
                                let params = glyphs::parameters(font_id, glyph_id, size, is_emoji);
                                let (side, [x, y]) = (f32::from(size), origin);
                                letters += 1;
                                group.add(item.clip, rect(x - side, y - 1.5 * side, 3. * side, 2.5 * side), Part::Glyph { origin, params, color, zooms: *zooms });
                            }
                        }
                    }
                }
                Shape::Shadow(bounds, radii, shadow) if !shadow.inset => {
                    let (shape, sigma) = ((*bounds + shadow.offset).dilate(shadow.spread_radius), f32::from(shadow.blur_radius));
                    group.add(item.clip, shape.dilate(px(blur::REACH * sigma)), Part::Shadow(shape, *radii, sigma, shadow.color));
                }
                Shape::Image(draw) => {
                    group.add(item.clip, draw.bounds.intersect(&draw.image), Part::Picture(draw.bounds, draw.image, draw.radii, draw.opacity, draw.data.clone()));
                }
                Shape::Turned(turned) => group.add(item.clip, turned.bounds(), Part::Turned(Rc::clone(turned))),
                Shape::Blend(blend, bounds, radii, fill) => group.add(item.clip, *bounds, Part::Blend(*blend, *bounds, *radii, Ink::new(*fill, stops))),
                Shape::Masked(..) | Shape::Shadow(..) | Shape::Glass(_) | Shape::Pattern(_) | Shape::Backdrop(_) if partial => group.is_partial = true,
                Shape::Masked(..) | Shape::Shadow(..) | Shape::Glass(_) | Shape::Pattern(_) | Shape::Backdrop(_) => return None,
                Shape::Group(layer, bounds) => {
                    group.parts.push((item.clip, Part::Layer(*layer, *bounds)));
                    group.areas.push(*bounds);
                }
            }
            if group.parts.len().saturating_sub(letters.min(spare)) > MAX_PARTS {
                return None;
            }
        }
        Some(group)
    }

    fn add(&mut self, clip: Bounds<Pixels>, bounds: Bounds<Pixels>, part: Part) {
        let seen = bounds.intersect(&clip);
        if seen.is_empty() {
            return;
        }
        self.bounds = if self.bounds.is_empty() { seen } else { self.bounds.union(&seen) };
        self.parts.push((clip, part));
        self.areas.push(seen);
    }

    fn last_cover(&self, resolution: f32) -> Option<usize> {
        let (mut depth, mut last) = (0usize, None);
        for (index, (clip, part)) in self.parts.iter().enumerate() {
            match part {
                Part::Layer(Layer::Keep { .. }, _) => depth += 1,
                Part::Layer(layer, _) => {
                    depth = depth.checked_sub(layer.reads())?;
                }
                _ if depth == 0 && self.is_covered_by(clip, part, resolution) => last = Some(index),
                _ => {}
            }
        }
        last
    }

    fn leave_out_unseen(&mut self, resolution: f32) {
        let first = self.last_cover(resolution).unwrap_or(0);
        let parts = std::mem::take(&mut self.parts).into_iter().zip(std::mem::take(&mut self.areas));
        (self.parts, self.areas) = parts.skip(first).filter(|((_, part), _)| !part.is_clear()).unzip();
    }

    fn is_covered_by(&self, clip: &Bounds<Pixels>, part: &Part, resolution: f32) -> bool {
        let holds = |bounds: Bounds<Pixels>| bounds.intersect(clip).intersect(&self.bounds) == self.bounds;
        match part {
            Part::Quad(bounds, radii, Ink::Solid(fill), border, _) => {
                let bounds = if self.is_sharp { as_painted(*bounds, resolution) } else { *bounds };
                fill.a >= 1. && *border == 0. && *radii == Corners::default() && holds(bounds)
            }
            Part::Picture(bounds, image, radii, opacity, data) => {
                *opacity >= 1. && *radii == Corners::default() && holds(bounds.intersect(image)) && media::is_opaque(data)
            }
            _ => false,
        }
    }

    fn mixes(&self) -> bool {
        self.parts.iter().any(|(_, part)| matches!(part, Part::Blend(..) | Part::Layer(Layer::Mix(..), _)))
    }

    fn mixed_area(&self, resolution: f32) -> f32 {
        let costs = self.parts.iter().map(|(clip, part)| {
            let (bounds, cost) = match part {
                Part::Blend(blend, bounds, _, Ink::Solid(_)) => (bounds, blend.cost()),
                Part::Blend(_, bounds, ..) => (bounds, blend::SLOW),
                Part::Layer(Layer::Mix(blend, opacity), bounds) => (bounds, if *opacity == 1. { 2. * blend.cost() } else { blend::SLOW }),
                _ => return 0.,
            };
            let seen = bounds.intersect(clip).intersect(&self.bounds);
            f32::from(seen.size.width).max(0.) * f32::from(seen.size.height).max(0.) * cost
        });
        costs.sum::<f32>() * resolution * resolution
    }

    fn draws_exactly(&self, t: Transform, conics: &super::conic::Cache, layers: &Layers) -> bool {
        let (across, down) = (t.sx.hypot(t.ky), t.kx.hypot(t.sy));
        let even = (across - down).abs() <= across * 1e-4 && (t.sx * t.kx + t.ky * t.sy).abs() <= across * down * 1e-4;
        let upright = t.sx > 0. && t.sy > 0. && t.kx.abs() < 1e-6 && t.ky.abs() < 1e-6;
        !(even && upright) && self.parts.iter().all(|(clip, part)| {
            *clip == boundless()
                && match part {
                    Part::Quad(_, radii, Ink::Solid(_), border, _) => even || *border == 0. && sides(radii) == [0.; 4],
                    Part::Path(index, _, Ink::Solid(_)) => even || matches!(layers.drawn[*index].contours.style, PathStyleKey::Fill(_)),
                    Part::Picture(_, _, radii, _, data) => (upright && !layers.made(data) || conics.holds(data)) && sides(radii) == [0.; 4] || even && conics.holds(data),
                    _ => false,
                }
        })
    }

    fn step_letters(&mut self, resolution: f32) {
        for (_, part) in &mut self.parts {
            if let Part::Glyph { params, zooms, .. } = part {
                params.font_size = text::raster_size(f32::from(params.font_size), *zooms, params.is_emoji, resolution);
            }
        }
    }

    fn write_key(&self, key: &mut Vec<u32>, resolution: f32, sigma: f32, drawn: &[Drawn]) {
        self.write_parts(key, resolution, sigma, drawn, |_| {});
    }

    fn write_parts(&self, key: &mut Vec<u32>, resolution: f32, sigma: f32, drawn: &[Drawn], mut ends: impl FnMut(usize)) {
        key.clear();
        let grid = |v: f32| if sigma == 0. { v.to_bits() } else { grid(v) };
        let [left, top, right, bottom] = edges(&self.bounds);
        let place = |b: &Bounds<Pixels>, key: &mut Vec<u32>| {
            let [l, t, r, b] = edges(b);
            key.extend([l - left, t - top, r - left, b - top].map(grid));
        };
        key.extend([resolution.to_bits(), sigma.to_bits(), grid(right - left), grid(bottom - top)]);
        for (clip, part) in &self.parts {
            place(&clip.intersect(&self.bounds), key);
            match part {
                Part::Quad(bounds, radii, ink, border, color) => {
                    key.push(2);
                    place(bounds, key);
                    key.extend(sides(radii).map(f32::to_bits));
                    key.extend([border.to_bits(), u32::from(Rgba::from(*color))]);
                    ink.sign(key);
                }
                Part::Path(index, bounds, ink) => {
                    let drawn = &drawn[*index].contours;
                    let (kind, width, miter) = match drawn.style {
                        PathStyleKey::Fill(even_odd) => (u32::from(even_odd), 0, 0),
                        PathStyleKey::Stroke { width, cap, join, miter } => (2 + cap * 4 + join * 16, width, miter),
                    };
                    key.extend([3, kind, width, miter, drawn.dash.len() as u32]);
                    key.extend(drawn.dash.iter().map(|v| v.to_bits()));
                    place(bounds, key);
                    key.push(drawn.steps.len() as u32);
                    for step in &drawn.steps {
                        match *step {
                            Step::Move(x, y) => key.extend([0, grid(x - left), grid(y - top)]),
                            Step::Line(x, y) => key.extend([1, grid(x - left), grid(y - top)]),
                            Step::Cubic([ax, ay, bx, by, x, y]) => {
                                key.extend([2, grid(ax - left), grid(ay - top), grid(bx - left), grid(by - top), grid(x - left), grid(y - top)]);
                            }
                            Step::Close => key.push(3),
                        }
                    }
                    ink.sign(key);
                }
                Part::Shadow(bounds, radii, sigma, color) => {
                    key.push(5);
                    place(bounds, key);
                    key.extend(sides(radii).map(f32::to_bits));
                    key.extend([sigma.to_bits(), u32::from(Rgba::from(*color))]);
                }
                Part::Picture(bounds, image, radii, opacity, data) => {
                    let id = data.id.0 as u64;
                    key.extend([6, id as u32, (id >> 32) as u32, opacity.to_bits()]);
                    place(bounds, key);
                    place(image, key);
                    key.extend(sides(radii).map(f32::to_bits));
                }
                Part::Layer(layer, bounds) => {
                    let (kind, opacity) = match layer {
                        Layer::Keep { clears } => (u32::from(*clears), 0.),
                        Layer::Mask => (2, 0.),
                        Layer::Over(opacity) => (3, *opacity),
                        Layer::Erase => (4, 0.),
                        Layer::Outside => (5, 0.),
                        Layer::Cross(progress) => (6, *progress),
                        Layer::Mix(blend, opacity) => (7 + blend.code(), *opacity),
                        Layer::Blur(sigma) => (u32::MAX, *sigma),
                    };
                    key.extend([8, kind, opacity.to_bits()]);
                    place(bounds, key);
                }
                Part::Blend(blend, bounds, radii, ink) => {
                    key.extend([9, blend.code()]);
                    place(bounds, key);
                    key.extend(sides(radii).map(f32::to_bits));
                    ink.sign(key);
                }
                Part::Turned(turned) => {
                    let id = turned.id;
                    key.extend([7, id as u32, (id >> 32) as u32]);
                    key.extend(turned.place.moved(-left, -top).bits());
                    key.extend([turned.opacity.to_bits(), turned.clips.len() as u32]);
                    for (clip, radii) in &turned.clips {
                        place(clip, key);
                        key.extend(radii.map(f32::to_bits));
                    }
                }
                Part::Glyph { origin, params, color, .. } => {
                    key.extend([4, params.font_id.0 as u32, params.glyph_id.0, f32::from(params.font_size).to_bits()]);
                    key.extend([grid(origin[0] - left), grid(origin[1] - top), u32::from(Rgba::from(*color))]);
                }
            }
            ends(key.len());
        }
    }

    fn size(&self, resolution: f32) -> [u32; 2] {
        let [left, top, right, bottom] = edges(&self.bounds);
        [right - left, bottom - top].map(|side| (side * resolution).ceil().max(1.) as u32)
    }

    fn draw(&self, resolution: f32, drawn: &[Drawn], sources: &mut Sources, glyphs: &mut Glyphs, detailed: bool) -> Option<Pixmap> {
        self.draw_sized(self.size(resolution), resolution, drawn, sources, glyphs, detailed)
    }

    fn draw_sized(&self, size: [u32; 2], resolution: f32, drawn: &[Drawn], sources: &mut Sources, glyphs: &mut Glyphs, detailed: bool) -> Option<Pixmap> {
        self.draw_within(&[], size, resolution, drawn, sources, glyphs, detailed)
    }

    fn view(&self, size: [u32; 2], resolution: f32) -> Transform {
        let [left, top, right, bottom] = edges(&self.bounds);
        let [sx, sy] = if self.fit_pixels { [size[0] as f32 / (right - left), size[1] as f32 / (bottom - top)] } else { [resolution; 2] };
        let [x, y] = self.start.unwrap_or_default();
        Transform::from_row(sx, 0., 0., sy, -left * sx - x as f32, -top * sy - y as f32)
    }

    fn level_rows(&self, size: [u32; 2], resolution: f32) -> Option<[u32; 2]> {
        let (view, height) = (self.view(size, resolution), size[1] as f32);
        let is_sharp = self.is_sharp && resolution > 0.;
        let mut rows = None;
        for (clip, part) in &self.parts {
            let Part::Quad(bounds, radii, ink, border, _) = part else { return None };
            let bounds = if is_sharp { as_painted(*bounds, resolution) } else { *bounds };
            let clip = if is_sharp { layer::whole_pixels(*clip, resolution) } else { *clip };
            if *border != 0. || *radii != Corners::default() || !ink.is_level() {
                return None;
            }
            for seen in [bounds, bounds.intersect(&clip).intersect(&self.bounds)] {
                let [_, top, _, bottom] = edges(&seen).map(|edge| (edge * view.sy + view.ty).clamp(0., height));
                if [top, bottom].iter().any(|edge| (edge - edge.round()).abs() > 1e-3) {
                    return None;
                }
                let own = [top, bottom].map(|edge| edge.round() as u32);
                if own[0] >= own[1] || rows.replace(own).is_some_and(|rows| rows != own) {
                    return None;
                }
            }
        }
        rows
    }

    fn draw_within(&self, cells: &[[i32; 4]], size: [u32; 2], resolution: f32, drawn: &[Drawn], sources: &mut Sources, glyphs: &mut Glyphs, detailed: bool) -> Option<Pixmap> {
        if cells.is_empty() && let Some([first, end]) = self.level_rows(size, resolution).filter(|[first, end]| end - first > 2) {
            let view = self.view(size, resolution);
            let row = |y: u32| [y, y + 1].map(|edge| (edge as f32 - view.ty) / view.sy);
            let mut map = self.draw_band(Some(row(first)), cells, size, resolution, drawn, sources, glyphs, detailed)?;
            let last = self.draw_band(Some(row(end - 1)), cells, size, resolution, drawn, sources, glyphs, detailed)?;
            let width = map.width() as usize * 4;
            let [from, to] = [first, end - 1].map(|y| y as usize * width);
            if map.data()[from..from + width] == last.data()[to..to + width] {
                for y in first + 1..end {
                    map.data_mut().copy_within(from..from + width, y as usize * width);
                }
                return Some(map);
            }
        }
        self.draw_band(None, cells, size, resolution, drawn, sources, glyphs, detailed)
    }

    fn draw_band(&self, band: Option<[f32; 2]>, cells: &[[i32; 4]], size: [u32; 2], resolution: f32, drawn: &[Drawn], sources: &mut Sources, glyphs: &mut Glyphs, detailed: bool) -> Option<Pixmap> {
        if self.mixed_area(resolution) > MIXED_AREA {
            return None;
        }
        let [left, top, ..] = edges(&self.bounds);
        let mut map = Pixmap::new(size[0], size[1])?;
        let view = self.view(size, resolution);
        let [sx, sy] = [view.sx, view.sy];
        let [x, y] = self.start.unwrap_or_default();
        let near = self.start.map(|_| rect(left + (x - 1) as f32 / sx, top + (y - 1) as f32 / sy, (size[0] + 2) as f32 / sx, (size[1] + 2) as f32 / sy));
        let areas: Vec<_> = cells.iter().map(|[l, t, r, b]| rect(left + (l - EDGE_CELLS) as f32 / sx, top + (t - EDGE_CELLS) as f32 / sy, (r - l + 2 * EDGE_CELLS) as f32 / sx, (b - t + 2 * EDGE_CELLS) as f32 / sy)).collect();
        let is_far = |area: &Bounds<Pixels>| near.is_some_and(|near| !near.intersects(area)) || !cells.is_empty() && !areas.iter().any(|near| near.intersects(area));
        let mut mask: Option<(Bounds<Pixels>, Mask)> = None;
        let mut kept: Vec<Pixmap> = Vec::new();
        let is_sharp = self.is_sharp && resolution > 0.;
        let place = |bounds: &Bounds<Pixels>| if is_sharp { as_painted(*bounds, resolution) } else { *bounds };
        let on_grid = [left * sx, top * sy].iter().all(|v| (v - v.round()).abs() < 1e-4);
        let outward = |bounds: &Bounds<Pixels>| {
            let [l, t, r, b] = edges(bounds);
            Bounds::from_corners(
                gpui::point(px((l * sx + 1e-4).floor() / sx), px((t * sy + 1e-4).floor() / sy)),
                gpui::point(px((r * sx - 1e-4).ceil() / sx), px((b * sy - 1e-4).ceil() / sy)),
            )
        };
        let pad = px(1. / resolution.max(1.));
        let inside_clip = |b: Bounds<Pixels>, clip: &Bounds<Pixels>| {
            let b = b.dilate(pad);
            b.left() >= clip.left() && b.top() >= clip.top() && b.right() <= clip.right() && b.bottom() <= clip.bottom()
        };
        for (idx, ((clip, part), area)) in self.parts.iter().zip(&self.areas).enumerate() {
            if is_far(area) && !matches!(part, Part::Layer(..)) {
                continue;
            }
            let clip = &if is_sharp { layer::whole_pixels(*clip, resolution) } else { *clip };
            let whole = self.bounds.intersect(clip) == self.bounds;
            let glyph_rect_clip = matches!(part, Part::Glyph { .. }) && is_sharp && !self.fit_pixels;
            let unmasked = whole || glyph_rect_clip || match part {
                Part::Quad(bounds, ..) => inside_clip(place(bounds), clip),
                Part::Shadow(bounds, _, sigma, _) => inside_clip(bounds.dilate(px(blur::REACH * sigma)), clip),
                Part::Picture(bounds, image, ..) => inside_clip(bounds.intersect(image), clip),
                Part::Blend(_, bounds, ..) => inside_clip(*bounds, clip),
                _ => false,
            };
            if !unmasked && mask.as_ref().is_none_or(|(known, _)| known != clip) {
                let [l, t, r, b] = edges(&clip.intersect(&self.bounds));
                let mut made = Mask::new(size[0], size[1])?;
                made.fill_path(&PathBuilder::from_rect(Rect::from_ltrb(l, t, r, b)?), FillRule::Winding, true, view);
                mask = Some((*clip, made));
            }
            let mask = mask.as_ref().filter(|_| !unmasked).map(|(_, mask)| mask);
            match part {
                Part::Quad(bounds, radii, ink, border, color) => {
                    let bounds = &place(bounds);
                    let border = &if is_sharp && *border > 0. { ((border * resolution - 0.5).ceil().max(1.)) / resolution } else { *border };
                    let (area, radii) = (edges(bounds), sides(radii));
                    let area = band.map_or(area, |[up, down]| [area[0], area[1].max(up), area[2], area[3].min(down)]);
                    if *border == 0. && radii == [0.; 4] && mask.is_none() && !self.fit_pixels
                        && let Ink::Solid(fill) = ink && fill.a >= 1.
                        && fill_opaque_rect(&mut map, area, *fill, view, cells)
                    {
                        continue;
                    }
                    let under = if *border > 0. && color.a == 1. { border / 2. } else { 0. };
                    let mut path = PathBuilder::new();
                    rounded(&mut path, [area[0] + under, area[1] + under, area[2] - under, area[3] - under], radii.map(|v| (v - under).max(0.)));
                    if let (Some(path), Some(paint)) = (path.finish(), ink.paint(bounds)) {
                        map.fill_path(&path, &paint, FillRule::Winding, view, mask);
                    }
                    if *border > 0. {
                        let [l, t, r, b] = area;
                        let mut path = PathBuilder::new();
                        rounded(&mut path, area, radii);
                        if r - l > 2. * border && b - t > 2. * border {
                            rounded(&mut path, [l + border, t + border, r - border, b - border], radii.map(|v| (v - border).max(0.)));
                        }
                        if let (Some(path), Some(paint)) = (path.finish(), Ink::Solid(*color).paint(bounds)) {
                            map.fill_path(&path, &paint, FillRule::EvenOdd, view, mask);
                        }
                    }
                }
                Part::Path(index, bounds, ink) => {
                    let drawn = &drawn[*index].contours;
                    let (Some(path), Some(paint)) = (drawn.soft_path.get_or_init(|| outline(&drawn.steps)).as_ref(), ink.paint(bounds)) else { continue };
                    match drawn.style {
                        PathStyleKey::Fill(even_odd) => map.fill_path(&path, &paint, rule(even_odd), view, mask),
                        PathStyleKey::Stroke { width, cap, join, miter } => {
                            map.stroke_path(&path, &paint, &stroke(f32::from_bits(width), f32::from_bits(miter), cap, join, &drawn.dash, 0.), view, mask);
                        }
                    }
                }
                Part::Shadow(bounds, radii, sigma, color) => {
                    let shadow_hidden = (on_grid && !self.fit_pixels && resolution > 0.).then(|| {
                        let (next_clip, next_part) = self.parts.get(idx + 1)?;
                        let next_clip = if is_sharp { layer::whole_pixels(*next_clip, resolution) } else { *next_clip };
                        let shared = next_clip.intersect(clip);
                        match next_part {
                            Part::Quad(qbounds, qradii, Ink::Solid(qcolor), qborder, _) if qcolor.a >= 1. => {
                                let qb = place(qbounds);
                                let qb_border = if is_sharp && *qborder > 0. { ((*qborder * resolution - 0.5).ceil().max(1.)) / resolution } else { *qborder };
                                hidden::inside_exact(&qb.dilate(-px(qb_border)), qradii, CornerCurve::Circular, &shared, resolution, qb_border == 0.)
                            }
                            Part::Picture(pbounds, pimage, pradii, popacity, pdata) if *popacity >= 1. && media::is_opaque(pdata) => {
                                hidden::inside_exact(&pbounds.intersect(pimage), pradii, CornerCurve::Circular, &shared, resolution, true)
                            }
                            _ => None,
                        }
                    }).flatten();
                    let area = edges(bounds);
                    let reach = blur::REACH * sigma;
                    let place_rect = [area[0] - reach, area[1] - reach, area[2] + reach, area[3] + reach];
                    let mut strip_areas = [[0.0f32; 4]; 4];
                    let strip_count = if let Some(occluded) = shadow_hidden {
                        let [l, t, r, b] = place_rect;
                        let seen = rect(l, t, r - l, b - t).intersect(&outward(clip)).intersect(&outward(&self.bounds));
                        let mut count = 0usize;
                        for strip in hidden::around(seen, occluded) {
                            if !is_far(&strip) {
                                strip_areas[count] = edges(&strip);
                                count += 1;
                            }
                        }
                        if count == 0 {
                            continue;
                        }
                        count
                    } else {
                        strip_areas[0] = place_rect;
                        1
                    };
                    let is_black = channels(*color)[..3] == [0.; 3] && view.kx == 0. && view.ky == 0.;
                    let is_stamped = if is_black {
                        sources.alpha_shadow([area[2] - area[0], area[3] - area[1]], sides(radii), *sigma, *color, resolution, |shadow_alpha| {
                            for strip in &strip_areas[..strip_count] {
                                stamp_alpha(&mut map, shadow_alpha, place_rect, *strip, view, mask, cells);
                            }
                        })
                    } else {
                        sources.shadow([area[2] - area[0], area[3] - area[1]], sides(radii), *sigma, *color, resolution, |map_of_shadow| {
                            for strip in &strip_areas[..strip_count] {
                                stamp(&mut map, map_of_shadow, place_rect, *strip, [0.; 4], 1., view, mask, cells);
                            }
                        })
                    };
                    if !is_stamped {
                        let mut path = PathBuilder::new();
                        rounded(&mut path, area, sides(radii));
                        if let (Some(path), Some(paint)) = (path.finish(), Ink::Solid(*color).paint(bounds)) {
                            map.fill_path(&path, &paint, FillRule::Winding, view, mask);
                        }
                    }
                }
                Part::Picture(bounds, image, radii, opacity, data) => {
                    let side = f32::from(image.size.width.max(image.size.height)) * resolution;
                    let most = if detailed { blur::source_side(side) } else { blur::SOURCE_SIDE };
                    let img_edges = edges(image);
                    let area = edges(&bounds.intersect(image));
                    let rad = sides(radii);
                    if rad == [0.; 4] && mask.is_none() && *opacity >= 1. && view.kx == 0. && view.ky == 0. && media::is_opaque(data)
                        && stamp_opaque_cached(&mut map, sources, data, most, img_edges, area, view, cells)
                    {
                        continue;
                    }
                    let source = source(sources, data, most)?;
                    stamp(&mut map, source, img_edges, area, rad, *opacity, view, mask, cells);
                }
                Part::Blend(blend, bounds, radii, ink) => {
                    let [l, t, r, b] = edges(bounds);
                    let place = Bounds { origin: point((l - left) * sx - x as f32, (t - top) * sy - y as f32), size: gpui::size((r - l) * sx, (b - t) * sy) };
                    let radii = radii.clamp_radii_for_quad_size(bounds.size).map(|radius| f32::from(*radius) * resolution);
                    let look = match ink {
                        Ink::Solid(color) => blend.look(place, radii, 0., &[(0., *color)]),
                        Ink::Gradient(angle, stops) => blend.look(place, radii, *angle, stops),
                    };
                    Tint::new(&look).mix(*blend, map.data_mut().as_chunks_mut::<4>().0, size[0] as usize, mask.map(Mask::data));
                }
                Part::Layer(Layer::Keep { clears }, _) => {
                    kept.push(map.clone());
                    if *clears {
                        map.fill(Color::TRANSPARENT);
                    }
                }
                Part::Layer(layer, _) => {
                    let first = kept.len().checked_sub(layer.reads())?;
                    let images: Vec<Pixmap> = kept.drain(first..).collect();
                    combine(&mut map, *layer, &images);
                }
                Part::Turned(turned) => {
                    let (EffectContents::Pixels(pixels), [width, height]) = (&turned.picture.contents, turned.picture.texture.size) else { return None };
                    let mut rounds: Option<Mask> = None;
                    for (clip, radii) in &turned.clips {
                        let mut path = PathBuilder::new();
                        rounded(&mut path, edges(clip), *radii);
                        let path = path.finish()?;
                        if let Some(mask) = &mut rounds {
                            mask.intersect_path(&path, FillRule::Winding, true, view);
                        } else if let Some(mask) = mask {
                            rounds.insert(mask.clone()).intersect_path(&path, FillRule::Winding, true, view);
                        } else {
                            rounds.insert(Mask::new(size[0], size[1])?).fill_path(&path, FillRule::Winding, true, view);
                        }
                    }
                    let source = PixmapRef::from_bytes(pixels, width, height)?;
                    if turned.place.is_flat() {
                        let shader = Pattern::new(source, SpreadMode::Pad, FilterQuality::Bilinear, turned.opacity, blended(turned.place.flat));
                        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
                        let path = PathBuilder::from_rect(Rect::from_xywh(0., 0., width as f32, height as f32)?).transform(turned.place.flat)?;
                        map.fill_path(&path, &paint, FillRule::Winding, view, rounds.as_ref().or(mask));
                    } else {
                        let Some((sheet, [x, y])) = projected(&turned.place, source, &turned.bounds().intersect(&self.bounds).intersect(clip), [left + x as f32 / sx, top + y as f32 / sy], [sx, sy], size) else { continue };
                        let paint = PixmapPaint { opacity: turned.opacity, ..PixmapPaint::default() };
                        map.draw_pixmap(x, y, sheet.as_ref(), &paint, Transform::identity(), rounds.as_ref().or(mask));
                    }
                }
                Part::Glyph { origin, params, color, .. } => {
                    let mut params = RenderGlyphParams { scale_factor: resolution, ..params.clone() };
                    let is_emoji = params.is_emoji;
                    let mut at = glyphs::panel_spot(*origin, [left, top], resolution);
                    if is_sharp {
                        let (spot, variant) = text::device_spot(*origin, params.font_size, is_emoji, resolution);
                        params.subpixel_variant.x = variant;
                        at = [spot[0] - (left * resolution).round() as i32, spot[1] - (top * resolution).round() as i32];
                    }
                    let Glyph { place, pixels, .. } = glyph(glyphs, params, *color)?;
                    let [gx, gy] = [at[0] + place.origin.x.0 - x, at[1] + place.origin.y.0 - y];
                    let clip_box = (!whole && glyph_rect_clip).then(|| {
                        let [cl, ct, cr, cb] = edges(&clip.intersect(&self.bounds));
                        [
                            ((cl - left) * sx - x as f32).round() as i32,
                            ((ct - top) * sy - y as f32).round() as i32,
                            ((cr - left) * sx - x as f32).round() as i32,
                            ((cb - top) * sy - y as f32).round() as i32,
                        ]
                    });
                    if is_emoji {
                        overlay(&mut map, [gx, gy], place.size.width.0, pixels, channels(*color)[3], mask, clip_box);
                    } else {
                        cover(&mut map, [gx, gy], place.size.width.0, pixels, channels(*color), mask, clip_box);
                    }
                }
            }
        }
        Some(map)
    }
}

fn combine(map: &mut Pixmap, layer: Layer, kept: &[Pixmap]) {
    let pixels = map.data_mut().as_chunks_mut::<4>().0;
    let first = kept[0].data().as_chunks::<4>().0;
    match layer {
        Layer::Keep { .. } | Layer::Blur(_) => {}
        Layer::Mix(blend, opacity) => blend.mix_layer(opacity, pixels, first),
        Layer::Mask => {
            let second = kept.last().unwrap_or(&kept[0]).data().as_chunks::<4>().0;
            for ((drawn, first), second) in pixels.iter_mut().zip(first).zip(second) {
                match drawn[3] {
                    0 => *drawn = *first,
                    255 => *drawn = *second,
                    a => {
                        let alpha = f32::from(a) / 255.;
                        let inv = 1. - alpha;
                        *drawn = [0, 1, 2, 3].map(|i| (f32::from(first[i]) * inv + f32::from(second[i]) * alpha + 0.5) as u8);
                    }
                }
            }
        }
        Layer::Cross(progress) => {
            for ((drawn, first), second) in pixels.iter_mut().zip(first).zip(kept[1].data().as_chunks::<4>().0) {
                let top = [0, 1, 2, 3].map(|i| f32::from(second[i]) * (1. - progress) + f32::from(drawn[i]) * progress);
                let inv = 1. - top[3] / 255.;
                *drawn = [0, 1, 2, 3].map(|i| (top[i] + f32::from(first[i]) * inv + 0.5) as u8);
            }
        }
        Layer::Over(opacity) => {
            for (drawn, first) in pixels.iter_mut().zip(first) {
                if *drawn == [0, 0, 0, 0] {
                    *drawn = *first;
                    continue;
                }
                if opacity == 1. && drawn[3] == 255 {
                    continue;
                }
                let inv = 1. - (f32::from(drawn[3]) / 255.) * opacity;
                *drawn = [0, 1, 2, 3].map(|i| (f32::from(drawn[i]) * opacity + f32::from(first[i]) * inv + 0.5) as u8);
            }
        }
        Layer::Erase => {
            for (drawn, first) in pixels.iter_mut().zip(first) {
                match drawn[3] {
                    0 => *drawn = *first,
                    255 => *drawn = [0, 0, 0, 0],
                    a => {
                        let inv = 1. - f32::from(a) / 255.;
                        *drawn = first.map(|v| (f32::from(v) * inv + 0.5) as u8);
                    }
                }
            }
        }
        Layer::Outside => {
            for (drawn, first) in pixels.iter_mut().zip(first) {
                match first[3] {
                    0 => {}
                    255 => *drawn = [0, 0, 0, 0],
                    a => {
                        let inv = 1. - f32::from(a) / 255.;
                        *drawn = drawn.map(|v| (f32::from(v) * inv + 0.5) as u8);
                    }
                }
            }
        }
    }
}

fn source<'a>(sources: &'a mut Sources, data: &Arc<RenderImage>, most: u32) -> Option<&'a Pixmap> {
    let key = (data.id.0, most);
    if !sources.pictures.contains_key(&key) {
        let size = data.size(0);
        let size = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
        let (width, height, mut small) = blur::reduce_to(most, data.as_bytes(0)?.as_chunks::<4>().0, size, data.is_premultiplied(0));
        for pixel in small.as_chunks_mut::<4>().0 {
            let [b, g, r, a] = pixel.map(u32::from);
            *pixel = (r.min(a) | g.min(a) << 8 | b.min(a) << 16 | a << 24).to_le_bytes();
        }
        let map = Pixmap::from_vec(small, IntSize::from_wh(width, height)?)?;
        sources.pictures.insert(key, Source { map, used: true });
    }
    let source = sources.pictures.get_mut(&key)?;
    source.used = true;
    Some(&source.map)
}

fn glyph(glyphs: &mut Glyphs, params: RenderGlyphParams, color: Hsla) -> Option<&Glyph> {
    let ink = if params.is_emoji { 0 } else { u32::from(Rgba::from(color)) };
    let glyph = match glyphs.entry((params, ink)) {
        Entry::Occupied(known) => known.into_mut(),
        Entry::Vacant(new) => {
            let params = &new.key().0;
            let (place, pixels) = if params.is_emoji { emoji(params)? } else { letter(params, color)? };
            new.insert(Glyph { place, pixels, used: true })
        }
    };
    glyph.used = true;
    Some(glyph)
}

fn letter(params: &RenderGlyphParams, color: Hsla) -> Option<(Bounds<DevicePixels>, Vec<u8>)> {
    if cfg!(target_os = "macos") {
        return text::raster(params);
    }
    let (place, mut pixels) = text::system()?.glyph_coverage(params, color).ok()?;
    let weights = weights(color);
    pixels.iter_mut().for_each(|pixel| *pixel = weights[usize::from(*pixel)]);
    Some((place, pixels))
}

fn weights(color: Hsla) -> [u8; 256] {
    static CORRECTION: LazyLock<GlyphCorrection> = LazyLock::new(GlyphCorrection::from_env);
    let GlyphCorrection { gamma_ratios: [x, y, z, w], grayscale_enhanced_contrast, .. } = *CORRECTION;
    let [r, g, b, _] = channels(color);
    let brightness = 0.3 * r + 0.59 * g + 0.11 * b;
    let contrast = grayscale_enhanced_contrast * (4. * (0.75 - brightness)).clamp(0., 1.);
    from_fn(|coverage| {
        let coverage = coverage as f32 / 255.;
        let weight = coverage * (contrast + 1.) / (coverage * contrast + 1.);
        let gamma = (x * brightness + y) * weight + z * brightness + w;
        ((weight + weight * (1. - weight) * gamma).clamp(0., 1.) * 255.).round() as u8
    })
}

fn emoji(params: &RenderGlyphParams) -> Option<(Bounds<DevicePixels>, Vec<u8>)> {
    let (place, mut pixels) = text::emoji(params)?;
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    Some((place, pixels))
}

fn stamp(map: &mut Pixmap, picture: &Pixmap, [l, t, r, b]: [f32; 4], area: [f32; 4], radii: [f32; 4], opacity: f32, view: Transform, mask: Option<&Mask>, cells: &[[i32; 4]]) {
    let (across, down) = ((r - l) / picture.width() as f32, (b - t) / picture.height() as f32);
    let mut path = PathBuilder::new();
    rounded(&mut path, area, radii);
    let Some(path) = path.finish().and_then(|path| path.transform(view)) else { return };
    let place = Transform::from_row(across, 0., 0., down, l, t).post_concat(view);
    let (path, rule) = stretch::stretch(map, picture, place, opacity, mask, &path, radii, view, cells).map_or((path, FillRule::Winding), |rim| (rim, FillRule::EvenOdd));
    let shader = Pattern::new(picture.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, opacity, place);
    map.fill_path(&path, &Paint { shader, anti_alias: true, ..Paint::default() }, rule, Transform::identity(), mask);
}

fn stamp_opaque_cached(map: &mut Pixmap, sources: &mut Sources, data: &Arc<RenderImage>, most: u32, img: [f32; 4], area: [f32; 4], view: Transform, cells: &[[i32; 4]]) -> bool {
    let x0 = area[0] * view.sx + view.tx;
    let y0 = area[1] * view.sy + view.ty;
    let x1 = area[2] * view.sx + view.tx;
    let y1 = area[3] * view.sy + view.ty;
    if [x0, y0, x1, y1].iter().any(|v| (v - v.round()).abs() > 1e-4) {
        return false;
    }
    let (mw, mh) = (map.width() as i32, map.height() as i32);
    let dx0 = (x0.round() as i32).clamp(0, mw) as u32;
    let dy0 = (y0.round() as i32).clamp(0, mh) as u32;
    let dx1 = (x1.round() as i32).clamp(0, mw) as u32;
    let dy1 = (y1.round() as i32).clamp(0, mh) as u32;
    if dx0 >= dx1 || dy0 >= dy1 {
        return true;
    }
    let (w, h) = (dx1 - dx0, dy1 - dy0);
    let area_px = w as usize * h as usize;
    if area_px > STRETCHED_AREA {
        return false;
    }
    let il = img[0] * view.sx + view.tx - dx0 as f32;
    let it = img[1] * view.sy + view.ty - dy0 as f32;
    let iw = (img[2] - img[0]) * view.sx;
    let ih = (img[3] - img[1]) * view.sy;
    if iw <= 0. || ih <= 0. {
        return false;
    }
    let key = [
        data.id.0 as u64,
        u64::from(most),
        (u64::from(w) << 32) | u64::from(h),
        (u64::from(il.to_bits()) << 32) | u64::from(it.to_bits()),
        (u64::from(iw.to_bits()) << 32) | u64::from(ih.to_bits()),
    ];
    let blit = |dst: &mut Pixmap, cached: &Pixmap| {
        let dst_stride = dst.width() as usize * 4;
        let src_stride = w as usize * 4;
        let dst_data = dst.data_mut();
        let src_data = cached.data();
        if cells.is_empty() {
            for row in 0..h as usize {
                let d_off = (dy0 as usize + row) * dst_stride + dx0 as usize * 4;
                let s_off = row * src_stride;
                dst_data[d_off..d_off + src_stride].copy_from_slice(&src_data[s_off..s_off + src_stride]);
            }
        } else {
            for &[cl, ct, cr, cb] in cells {
                let bx0 = (cl.max(0) as u32).max(dx0);
                let by0 = (ct.max(0) as u32).max(dy0);
                let bx1 = (cr.max(0) as u32).min(dx1);
                let by1 = (cb.max(0) as u32).min(dy1);
                if bx0 >= bx1 || by0 >= by1 {
                    continue;
                }
                let span = (bx1 - bx0) as usize * 4;
                for row in by0..by1 {
                    let d_off = row as usize * dst_stride + bx0 as usize * 4;
                    let s_off = (row - dy0) as usize * src_stride + (bx0 - dx0) as usize * 4;
                    dst_data[d_off..d_off + span].copy_from_slice(&src_data[s_off..s_off + span]);
                }
            }
        }
    };
    if let Some(entry) = sources.stretched.get_mut(&key) {
        entry.used = true;
        blit(map, &entry.map);
        return true;
    }
    if !cells.is_empty() || sources.stretched_pixels + area_px > STRETCHED_AREA {
        return false;
    }
    let Some(src) = source(sources, data, most) else { return false };
    if w <= src.width() && h <= src.height() {
        return false;
    }
    let Some(mut cached) = Pixmap::new(w, h) else { return false };
    stamp(&mut cached, src, [il, it, il + iw, it + ih], [0., 0., w as f32, h as f32], [0.; 4], 1., Transform::identity(), None, &[]);
    blit(map, &cached);
    sources.stretched_pixels += area_px;
    sources.stretched.insert(key, Source { map: cached, used: true });
    true
}

fn stamp_alpha(map: &mut Pixmap, picture: &AlphaShadow, [l, t, r, b]: [f32; 4], area: [f32; 4], view: Transform, mask: Option<&Mask>, cells: &[[i32; 4]]) {
    let (pw, ph) = (picture.width, picture.height);
    if pw == 0 || ph == 0 || r <= l || b <= t {
        return;
    }
    let place = Transform::from_row((r - l) / pw as f32, 0., 0., (b - t) / ph as f32, l, t).post_concat(view);
    let Some(from) = place.invert() else { return };
    let ax0 = area[0] * view.sx + view.tx;
    let ay0 = area[1] * view.sy + view.ty;
    let ax1 = area[2] * view.sx + view.tx;
    let ay1 = area[3] * view.sy + view.ty;
    let (mw, mh) = (map.width() as i32, map.height() as i32);
    let x0 = (ax0.floor() as i32).clamp(0, mw) as usize;
    let y0 = (ay0.floor() as i32).clamp(0, mh) as usize;
    let x1 = (ax1.ceil() as i32).clamp(0, mw) as usize;
    let y1 = (ay1.ceil() as i32).clamp(0, mh) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let last_x = (pw as f32).next_down();
    let last_y = (ph as f32).next_down();
    let stride = map.width() as usize;
    let src_stride = pw as usize;
    let src = picture.pixels.as_slice();
    let dst = map.data_mut().as_chunks_mut::<4>().0;
    let mask_data = mask.map(Mask::data);
    let whole = [[x0 as i32, y0 as i32, x1 as i32, y1 as i32]];
    let boxes = if cells.is_empty() { &whole[..] } else { cells };
    let mut xs = Vec::new();
    for &[cl, ct, cr, cb] in boxes {
        let bx0 = (cl.max(0) as usize).max(x0);
        let by0 = (ct.max(0) as usize).max(y0);
        let bx1 = (cr.max(0) as usize).min(x1);
        let by1 = (cb.max(0) as usize).min(y1);
        if bx0 >= bx1 || by0 >= by1 {
            continue;
        }
        let span = bx1 - bx0;
        xs.clear();
        xs.reserve(span);
        for col in bx0..bx1 {
            let cov = ((col as f32 + 1.).min(ax1) - (col as f32).max(ax0)).clamp(0., 1.);
            let at = (col as f32 + 0.5) * from.sx + from.tx;
            let first = at - 0.5;
            let far = (at + 0.5) - (at + 0.5).floor();
            let c0 = first.max(0.).min(last_x) as usize;
            let c1 = (first + 1.).max(0.).min(last_x) as usize;
            xs.push((c0, c1, 1. - far, far, cov));
        }
        for row in by0..by1 {
            let cov_y = ((row as f32 + 1.).min(ay1) - (row as f32).max(ay0)).clamp(0., 1.);
            if cov_y == 0. {
                continue;
            }
            let at = (row as f32 + 0.5) * from.sy + from.ty;
            let first = at - 0.5;
            let far = (at + 0.5) - (at + 0.5).floor();
            let r0 = first.max(0.).min(last_y) as usize;
            let r1 = (first + 1.).max(0.).min(last_y) as usize;
            let wy0 = 1. - far;
            let wy1 = far;
            let s0 = &src[r0 * src_stride..r0 * src_stride + src_stride];
            let s1 = &src[r1 * src_stride..r1 * src_stride + src_stride];
            let base = row * stride + bx0;
            let dst_row = &mut dst[base..base + span];
            let mask_row = mask_data.map(|m| &m[base..base + span]);
            for (i, &(c0, c1, wx0, wx1, cov_x)) in xs.iter().enumerate() {
                let (a00, a10, a01, a11) = (s0[c0], s0[c1], s1[c0], s1[c1]);
                if (a00 | a10 | a01 | a11) == 0 {
                    continue;
                }
                let mut alpha = ((f32::from(a00) * wx0 + f32::from(a10) * wx1) * wy0
                    + (f32::from(a01) * wx0 + f32::from(a11) * wx1) * wy1)
                    * LEVEL
                    * cov_x
                    * cov_y;
                if let Some(mr) = mask_row {
                    let m = mr[i];
                    if m == 0 {
                        continue;
                    }
                    if m < 255 {
                        alpha *= f32::from(m) * LEVEL;
                    }
                }
                if alpha <= 0. {
                    continue;
                }
                let clear = 1. - alpha;
                let p = &mut dst_row[i];
                let r = (f32::from(p[0]) * clear).clamp(0., 255.);
                let g = (f32::from(p[1]) * clear).clamp(0., 255.);
                let b = (f32::from(p[2]) * clear).clamp(0., 255.);
                let a = (f32::from(p[3]) * clear + alpha * 255.).clamp(0., 255.);
                p[0] = ((r + WHOLE_FLOATS).to_bits() & 255) as u8;
                p[1] = ((g + WHOLE_FLOATS).to_bits() & 255) as u8;
                p[2] = ((b + WHOLE_FLOATS).to_bits() & 255) as u8;
                p[3] = ((a + WHOLE_FLOATS).to_bits() & 255) as u8;
            }
        }
    }
}

impl Sources {
    fn sweep(&mut self) {
        self.pictures.retain(|_, source| std::mem::take(&mut source.used));
        self.stretched.retain(|_, source| std::mem::take(&mut source.used));
        self.stretched_pixels = self.stretched.values().map(|source| source.map.pixels().len()).sum();
        self.shadows.retain(|_, haze| std::mem::take(&mut haze.used));
        self.shadow_pixels = self.shadows.values().map(|haze| haze.map.pixels().len()).sum();
        self.alpha_shadows.retain(|_, haze| std::mem::take(&mut haze.used));
        self.alpha_shadow_bytes = self.alpha_shadows.values().map(|haze| haze.shadow.pixels.len()).sum();
    }

    fn alpha_shadow(&mut self, size: [f32; 2], radii: [f32; 4], sigma: f32, color: Hsla, resolution: f32, draw: impl FnOnce(&AlphaShadow)) -> bool {
        let size = size.map(|v| (v * 1024.).round() / 1024.);
        let [w, h] = size.map(f32::to_bits);
        let [tl, tr, br, bl] = radii.map(f32::to_bits);
        let key = [w, h, tl, tr, br, bl, sigma.to_bits(), u32::from(Rgba::from(color)), resolution.to_bits()];
        if let Some(haze) = self.alpha_shadows.get_mut(&key) {
            haze.used = true;
            draw(&haze.shadow);
            return true;
        }
        let Some(built) = build_alpha_shadow(size, radii, sigma, color, resolution) else { return false };
        draw(&built);
        let bytes = self.alpha_shadow_bytes + built.pixels.len();
        if bytes <= ALPHA_SHADOW_BYTES {
            self.alpha_shadow_bytes = bytes;
            self.alpha_shadows.insert(key, AlphaHaze { shadow: built, used: true });
        }
        true
    }

    fn shadow(&mut self, size: [f32; 2], radii: [f32; 4], sigma: f32, color: Hsla, resolution: f32, stamp: impl FnOnce(&Pixmap)) -> bool {
        let [w, h] = size.map(f32::to_bits);
        let [tl, tr, br, bl] = radii.map(f32::to_bits);
        let key = [w, h, tl, tr, br, bl, sigma.to_bits(), u32::from(Rgba::from(color)), resolution.to_bits()];
        if let Some(haze) = self.shadows.get_mut(&key) {
            haze.used = true;
            stamp(&haze.map);
            return true;
        }
        let Some(map) = shadow(size, radii, sigma, color, resolution) else { return false };
        stamp(&map);
        let pixels = self.shadow_pixels + map.pixels().len();
        if pixels <= SHADOW_AREA {
            self.shadow_pixels = pixels;
            self.shadows.insert(key, Haze { map, used: true });
        }
        true
    }
}

fn build_alpha_shadow(size: [f32; 2], radii: [f32; 4], sigma: f32, color: Hsla, resolution: f32) -> Option<AlphaShadow> {
    let shape = blur::Shape::new(size, [0., 0., size[0], size[1]], sigma)?;
    let resolution = resolution.min(CELLS_PER_SIGMA / sigma).min(MAX_SIDE / size[0].max(size[1]));
    let mut map = Pixmap::new((size[0] * resolution).ceil().max(1.) as u32, (size[1] * resolution).ceil().max(1.) as u32)?;
    let mut path = PathBuilder::new();
    rounded(&mut path, [0., 0., size[0], size[1]], radii);
    let paint = Paint { shader: Shader::SolidColor(skia(color)), anti_alias: true, ..Paint::default() };
    let view = Transform::from_scale(map.width() as f32 / size[0], map.height() as f32 / size[1]);
    map.fill_path(&path.finish()?, &paint, FillRule::Winding, view, None);
    let (source, extent) = (map.data().as_chunks::<4>().0, (map.width(), map.height()));
    let soft = blur_last::<1>(source, extent, true, shape)?;
    Some(AlphaShadow { width: soft.width, height: soft.height, pixels: soft.pixels })
}

fn shadow(size: [f32; 2], radii: [f32; 4], sigma: f32, color: Hsla, resolution: f32) -> Option<Pixmap> {
    let shape = blur::Shape::new(size, [0., 0., size[0], size[1]], sigma)?;
    let resolution = resolution.min(CELLS_PER_SIGMA / sigma).min(MAX_SIDE / size[0].max(size[1]));
    let mut map = Pixmap::new((size[0] * resolution).ceil().max(1.) as u32, (size[1] * resolution).ceil().max(1.) as u32)?;
    let mut path = PathBuilder::new();
    rounded(&mut path, [0., 0., size[0], size[1]], radii);
    let paint = Paint { shader: Shader::SolidColor(skia(color)), anti_alias: true, ..Paint::default() };
    let view = Transform::from_scale(map.width() as f32 / size[0], map.height() as f32 / size[1]);
    map.fill_path(&path.finish()?, &paint, FillRule::Winding, view, None);
    let (source, extent) = (map.data().as_chunks::<4>().0, (map.width(), map.height()));
    let soft = if channels(color)[..3] == [0.; 3] {
        let soft = blur_last::<1>(source, extent, true, shape)?;
        blur::Blurred { pixels: soft.pixels.iter().flat_map(|alpha| [0, 0, 0, *alpha]).collect(), ..soft }
    } else {
        blur(source, extent, true, shape)?
    };
    Pixmap::from_vec(soft.pixels, IntSize::from_wh(soft.width, soft.height)?)
}

fn fill_opaque_rect(map: &mut Pixmap, [l, t, r, b]: [f32; 4], color: Hsla, view: Transform, cells: &[[i32; 4]]) -> bool {
    if view.kx != 0. || view.ky != 0. {
        return false;
    }
    let x0 = l * view.sx + view.tx;
    let y0 = t * view.sy + view.ty;
    let x1 = r * view.sx + view.tx;
    let y1 = b * view.sy + view.ty;
    if [x0, y0, x1, y1].iter().any(|v| (v - v.round()).abs() > 1e-4) {
        return false;
    }
    let (w, h) = (map.width() as i32, map.height() as i32);
    let left = (x0.round() as i32).clamp(0, w) as usize;
    let top = (y0.round() as i32).clamp(0, h) as usize;
    let right = (x1.round() as i32).clamp(0, w) as usize;
    let bottom = (y1.round() as i32).clamp(0, h) as usize;
    if left >= right || top >= bottom {
        return true;
    }
    let pixel = skia(color).to_color_u8().premultiply();
    let bytes = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
    let stride = map.width() as usize;
    let rows = map.data_mut().as_chunks_mut::<4>().0;
    if cells.is_empty() {
        for row in rows[top * stride..bottom * stride].chunks_exact_mut(stride) {
            row[left..right].fill(bytes);
        }
    } else {
        for &[cl, ct, cr, cb] in cells {
            let bx0 = (cl.max(0) as usize).max(left);
            let by0 = (ct.max(0) as usize).max(top);
            let bx1 = (cr.max(0) as usize).min(right);
            let by1 = (cb.max(0) as usize).min(bottom);
            if bx0 >= bx1 || by0 >= by1 {
                continue;
            }
            for row in rows[by0 * stride..by1 * stride].chunks_exact_mut(stride) {
                row[bx0..bx1].fill(bytes);
            }
        }
    }
    true
}

fn cover(map: &mut Pixmap, place: [i32; 2], width: i32, coverage: &[u8], [r, g, b, a]: [f32; 4], mask: Option<&Mask>, clip_box: Option<[i32; 4]>) {
    lay(map, place, width, coverage, mask, clip_box, |part, clip| {
        let alpha = a * f32::from(*part) / 255. * clip;
        (*part != 0).then_some([r * alpha, g * alpha, b * alpha, alpha])
    });
}

fn overlay(map: &mut Pixmap, place: [i32; 2], width: i32, pixels: &[u8], opacity: f32, mask: Option<&Mask>, clip_box: Option<[i32; 4]>) {
    lay(map, place, width, pixels.as_chunks::<4>().0, mask, clip_box, |pixel, clip| {
        (pixel[3] != 0).then(|| pixel.map(|v| f32::from(v) / 255. * opacity * clip))
    });
}

fn lay<T>(map: &mut Pixmap, [x, y]: [i32; 2], width: i32, cells: &[T], mask: Option<&Mask>, clip_box: Option<[i32; 4]>, color: impl Fn(&T, f32) -> Option<[f32; 4]>) {
    if width <= 0 {
        return;
    }
    let (columns, rows) = (map.width() as i32, map.height() as i32);
    let [cx0, cy0, cx1, cy1] = clip_box.map_or([0, 0, columns, rows], |[l, t, r, b]| [l.max(0), t.max(0), r.min(columns), b.min(rows)]);
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let height = (cells.len() / width as usize) as i32;
    let r0 = (cy0 - y).max(0) as usize;
    let r1 = (cy1 - y).min(height).max(0) as usize;
    let c0 = (cx0 - x).max(0) as usize;
    let c1 = (cx1 - x).min(width).max(0) as usize;
    if r0 >= r1 || c0 >= c1 {
        return;
    }
    let pixels = map.data_mut().as_chunks_mut::<4>().0;
    let stride = width as usize;
    let map_stride = columns as usize;
    for row in r0..r1 {
        let py = (y + row as i32) as usize;
        let line = &cells[row * stride + c0..row * stride + c1];
        let base = py * map_stride + (x + c0 as i32) as usize;
        for (offset, cell) in line.iter().enumerate() {
            let index = base + offset;
            let clip = mask.map_or(1., |mask| f32::from(mask.data()[index]) / 255.);
            let Some(over) = color(cell, clip) else { continue };
            for (under, channel) in pixels[index].iter_mut().zip(over) {
                *under = round_channel(channel * 255. + f32::from(*under) * (1. - over[3]));
            }
        }
    }
}

#[inline(always)]
pub(in crate::desktop) fn round_channel(value: f32) -> u8 {
    (value + 0.5_f32.next_down()) as u8
}

pub(super) fn bitmap(width: u32, height: u32, mut pixels: Vec<u8>) -> Option<Arc<RenderImage>> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = BgraImage::keep_premultiplied(width, height, pixels).ok()?;
    Some(Arc::new(RenderImage::from_frames([ImageFrame { image, delay: Duration::ZERO }])))
}

fn soften(map: &Pixmap, shape: blur::Shape) -> Option<Arc<RenderImage>> {
    let soft = blur(map.data().as_chunks::<4>().0, (map.width(), map.height()), true, shape)?;
    bitmap(soft.width, soft.height, soft.pixels)
}

struct Bend<'a> {
    source: Bounds<Pixels>,
    height: f32,
    fade: f32,
    above: f32,
    radii: [f32; 4],
    strips: &'a [[f32; 4]],
    alphas: &'a [f32],
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Bend<'_> {
    fn valid(&self, scale: f32) -> bool {
        let [l, t, r, b] = edges(&self.source);
        let width = ((r - l) * scale).ceil();
        let height = ((b - t) * scale).ceil();
        if ![l, t, r, b, scale, width, height, self.height, self.fade, self.above].into_iter().all(f32::is_finite)
            || scale <= 0. || width < 1. || height < 1.
            || width > 8. * MAX_SIDE || height > MAX_SIDE || width * height > MAX_SIDE * MAX_SIDE
            || self.height <= 0. || self.height > b - t || self.fade <= 0. || self.fade > self.height
            || self.above < 0. || !(self.above * scale).is_finite()
            || self.strips.is_empty() || self.strips.len() > 256 || !(2..=256).contains(&self.alphas.len())
            || !self.alphas.iter().all(|v| (0. ..=1.).contains(v))
            || !self.radii.iter().all(|v| v.is_finite() && *v >= 0.)
        {
            return false;
        }
        let mut last = 0.;
        for &[top, a, bottom, b] in self.strips {
            if ![top, a, bottom, b].into_iter().all(f32::is_finite)
                || (top - last).abs() > 0.001 * self.height
                || bottom <= top || !(0.001..=16.).contains(&a) || !(0.001..=16.).contains(&b)
            {
                return false;
            }
            last = bottom;
        }
        last >= self.height
    }

    fn row(&self, y: f32) -> Option<[f32; 3]> {
        let (index, &[top, a, bottom, b]) = self.strips.iter().enumerate().find(|(_, strip)| y <= strip[2])?;
        let t = ((y - top) / (bottom - top)).clamp(0., 1.);
        let scale = mix(a, b, t);
        let source = (index as f32 + t * b / scale) * f32::from(self.source.size.height) / self.strips.len() as f32;
        let last = self.alphas.len() - 1;
        let at = ((y - self.height + self.fade) / self.fade).clamp(0., 1.) * last as f32;
        let i = (at as usize).min(last - 1);
        let alpha = mix(self.alphas[i], self.alphas[i + 1], at - i as f32);
        Some([source, scale, alpha])
    }

    fn sign(&self, key: &mut Vec<u32>) {
        key.extend([self.height, self.fade, self.above, f32::from(self.source.size.width), f32::from(self.source.size.height)].map(f32::to_bits));
        key.extend(self.radii.map(f32::to_bits));
        key.extend([self.strips.len() as u32, self.alphas.len() as u32]);
        key.extend(self.strips.iter().flatten().chain(self.alphas).map(|v| v.to_bits()));
    }

    fn draw(&self, map: &Pixmap, resolution: f32) -> Option<Arc<RenderImage>> {
        let width = map.width() as usize;
        let height = (self.height * resolution).ceil() as usize;
        let logical_width = f32::from(self.source.size.width);
        let output_x = width as f32 / logical_width;
        let output_y = height as f32 / self.height;
        let center = logical_width * resolution / 2.;
        let source = map.data().as_chunks::<4>().0;
        let mut pixels = vec![0u8; width.checked_mul(height)?.checked_mul(4)?];
        let mask = if self.radii.iter().any(|r| *r > 0.) {
            let mut path = PathBuilder::new();
            rounded(&mut path, [0., -self.above, f32::from(self.source.size.width), self.height], self.radii);
            let mut mask = Mask::new(width as u32, height as u32)?;
            mask.fill_path(&path.finish()?, FillRule::Winding, true, Transform::from_scale(output_x, output_y));
            Some(mask)
        } else {
            None
        };
        let across: Vec<_> = (0..width).map(|column| (column as f32 + 0.5 - width as f32 / 2.) / output_x * resolution).collect();
        for (row, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
            let y = ((row as f32 + 0.5) / output_y).min(self.height);
            let [from, scale, alpha] = self.row(y)?;
            let sy = (from * resolution - 0.5).clamp(0., map.height() as f32 - 1.);
            let y0 = sy as usize;
            let y1 = (y0 + 1).min(map.height() as usize - 1);
            let dy = sy - y0 as f32;
            let top_row = &source[y0 * width..(y0 + 1) * width];
            let bottom_row = &source[y1 * width..(y1 + 1) * width];
            let mask = mask.as_ref().map(|m| &m.data()[row * width..(row + 1) * width]);
            for (column, (pixel, x)) in line.as_chunks_mut::<4>().0.iter_mut().zip(&across).enumerate() {
                let sx = center + x / scale - 0.5;
                if sx <= -1. || sx >= width as f32 {
                    continue;
                }
                let x0 = if sx < 0. { -1 } else { sx as i32 };
                let sample = |x: i32, row: &[[u8; 4]]| row.get(x as usize).copied().unwrap_or([0; 4]);
                let corners = [sample(x0, top_row), sample(x0 + 1, top_row), sample(x0, bottom_row), sample(x0 + 1, bottom_row)];
                if corners == [[0; 4]; 4] {
                    continue;
                }
                let dx = sx - x0 as f32;
                let [a, b, c, d] = corners.map(|corner| corner.map(f32::from));
                let opacity = alpha * mask.map_or(1., |m| f32::from(m[column]) / 255.);
                for i in 0..4 {
                    pixel[i] = round_channel(mix(mix(a[i], b[i], dx), mix(c[i], d[i], dx), dy) * opacity);
                }
            }
        }
        bitmap(width as u32, height as u32, pixels)
    }
}

const CURVE_REACH: f32 = 0.528665;

fn corner_inset(curve: CornerCurve, radius: f32, side: f32, share: f32) -> f32 {
    let blend = match curve {
        CornerCurve::Circular => 0.,
        CornerCurve::Continuous => ((side / 2. / radius - 1.) / CURVE_REACH).clamp(0., 1.),
    };
    let [mut low, mut high] = [0., 1. + CURVE_REACH];
    for _ in 0..20 {
        let inset = (low + high) / 2.;
        let bend = ((0.14 - CURVE_REACH + inset) / 1.14).clamp(0., 1.);
        let square = bend * bend;
        let smooth = 1. - inset + square * (0.28182 + bend * (0.672913 - 0.426068 * square));
        let [arc, smooth] = [1. - inset, smooth].map(|v| v.max(0.).powi(2));
        if mix(arc, smooth, blend) > share { low = inset } else { high = inset }
    }
    radius * low
}

#[derive(Clone, Copy)]
struct Reveal {
    size: [f32; 2],
    radius: f32,
    curve: CornerCurve,
    inverted: bool,
    matrix: [f32; 6],
}

impl Reveal {
    fn corners<const N: usize>(&self) -> [[[f32; 2]; N]; 4] {
        let [w, h] = self.size;
        let r = self.radius.clamp(0., w.min(h) / 2.);
        let [x, y]: [[f32; N]; 2] = [w, h].map(|side| {
            from_fn(|i| corner_inset(self.curve, r, side, (i as f32 / (N - 1) as f32 * std::f32::consts::FRAC_PI_2).cos().powi(2)))
        });
        [
            from_fn(|i| [w - x[i], h - y[N - 1 - i]]),
            from_fn(|i| [x[N - 1 - i], h - y[i]]),
            from_fn(|i| [x[i], y[N - 1 - i]]),
            from_fn(|i| [w - x[N - 1 - i], y[i]]),
        ]
    }

    fn bands(&self, clip: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
        let [left, top, right, bottom] = edges(&clip);
        let [a, b, c, d, x, y] = self.matrix;
        let mut polygon = Vec::with_capacity(37);
        polygon.extend(self.corners::<9>().iter().flatten().map(|[u, v]| (x + a * u + c * v, y + b * u + d * v)));
        polygon.push(polygon[0]);
        let mut ys = vec![top, bottom];
        ys.extend(polygon.iter().map(|p| p.1).filter(|v| top < *v && *v < bottom));
        if b != 0. || c != 0. {
            let low = polygon.iter().map(|p| p.1).fold(bottom, f32::min).max(top);
            let high = polygon.iter().map(|p| p.1).fold(top, f32::max).min(bottom);
            if high > low {
                ys.extend((1..32).map(|i| low + (high - low) * i as f32 / 32.));
            }
        }
        ys.sort_by(f32::total_cmp);
        ys.dedup();
        let mut bands = Vec::new();
        for pair in ys.windows(2) {
            let (lo, hi) = (pair[0], pair[1]);
            let mid = (lo + hi) / 2.;
            let mut add = |l: f32, r: f32| {
                if r > l { bands.push(rect(l, lo, r - l, hi - lo)); }
            };
            let (mut l, mut r) = (right, left);
            for edge in polygon.windows(2) {
                let ((x0, y0), (x1, y1)) = (edge[0], edge[1]);
                if (y0 <= mid) != (y1 <= mid) {
                    let x = x0 + (x1 - x0) * ((mid - y0) / (y1 - y0));
                    l = l.min(x);
                    r = r.max(x);
                }
            }
            if self.inverted {
                if l >= r { add(left, right); } else {
                    add(left, l);
                    add(r, right);
                }
            } else {
                add(l.max(left), r.min(right));
            }
        }
        bands
    }

    fn fallback(&self, s: &mut super::Stage, start: usize) {
        let Some(&clip) = s.clips.last() else { return };
        let bands: Arc<[_]> = self.bands(clip).into();
        let items = s.frame.items.split_off(start);
        for mut item in items {
            item.shape = match item.shape {
                Shape::Masked(shape, inner) => {
                    let shared: Vec<_> = bands.iter().flat_map(|a| inner.iter().map(move |b| a.intersect(b))).filter(|b| !b.is_empty()).collect();
                    Shape::Masked(shape, shared.into())
                }
                shape => Shape::Masked(Box::new(shape), bands.clone()),
            };
            s.frame.items.push(item);
        }
    }

    fn draw(&self, mut map: Pixmap, scale: f32) -> Option<Arc<RenderImage>> {
        let [a, b, c, d, x, y] = self.matrix.map(|v| v * scale);
        let mut path = PathBuilder::new();
        if self.curve == CornerCurve::Circular {
            rounded(&mut path, [0., 0., self.size[0], self.size[1]], [self.radius; 4]);
        } else {
            for [x, y] in self.corners::<33>().into_iter().flatten() {
                if path.is_empty() { path.move_to(x, y) } else { path.line_to(x, y) }
            }
            path.close();
        }
        let mut mask = Mask::new(map.width(), map.height())?;
        mask.fill_path(&path.finish()?, FillRule::Winding, true, Transform::from_row(a, b, c, d, x, y));
        if self.inverted {
            mask.invert();
        }
        map.apply_mask(&mask);
        bitmap(map.width(), map.height(), map.take())
    }
}

struct FillChain<'a> {
    view: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    corners: Corners<Pixels>,
    opacity: f32,
    size: [f32; 2],
    passes: &'a [f32],
}

impl FillChain<'_> {
    fn resized(source: &Pixmap, size: [u32; 2]) -> Option<Pixmap> {
        let [w, h] = size;
        let mut destination = Pixmap::new(w, h)?;
        let area = [0., 0., w as f32, h as f32];
        stamp(&mut destination, source, area, area, [0.; 4], 1., Transform::identity(), None, &[]);
        Some(destination)
    }

    fn draw(&self, source: &Pixmap) -> Option<Arc<RenderImage>> {
        let target = [source.width(), source.height()];
        let mut current = None;
        for values in self.passes.chunks_exact(passes::VALUES + 2) {
            let mut pass = passes::read(&values[..passes::VALUES]);
            let input = current.as_ref().unwrap_or(source);
            let size = [input.width(), input.height()];
            let [w, h] = pass[0].fill_size(self.size, size);
            let small;
            let input = if size == [w, h] {
                input
            } else {
                small = Self::resized(input, [w, h])?;
                &small
            };
            let density = [w as f32 / self.size[0], h as f32 / self.size[1]];
            let pixels = passes::draw(input.data().as_chunks().0, w as usize, [0.; 2], density, self.size, &pass);
            let blurred = Pixmap::from_vec(pixels, IntSize::from_wh(w, h)?)?;
            let axis = |i: usize| (target[i] as f32 * values[passes::VALUES + i]).round().max(1.) as u32;
            let output = [w.min(axis(0)), h.min(axis(1))];
            current = Some(if output == [w, h] { blurred } else { Self::resized(&blurred, output)? });
        }
        let result = current?;
        bitmap(result.width(), result.height(), result.take())
    }
}

enum Effect<'a> {
    Fill(FillChain<'a>),
    Blur(f32, Option<still::Still>),
    Bend(Bend<'a>),
    Reveal(Reveal),
    Shade(Shade<'a>, Bounds<Pixels>, Bounds<Pixels>),
}

fn paint_shade(shade: &Shade<'_>, view: &Bounds<Pixels>, region: &Bounds<Pixels>, map: &Pixmap) -> Option<Arc<RenderImage>> {
    let ([left, top, right, bottom], [l, t, r, b]) = (edges(view), edges(region));
    let across = map.width() as f32 / (r - l);
    let down = map.height() as f32 / (b - t);
    let content = Content {
        pixels: map.data().as_chunks::<4>().0,
        columns: map.width() as usize,
        rows: map.height() as usize,
        origin: [(left - l) * across, (top - t) * down],
        density: [(right - left) / shade.size[0] * across, (bottom - top) / shade.size[1] * down],
    };
    bitmap(map.width(), map.height(), shade.draw(&content)?)
}

fn begin_layer(bend: bool) {
    stage(|s| {
        let outer = bend.then(|| std::mem::take(&mut s.clips));
        s.layers.open.push(Capture { start: s.frame.items.len(), outer });
    });
}

pub(super) fn is_quick(area: &Bounds<Pixels>, scale: f32) -> bool {
    f32::from(area.size.width) * f32::from(area.size.height) * scale * scale <= MOVING_AREA
}

fn stepped(resolution: f32) -> f32 {
    ((resolution.log2() * 2.).ceil() / 2.).exp2()
}

pub(super) fn blur_items(s: &mut super::Stage, start: usize, sigma: f32, output: &mut Arc<RenderImage>) -> Option<(f32, Bounds<Pixels>)> {
    let group = Group::gather(&s.frame.items[start..], start, &s.frame.stops, &s.layers.drawn);
    let drawn = group.and_then(|group| {
        let sigma = sigma.max(blur::Shape::least_sigma([group.bounds.size.width, group.bounds.size.height].map(f32::from)));
        let bounds = group.bounds;
        paint_group(s, start, group, Effect::Blur(sigma, None), Some(output)).then_some((sigma, bounds))
    });
    s.frame.items.truncate(start);
    s.layers.forget(start);
    drawn
}

fn paint_layer(s: &mut super::Stage, start: usize, effect: Effect<'_>) -> bool {
    if start >= s.frame.items.len() {
        return false;
    }
    let Some(group) = Group::gather(&s.frame.items[start..], start, &s.frame.stops, &s.layers.drawn) else { return false };
    paint_group(s, start, group, effect, None)
}

fn paint_group(s: &mut super::Stage, start: usize, mut group: Group, mut effect: Effect<'_>, output: Option<&mut Arc<RenderImage>>) -> bool {
    if group.parts.is_empty() {
        return false;
    }
    let size = [group.bounds.size.width, group.bounds.size.height].map(f32::from);
    let most = s.scale.max(1.).min(MAX_SIDE / size[0].max(size[1]));
    let (mut frame, mut offset, mut cells) = (size, [0.; 2], CELLS_PER_SIGMA);
    let (mut resolution, sigma, place) = match &mut effect {
        Effect::Blur(sigma, still) => {
            let sigma = *sigma;
            let clip = still.and_then(|still| Some(still.seen(s.clips.last()?)));
            let seen = clip.map_or(group.bounds, |clip| group.bounds.intersect(&clip));
            if seen.is_empty() {
                s.frame.items.truncate(start);
                s.layers.forget(start);
                return true;
            }
            frame = [seen.size.width, seen.size.height].map(f32::from);
            offset = [group.bounds.left() - seen.left(), group.bounds.top() - seen.top()].map(f32::from);
            if blur::Shape::new(frame, [offset[0], offset[1], size[0], size[1]], sigma).is_none() {
                return false;
            }
            ((CELLS_PER_SIGMA / sigma).min(most), sigma, seen.dilate(px(blur::REACH * sigma)))
        }
        Effect::Reveal(reveal) => {
            let [w, h] = size.map(|v| (v * s.scale).ceil());
            if !(w >= 1. && h >= 1. && w <= MAX_SIDE * 8. && h <= MAX_SIDE * 8. && w * h <= MAX_SIDE * MAX_SIDE * 4.) {
                return false;
            }
            let [left, top, ..] = edges(&group.bounds);
            reveal.matrix[4] -= left;
            reveal.matrix[5] -= top;
            (s.scale, 0., group.bounds)
        }
        Effect::Bend(bend) => {
            if !bend.valid(s.scale) {
                return false;
            }
            group.bounds = bend.source;
            let mut place = bend.source;
            place.size.height = px(bend.height);
            (s.scale, 0., place)
        }
        Effect::Fill(fill) => {
            group.bounds = fill.view;
            group.fit_pixels = true;
            let [w, h] = [fill.view.size.width, fill.view.size.height].map(f32::from);
            let resolution = s.scale.min((MOVING_AREA / (w * h)).sqrt()).min(MAX_TURNED_SIDE / w.max(h));
            if !resolution.is_finite() || resolution <= 0. {
                return false;
            }
            let pixels = (w * resolution).ceil() as usize * (h * resolution).ceil() as usize;
            if pixels > STILL_AREA as usize - s.layers.fill_pixels {
                return false;
            }
            s.layers.fill_pixels += pixels;
            (resolution, 0., fill.shown)
        }
        Effect::Shade(shade, view, region) => {
            group.bounds = *region;
            let [width, height] = [region.size.width, region.size.height].map(f32::from);
            let area = if shade.moves() { MOVING_AREA } else { STILL_AREA };
            let resolution = s.scale.min((area / (width * height)).sqrt()).min(MAX_TURNED_SIDE / width.max(height)).min(shade.finest() * shade.size[0] / f32::from(view.size.width));
            if !resolution.is_finite() || resolution <= 0. {
                return false;
            }
            (resolution, 0., *region)
        }
    };
    let (mut key, mut ends) = (std::mem::take(&mut s.layers.scratch_key), Vec::new());
    group.write_parts(&mut key, resolution, sigma, &s.layers.drawn, |end| {
        if output.is_none() {
            ends.push(end);
        }
    });
    if output.is_none() && matches!(effect, Effect::Blur(_, None)) && s.blurs_in_effects() && s.layers.changes(&key) && s.soften(start, place, sigma) {
        s.layers.put_scratch_key(key);
        return true;
    }
    let (mut content, mut marks, mut patch, mut is_draft) = (None, Vec::new(), None, false);
    match &effect {
        Effect::Blur(..) if output.is_some() => {}
        Effect::Blur(_, still) => {
            content = Some(BLURRED..key.len());
            marks = still::Mark::all(&group, &ends);
            let draft = if s.is_single { None } else { s.layers.draft(&key, &marks, sigma, [resolution, most], still.is_some()) };
            if let Some(draft) = draft {
                (resolution, cells, patch, is_draft) = (draft.resolution, draft.cells, draft.patch, true);
                key[0] = (-resolution).to_bits();
                s.layers.is_moving |= still.is_none();
                s.replay.lose();
            }
            if still.is_some() {
                key.extend(edges(&(place - group.bounds.origin)).map(f32::to_bits));
            }
        }
        Effect::Fill(fill) => {
            key.extend(fill.size.map(f32::to_bits));
            content = Some(0..key.len());
            key.push(u32::MAX - 1);
            key.extend(fill.passes.iter().map(|x| x.to_bits()));
        }
        Effect::Bend(bend) => bend.sign(&mut key),
        Effect::Reveal(reveal) => {
            key.extend([u32::MAX, reveal.inverted as u32 | (reveal.curve as u32) << 1, reveal.radius.to_bits()]);
            key.extend(reveal.size.map(f32::to_bits));
            key.extend(reveal.matrix.map(f32::to_bits));
        }
        Effect::Shade(shade, view, region) => {
            content = Some(0..key.len());
            key.extend(edges(view).into_iter().zip(edges(region)).map(|(a, b)| (a - b).to_bits()));
            shade.sign(&mut key);
        }
    }
    let data = match s.layers.held.get_mut(key.as_slice()) {
        Some(held) => {
            if (is_draft || matches!(&effect, Effect::Fill(_)) || matches!(&effect, Effect::Shade(shade, ..) if shade.moves_in_steps()))
                && let Some(content) = content.clone()
                && let Some(canvas) = s.layers.canvases.get_mut(&key[content])
            {
                canvas.used = true;
            }
            held.painted = true;
            held.image.clone()
        }
        None => {
            let known = content.clone().and_then(|content| s.layers.canvases.remove(&key[content]));
            let known = known.filter(|canvas| if is_draft { canvas.resolution >= resolution } else { canvas.resolution == resolution && !canvas.is_patched });
            let known = known.or_else(|| {
                let still::Patch { known, cells } = patch?;
                let mut canvas = s.layers.canvases.remove(&known)?;
                group.patch(&mut canvas, &cells, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs)?;
                Some(Canvas { is_patched: true, ..canvas })
            });
            let known = known.and_then(|canvas| canvas.shrunk(resolution));
            let is_patched = known.as_ref().is_some_and(|canvas| canvas.is_patched);
            let detailed = matches!(effect, Effect::Shade(..) | Effect::Fill(_));
            let Some(map) = known.map(|canvas| canvas.map).or_else(|| group.draw(resolution, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, detailed)) else {
                s.layers.put_scratch_key(key);
                return false;
            };
            let (image, map) = match &effect {
                Effect::Fill(fill) => (fill.draw(&map), Some(map)),
                Effect::Blur(sigma, _) => {
                    let [w, h] = if is_draft { [map.width(), map.height()].map(|side| side as f32 / resolution) } else { size };
                    let shape = blur::Shape::new(frame, [offset[0], offset[1], w, h], *sigma).map(|shape| blur::Shape { cells, ..shape });
                    (shape.and_then(|shape| soften(&map, shape)), Some(map))
                }
                Effect::Bend(bend) => (bend.draw(&map, resolution), Some(map)),
                Effect::Reveal(reveal) => (reveal.draw(map, resolution), None),
                Effect::Shade(shade, view, region) => (paint_shade(shade, view, region, &map), Some(map)),
            };
            if let (Some(content), Some(map)) = (content, map) {
                s.layers.canvases.insert(key[content].to_vec(), Canvas { map, resolution, sigma, used: true, marks, is_patched });
            }
            let Some(image) = image else {
                s.layers.put_scratch_key(key);
                return false;
            };
            s.layers.held.insert(key.clone(), Held { image: image.clone(), painted: true });
            image
        }
    };
    s.layers.put_scratch_key(key);
    if let Some(output) = output {
        *output = data;
        return true;
    }
    s.frame.items.truncate(start);
    s.layers.forget(start);
    let draw = match effect {
        Effect::Fill(fill) => media::Draw { bounds: place, image: fill.view, radii: fill.corners, opacity: fill.opacity, data },
        Effect::Blur(_, Some(still)) => media::Draw { opacity: still.opacity, ..media::Draw::whole(still.place(&place), data) },
        _ => media::Draw::whole(place, data),
    };
    s.push(Some(draw.bounds), Shape::Image(draw));
    true
}

fn spread(texel: [u8; 4]) -> u64 {
    let wide = u64::from(u32::from_le_bytes(texel));
    let wide = (wide | wide << 16) & 0x0000_ffff_0000_ffff;
    (wide | wide << 8) & 0x00ff_00ff_00ff_00ff
}

fn projected(place: &Placement, picture: PixmapRef, area: &Bounds<Pixels>, [left, top]: [f32; 2], [sx, sy]: [f32; 2], size: [u32; 2]) -> Option<(Pixmap, [i32; 2])> {
    let back = place.back(1., [1.; 2])?.map(|[a, b, c]| [a / sx, b / sy, c]);
    let [l, t, r, b] = edges(area);
    let span = |low: f32, high: f32, start: f32, scale: f32, side: u32| {
        let cell = |v: f32| ((v - start) * scale).clamp(0., side as f32);
        let first = cell(low).floor() as u32;
        (first, cell(high).ceil() as u32 - first)
    };
    let ((x0, width), (y0, height)) = (span(l, r, left, sx, size[0]), span(t, b, top, sy, size[1]));
    let mut sheet = Pixmap::new(width, height)?;
    let (columns, rows) = (picture.width() as usize, picture.height() as usize);
    let texels = picture.data().as_chunks::<4>().0;
    let far = [columns, rows].map(|side| side as f32 * 256.);
    let taps = back.map(|[a, b, _]| TAPS.map(|[dx, dy]| a * dx + b * dy));
    in_parts(sheet.data_mut().as_chunks_mut().0, width as usize, width * height >= PARALLEL_AREA, |first, part| {
        for (y, line) in part.chunks_exact_mut(width as usize).enumerate() {
            let y = top * sy + (y0 as usize + first + y) as f32 + 0.5;
            for (x, pixel) in line.iter_mut().enumerate() {
                let x = left * sx + (x0 + x as u32) as f32 + 0.5;
                let [across, down, depth]: [[f32; 4]; 3] = from_fn(|i| {
                    let middle = back[i][0] * x + back[i][1] * y + back[i][2];
                    taps[i].map(|tap| middle + tap)
                });
                let (us, vs): ([f32; 4], [f32; 4]) = (from_fn(|i| across[i] / depth[i] * 256.), from_fn(|i| down[i] / depth[i] * 256.));
                let shown: [bool; 4] = from_fn(|i| (depth[i] > 0.) & (us[i] >= 0.) & (us[i] <= far[0]) & (vs[i] >= 0.) & (vs[i] <= far[1]));
                if shown == [false; 4] {
                    continue;
                }
                let (us, vs): ([u32; 4], [u32; 4]) = (us.map(|u| (u as u32).saturating_add(128)), vs.map(|v| (v as u32).saturating_add(128)));
                let mut sum = 0x0080_0080_0080_0080;
                for i in (0..4).filter(|i| shown[*i]) {
                    let (right, below) = ((us[i] >> 8) as usize, (vs[i] >> 8) as usize);
                    let (above, below) = (&texels[below.saturating_sub(1) * columns..][..columns], &texels[below.min(rows - 1) * columns..][..columns]);
                    let (left, right) = (right.saturating_sub(1), right.min(columns - 1));
                    let (fx, fy) = (us[i] & 255, vs[i] & 255);
                    let both = (fx * fy + 128) >> 8;
                    let [fx, fy, both] = [fx, fy, both].map(u64::from);
                    let tap = spread(above[left]) * (256 + both - fx - fy) + spread(above[right]) * (fx - both) + spread(below[left]) * (fy - both) + spread(below[right]) * both;
                    sum += (tap >> 2) & 0x3fff_3fff_3fff_3fff;
                }
                let bytes = sum.to_le_bytes();
                *pixel = [bytes[1], bytes[3], bytes[5], bytes[7]];
            }
        }
    });
    Some((sheet, [x0 as i32, y0 as i32]))
}

pub(super) fn boundless() -> Bounds<Pixels> {
    rect(-BOUNDLESS, -BOUNDLESS, 2. * BOUNDLESS, 2. * BOUNDLESS)
}

fn seen(t: Transform, clip: &Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let ([l, t, r, b], back) = (edges(clip), t.invert()?);
    let area = Rect::from_ltrb(l, t, r, b)?.transform(back)?;
    Some(rect(area.x(), area.y(), area.width(), area.height()))
}

fn shade(s: &mut super::Stage, start: usize, offset: [f32; 2], sigma: f32, color: Hsla) -> Option<media::Draw> {
    let group = Group::gather(&s.frame.items[start..], start, &s.frame.stops, &s.layers.drawn).filter(|group| !group.parts.is_empty())?;
    let size = [group.bounds.size.width, group.bounds.size.height].map(f32::from);
    let scale = s.scale.max(1.);
    let limit = (CELLS_PER_SIGMA / sigma).min(scale).min(MAX_SIDE / size[0].max(size[1]));
    let aligned = scale / (scale / limit).ceil();
    let resolution = if aligned * sigma >= MOVING_CELLS_PER_SIGMA { aligned } else { limit };
    let mut key = std::mem::take(&mut s.layers.scratch_key);
    group.write_key(&mut key, resolution, sigma, &s.layers.drawn);
    key.extend([8, u32::from(Rgba::from(color))]);
    let data = if let Some(held) = s.layers.held.get_mut(key.as_slice()) {
        held.painted = true;
        held.image.clone()
    } else {
        let Some(mut shape) = blur::Shape::new(size, [0., 0., size[0], size[1]], sigma) else {
            s.layers.put_scratch_key(key);
            return None;
        };
        if resolution * sigma >= MOVING_CELLS_PER_SIGMA {
            shape.cells = resolution * sigma;
        }
        let Some(map) = group.draw(resolution, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, false) else {
            s.layers.put_scratch_key(key);
            return None;
        };
        let Some(soft) = blur_last::<1>(map.data().as_chunks::<4>().0, (map.width(), map.height()), true, shape) else {
            s.layers.put_scratch_key(key);
            return None;
        };
        let [red, green, blue, opacity] = channels(color);
        let inks: [[u8; 4]; 256] = std::array::from_fn(|a| {
            let alpha = a as f32 * opacity;
            [blue, green, red, 1.].map(|v| (v * alpha).round() as u8)
        });
        let pixels: Vec<_> = soft.pixels.iter().map(|&alpha| inks[usize::from(alpha)]).collect();
        let Ok(bgra) = BgraImage::keep_premultiplied(soft.width, soft.height, pixels.into_flattened()) else {
            s.layers.put_scratch_key(key);
            return None;
        };
        let image = Arc::new(RenderImage::from_frames([ImageFrame { image: bgra, delay: Duration::ZERO }]));
        s.layers.held.insert(key.clone(), Held { image: image.clone(), painted: true });
        image
    };
    s.layers.put_scratch_key(key);
    let place = group.bounds.dilate(px(blur::REACH * sigma)) + point(px(offset[0]), px(offset[1]));
    Some(media::Draw::whole(place, data))
}

#[ffi_export]
pub fn loom_shade_begin() {
    begin_layer(false);
    stage(|s| {
        if let Some(capture) = s.layers.open.last_mut() {
            capture.outer = Some(std::mem::replace(&mut s.clips, vec![boundless()]));
        }
    });
}

#[ffi_export]
pub fn loom_shade_end(dx: f32, dy: f32, sigma: f32, color: u32) -> bool {
    stage(|s| {
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return false;
        }
        let Some(Capture { start, outer: Some(clips) }) = s.layers.open.pop() else { return false };
        s.clips = clips;
        let valid = [dx, dy, sigma].into_iter().all(f32::is_finite) && start < s.frame.items.len();
        let shadow = if valid { shade(s, start, [dx, dy], sigma.max(MIN_SIGMA), rgba(color).into()) } else { None };
        let clip = s.clips.last().copied().unwrap_or_default();
        let mut content = s.frame.items.split_off(start.min(s.frame.items.len()));
        let mut drawn = s.layers.drawn.split_off(s.layers.drawn.partition_point(|drawn| drawn.item < start));
        let done = shadow.is_some();
        if let Some(draw) = shadow {
            s.push(Some(draw.bounds), Shape::Image(draw));
        }
        let moved = s.frame.items.len() - start;
        for item in &mut content {
            item.clip = item.clip.intersect(&clip);
        }
        s.frame.items.append(&mut content);
        if s.layers.is_open() || s.draws_in_software() {
            drawn.iter_mut().for_each(|drawn| drawn.item += moved);
            s.layers.drawn.append(&mut drawn);
        }
        unmix(s, start);
        done
    })
}

fn unmix(s: &mut super::Stage, start: usize) {
    if loom_glass_supported() || s.layers.is_open() {
        return;
    }
    let nothing = || Shape::Specks(Vec::new());
    let mut kept = Vec::new();
    for at in start..s.frame.items.len() {
        let plain = match &s.frame.items[at].shape {
            Shape::Blend(_, bounds, radii, fill) => Some(Shape::Quad(*bounds, *radii, *fill, Edges::default(), Hsla::transparent_black())),
            Shape::Group(Layer::Keep { .. }, _) => {
                kept.push(at);
                None
            }
            Shape::Group(layer, _) => {
                let first = kept.split_off(kept.len().saturating_sub(layer.reads()));
                matches!(layer, Layer::Mix(..)).then(|| {
                    first.into_iter().for_each(|at| s.frame.items[at].shape = nothing());
                    nothing()
                })
            }
            _ => None,
        };
        if let Some(plain) = plain {
            s.frame.items[at].shape = plain;
        }
    }
}

fn turn_layer(s: &mut super::Stage, start: usize, turn: Placement, clips: Vec<flat::RoundedArea>, opacity: f32) -> bool {
    let Some(mut group) = Group::gather(&s.frame.items[start..], start, &s.frame.stops, &s.layers.drawn) else { return false };
    if turn.is_flat() && group.draws_exactly(turn.flat, &s.conics, &s.layers) {
        return false;
    }
    if group.mixes() && (loom_glass_supported() || !turn.is_flat() || !turn.flat.has_skew()) {
        return false;
    }
    if (turn.is_flat() || loom_glass_supported())
        && let Some(sprite::Placed { id, picture, place, alpha }) = sprite::zooming_emoji(s, &group, turn)
    {
        s.frame.items.truncate(start);
        let clip = s.clips.last().copied().unwrap_or_else(boundless);
        let turned = Turned::new(id, place, picture, clips, opacity * alpha, clip);
        s.push(Some(turned.bounds()), Shape::Turned(Rc::new(turned)));
        return loom_glass_supported() || flat::flatten(s, start, None, &[], 1.);
    }
    if !loom_glass_supported() {
        return flat::flatten(s, start, Some(turn), &clips, opacity);
    }
    let scale = s.scale;
    let fits = |b: &Bounds<Pixels>| {
        let [w, h] = [b.size.width, b.size.height].map(|side| f32::from(side) * scale);
        w.max(h) <= MAX_TURNED_SIDE && w * h <= MAX_TURNED_AREA
    };
    if !fits(&group.bounds) {
        let Some(seen) = s.clips.last().filter(|_| turn.is_flat()).and_then(|clip| seen(turn.flat, clip)) else { return false };
        group.bounds = group.bounds.intersect(&seen);
        if group.bounds.is_empty() || !fits(&group.bounds) {
            return false;
        }
    }
    let [left, top, right, bottom] = edges(&group.bounds);
    let [left, top] = [left, top].map(|v| ((v * scale).floor() - 1.) / scale);
    let [right, bottom] = [right, bottom].map(|v| ((v * scale).ceil() + 1.) / scale);
    group.bounds = rect(left, top, right - left, bottom - top);
    group.is_sharp = true;
    let mut key = std::mem::take(&mut s.layers.scratch_key);
    group.write_key(&mut key, scale, 0., &s.layers.drawn);
    let (id, picture) = match s.layers.turned.get_mut(key.as_slice()) {
        Some(held) => {
            held.painted = true;
            (held.image.0, Rc::clone(&held.image.1))
        }
        None => {
            let Some(map) = group.draw(scale, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs, true) else {
                s.layers.put_scratch_key(key);
                return false;
            };
            let texture = EffectTexture { size: [map.width(), map.height()], format: EffectFormat::Rgba8Unorm, mip_levels: 1 };
            let id = crate::desktop::turn::next_id();
            let image = Rc::new(EffectImage { texture, contents: EffectContents::Pixels(map.take()) });
            s.layers.turned.insert(key.clone(), Held { image: (id, Rc::clone(&image)), painted: true });
            (id, image)
        }
    };
    s.layers.put_scratch_key(key);
    s.frame.items.truncate(start);
    let clip = s.clips.last().copied().unwrap_or_else(boundless);
    let turned = Turned::new(id, turn.on_grid(left, top, scale), picture, clips, opacity, clip);
    s.push(Some(turned.bounds()), Shape::Turned(Rc::new(turned)));
    true
}

#[ffi_export]
pub fn loom_turn_begin() -> bool {
    begin_layer(true);
    stage(|s| s.clips.push(boundless()));
    true
}

#[ffi_export]
pub fn loom_turn_clip(x: f32, y: f32, w: f32, h: f32, a: f32, b: f32, c: f32, d: f32) {
    stage(|s| s.layers.clips.push((rect(x, y, w, h), sides(&corners(a, b, c, d)))));
}

#[ffi_export]
pub fn loom_turn_depth(p: f32, q: f32, r: f32) {
    stage(|s| s.layers.depth = Some([p, q, r]));
}

#[ffi_export]
pub fn loom_turn_end(a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32, opacity: f32) -> bool {
    stage(|s| {
        let depth = s.layers.depth.take().unwrap_or([0., 0., 1.]);
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return false;
        }
        let Some(Capture { start, outer: Some(outer) }) = s.layers.open.pop() else { return false };
        s.clips = outer;
        let turn = Placement { flat: Transform::from_row(a, b, c, d, tx, ty), depth };
        let clips = std::mem::take(&mut s.layers.clips);
        let done = start >= s.frame.items.len() || turn.is_finite() && opacity > 0. && opacity <= 1. && clips.len() <= MAX_CLIPS && turn_layer(s, start, turn, clips, opacity);
        s.frame.items.truncate(if done { s.frame.items.len() } else { start });
        s.layers.forget(start);
        done
    })
}

fn snapshot(s: &mut super::Stage, start: usize, bounds: Bounds<Pixels>, partial: bool) -> Option<Pixmap> {
    let group = Group::collect(&boundless(), s.frame.items.get(start..)?, start, &s.frame.stops, &s.layers.drawn, partial, 0)?;
    render_snapshot(group, bounds, s.scale, &s.layers.drawn, &mut s.layers.sources, &mut s.layers.glyphs)
}

fn render_snapshot(mut group: Group, bounds: Bounds<Pixels>, scale: f32, drawn: &[Drawn], sources: &mut Sources, glyphs: &mut Glyphs) -> Option<Pixmap> {
    let resolution = scale.max(1.).min(media::MAX_SIDE as f32 / f32::from(bounds.size.width.max(bounds.size.height)));
    group.bounds = bounds;
    for (clip, part) in &mut group.parts {
        if matches!(part, Part::Layer(..)) {
            *clip = boundless();
        }
    }
    group.parts.retain(|(clip, _)| !clip.intersect(&bounds).is_empty());
    group.draw(resolution, drawn, sources, glyphs, true)
}

pub(in crate::desktop) struct Snapshot {
    bounds: Bounds<Pixels>,
    items: Vec<super::Item>,
    lines: Vec<text::FrozenLine>,
}

impl Snapshot {
    fn keep(id: u32, bounds: Bounds<Pixels>, items: &[super::Item]) -> bool {
        if items.is_empty() || items.len() > 128 {
            return false;
        }
        let mut saved = Self { bounds, items: Vec::with_capacity(items.len()), lines: Vec::new() };
        for item in items {
            let shape = match &item.shape {
                Shape::Backdrop(drop) => Shape::Backdrop(drop.clone()),
                Shape::Text(id, line, x, y, scale, zoom, opacity, ink) => {
                    let Some(block) = text::FrozenLine::new(*id) else { return false };
                    let shape = Shape::Text(block.0, *line, *x, *y, *scale, *zoom, *opacity, *ink);
                    saved.lines.push(block);
                    shape
                }
                Shape::Quad(_, _, Fill::Solid(_) | Fill::FadeSheet { .. }, ..) | Shape::Image(_) | Shape::Path(_, Fill::Solid(_)) => {
                    let Some(shape) = super::replay::moved(&item.shape, Default::default(), |_, _| 0) else { return false };
                    shape
                }
                _ => return false,
            };
            saved.items.push(super::Item { clip: item.clip, curve: item.curve, shape });
        }
        media::keep_snapshot(id, saved);
        true
    }

    pub(in crate::desktop) fn paint(&self, bounds: Bounds<Pixels>, opacity: f32) {
        if bounds.is_empty() {
            return;
        }
        let place = SnapshotPlacement::new(self.bounds, bounds);
        stage(|s| {
            let Some(outer) = s.visible_clip(Some(bounds)) else { return };
            let unlimited = boundless();
            for item in &self.items {
                let clip = if outer == unlimited || item.clip == unlimited { outer } else { place.bounds(item.clip).intersect(&outer) };
                if clip.is_empty() || s.frame.items.len() >= super::MAX_ITEMS {
                    continue;
                }
                let shape = match &item.shape {
                    Shape::Backdrop(drop) => {
                        let mut drop = drop.clone();
                        drop.place(place.bounds(drop.bounds), place.scale, opacity);
                        Shape::Backdrop(drop)
                    }
                    Shape::Quad(bounds, radii, Fill::Solid(color) | Fill::FadeSheet { color, .. }, border, line) => {
                        let (mut radii, mut border, mut color, mut line) = (*radii, *border, *color, *line);
                        radii *= place.scale;
                        border *= place.scale;
                        color.a *= opacity;
                        line.a *= opacity;
                        Shape::Quad(place.bounds(*bounds), radii, Fill::Solid(color), border, line)
                    }
                    Shape::Path(path, Fill::Solid(color)) => {
                        let path = place.outline(path);
                        s.layers.record(s.keeps_steps(&path.area), s.frame.items.len(), &path.contours);
                        let mut color = *color;
                        color.a *= opacity;
                        Shape::Path(path, Fill::Solid(color))
                    }
                    Shape::Image(draw) => {
                        let mut radii = draw.radii;
                        radii *= place.scale;
                        Shape::Image(media::Draw {
                            bounds: place.bounds(draw.bounds), image: place.bounds(draw.image), radii,
                            opacity: draw.opacity * opacity, data: Arc::clone(&draw.data),
                        })
                    }
                    Shape::Text(id, line, x, y, scale, zooms, alpha, ink) => {
                        let [x, y] = place.point(*x, *y);
                        Shape::Text(*id, *line, x, y, scale * place.scale, *zooms || place.scale != 1., alpha * opacity, *ink)
                    }
                    _ => continue,
                };
                s.frame.items.push(super::Item { clip, shape, curve: item.curve });
            }
        });
    }
}

struct SnapshotPlacement {
    transform: Transform,
    scale: f32,
}

impl SnapshotPlacement {
    fn new(from: Bounds<Pixels>, to: Bounds<Pixels>) -> Self {
        let sx = f32::from(to.size.width) / f32::from(from.size.width);
        let sy = f32::from(to.size.height) / f32::from(from.size.height);
        let tx = f32::from(to.origin.x - from.origin.x * sx);
        let ty = f32::from(to.origin.y - from.origin.y * sy);
        Self { transform: Transform::from_row(sx, 0., 0., sy, tx, ty), scale: (sx * sy).sqrt() }
    }

    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [x * self.transform.sx + self.transform.tx, y * self.transform.sy + self.transform.ty]
    }

    fn bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let [x, y] = self.point(bounds.origin.x.into(), bounds.origin.y.into());
        rect(x, y, f32::from(bounds.size.width) * self.transform.sx, f32::from(bounds.size.height) * self.transform.sy)
    }

    fn outline(&self, path: &super::Outline) -> super::Outline {
        if self.transform.is_identity() {
            return path.clone();
        }
        let contours = &path.contours;
        let steps = contours.steps.iter().map(|step| match *step {
            Step::Move(x, y) => {
                let [x, y] = self.point(x, y);
                Step::Move(x, y)
            }
            Step::Line(x, y) => {
                let [x, y] = self.point(x, y);
                Step::Line(x, y)
            }
            Step::Cubic([a, b, c, d, x, y]) => {
                let [a, b] = self.point(a, b);
                let [c, d] = self.point(c, d);
                let [x, y] = self.point(x, y);
                Step::Cubic([a, b, c, d, x, y])
            }
            Step::Close => Step::Close,
        }).collect::<Vec<_>>();
        let mut style = contours.style;
        let mut dash = std::borrow::Cow::Borrowed(contours.dash.as_slice());
        if self.scale != 1. && let PathStyleKey::Stroke { width, .. } = &mut style {
            *width = (f32::from_bits(*width) * self.scale).to_bits();
            dash = std::borrow::Cow::Owned(dash.iter().map(|length| length * self.scale).collect());
        }
        let key = super::path_key(style, &dash, &steps);
        let contours = Contours::new(style, &steps, &dash);
        super::Outline { contours, bounds: self.bounds(path.bounds), area: self.bounds(path.area), key }
    }
}

#[ffi_export]
pub fn loom_snapshot_mark() -> u64 {
    thread_local! { static NEXT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    stage(|s| {
        if !s.is_painting || s.is_layered() || s.blend.is_some() {
            return 0;
        }
        if s.frame.snapshot == 0 {
            s.frame.snapshot = NEXT.get().wrapping_add(1).max(1);
            NEXT.set(s.frame.snapshot);
        }
        (u64::from(s.frame.snapshot) << 32) | s.frame.items.len() as u64
    })
}

#[ffi_export]
pub fn loom_snapshot_previous(image: u32, start: u64, end: u64, x: f32, y: f32, w: f32, h: f32) -> bool {
    let mut kept = false;
    let map = stage(|s| {
        let frame = s.replay.last.as_ref()?;
        let bounds = rect(x, y, w, h);
        if start == 0 || start >= end || start >> 32 != end >> 32 || start >> 32 != u64::from(frame.snapshot) || bounds.is_empty() {
            return None;
        }
        let items = frame.items.get(start as u32 as usize..end as u32 as usize)?;
        if Snapshot::keep(image, bounds, items) {
            kept = true;
            return None;
        }
        let drawn: Vec<_> = items.iter().enumerate().filter_map(|(item, part)| match &part.shape {
            Shape::Path(path, _) => Some(Drawn { item, contours: Rc::clone(&path.contours) }),
            _ => None,
        }).collect();
        let group = Group::gather(items, 0, &frame.stops, &drawn)?;
        render_snapshot(group, bounds, s.scale, &drawn, &mut s.layers.sources, &mut s.layers.glyphs)
    });
    kept || map.is_some_and(|map| media::show_snapshot(image, map.width(), map.height(), map.take()))
}

#[ffi_export]
pub fn loom_snapshot_begin() {
    begin_layer(true);
    stage(|s| s.clips.push(boundless()));
}

#[ffi_export]
pub fn loom_snapshot_end(image: u32, x: f32, y: f32, w: f32, h: f32) -> bool {
    finish_snapshot(image, rect(x, y, w, h), false)
}

#[ffi_export]
pub fn loom_snapshot_children(image: u32, w: f32, h: f32) -> bool {
    finish_snapshot(image, rect(0., 0., w, h), true)
}

fn finish_snapshot(image: u32, bounds: Bounds<Pixels>, partial: bool) -> bool {
    let mut kept = false;
    let map = stage(|s| {
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return None;
        }
        let Some(Capture { start, outer: Some(outer) }) = s.layers.open.pop() else { return None };
        s.clips = outer;
        kept = partial && s.is_painting && !bounds.is_empty() && Snapshot::keep(image, bounds, &s.frame.items[start..]);
        let map = if bounds.is_empty() || kept { None } else { snapshot(s, start, bounds, partial) };
        s.frame.items.truncate(start);
        s.layers.forget(start);
        map
    });
    kept || map.is_some_and(|map| media::show_snapshot(image, map.width(), map.height(), map.take()))
}

#[ffi_export]
pub fn loom_blur_begin() {
    begin_layer(false);
}

#[ffi_export]
pub fn loom_blur_end(sigma: f32) -> bool {
    let (painted, moves) = stage(|s| {
        let Some(Capture { start, outer: None }) = s.layers.open.last() else { return (false, false) };
        let start = *start;
        s.layers.open.pop();
        let painted = sigma > 0. && sigma.is_finite() && paint_layer(s, start, Effect::Blur(sigma, None));
        if !painted {
            unmix(s, start);
        }
        (painted, std::mem::take(&mut s.layers.is_moving))
    });
    if moves {
        loom_host_redraw();
    }
    painted
}

#[ffi_export]
pub fn loom_reveal_begin() {
    begin_layer(false);
}

#[ffi_export]
pub fn loom_reveal_end(w: f32, h: f32, radius: f32, inverted: bool, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) -> bool {
    stage(|s| {
        let curve = std::mem::take(&mut s.curve);
        let Some(Capture { start, outer: None }) = s.layers.open.last() else { return false };
        let start = *start;
        s.layers.open.pop();
        if start == s.frame.items.len() {
            return true;
        }
        let reveal = Reveal { size: [w, h], radius, curve, inverted, matrix: [a, b, c, d, x, y] };
        if w > 0. && h > 0. && [w, h, radius, a, b, c, d, x, y].into_iter().all(f32::is_finite) {
            if !paint_layer(s, start, Effect::Reveal(reveal)) {
                unmix(s, start);
                reveal.fallback(s, start);
            }
            return true;
        }
        s.frame.items.truncate(start);
        s.layers.forget(start);
        false
    })
}

#[ffi_export]
pub fn loom_bend_begin() {
    begin_layer(true);
}

#[ffi_export]
pub fn loom_bend_end(height: f32, fade: f32, above: f32, geometry: c_slice::Ref<'_, f32>, alphas: c_slice::Ref<'_, f32>) -> bool {
    stage(|s| {
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return false;
        }
        let Some(Capture { start, outer: Some(outer) }) = s.layers.open.pop() else { return false };
        let source = std::mem::replace(&mut s.clips, outer).first().copied();
        if height > 0.
            && let Some(source) = source
            && let Some((radii, rest)) = geometry.split_first_chunk::<4>()
            && let (strips, []) = rest.as_chunks::<4>()
        {
            let bend = Bend { source, height, fade, above, radii: *radii, strips, alphas: &alphas };
            if paint_layer(s, start, Effect::Bend(bend)) {
                return true;
            }
        }
        s.frame.items.truncate(start);
        s.layers.forget(start);
        false
    })
}

#[ffi_export]
pub fn loom_fill_begin(x: f32, y: f32, w: f32, h: f32) {
    begin_layer(true);
    stage(|s| s.clips.push(rect(x, y, w, h)));
}

#[ffi_export]
pub fn loom_fill_pass(across: f32, down: f32, flags: u32, x: f32, y: f32, w: f32, h: f32, sx: f32, sy: f32) {
    stage(|s| s.layers.passes.extend([across, down, flags as f32, x, y, w, h, sx, sy].map(finite)));
}

#[ffi_export]
pub fn loom_fill_end(x: f32, y: f32, w: f32, h: f32, a: f32, b: f32, c: f32, d: f32, opacity: f32, width: f32, height: f32) -> bool {
    stage(|s| {
        let passes = std::mem::take(&mut s.layers.passes);
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return false;
        }
        let Some(Capture { start, outer: Some(outer) }) = s.layers.open.pop() else { return false };
        let view = std::mem::replace(&mut s.clips, outer).first().copied().unwrap_or_default();
        let fill = FillChain { view, shown: rect(x, y, w, h), corners: corners(a, b, c, d), opacity, size: [width, height], passes: &passes };
        if !view.is_empty() && fill.size.into_iter().all(|v| v.is_finite() && v > 0.) && paint_layer(s, start, Effect::Fill(fill)) {
            return true;
        }
        s.frame.items.truncate(start);
        s.layers.forget(start);
        false
    })
}

#[ffi_export]
pub fn loom_effect_begin(x: f32, y: f32, w: f32, h: f32, reach: f32) {
    stage(|s| {
        let view = rect(x, y, w, h);
        let near = px(finite(reach).clamp(0., FAR));
        let seen = s.clips.last().map_or(view, |clip| view.intersect(&clip.dilate(near)));
        let scale = if s.scale > 0. { s.scale } else { 1. };
        let [l, t, r, b] = edges(&seen);
        let (left, top) = ((l * scale).floor() / scale, (t * scale).floor() / scale);
        let region = rect(left, top, (r * scale).ceil() / scale - left, (b * scale).ceil() / scale - top);
        let outer = std::mem::replace(&mut s.clips, vec![if seen.is_empty() { Bounds::default() } else { region }]);
        s.layers.open.push(Capture { start: s.frame.items.len(), outer: Some(outer) });
    });
}

#[ffi_export]
pub fn loom_effect_pass(across: f32, down: f32, flags: u32, x: f32, y: f32, w: f32, h: f32) {
    stage(|s| s.layers.passes.extend([across, down, flags as f32, x, y, w, h].map(finite)));
}

#[ffi_export]
pub fn loom_effect_end(kind: u32, time: f32, x: f32, y: f32, w: f32, h: f32, across: f32, down: f32, starts: c_slice::Ref<'_, f32>, columns: u32) -> bool {
    let (given, inputs) = (shader::arguments(), shader_texture::inputs());
    stage(|s| {
        let passes = std::mem::take(&mut s.layers.passes);
        if !matches!(s.layers.open.last(), Some(Capture { outer: Some(_), .. })) {
            return false;
        }
        let Some(Capture { start, outer: Some(outer) }) = s.layers.open.pop() else { return false };
        let region = std::mem::replace(&mut s.clips, outer).first().copied().unwrap_or_default();
        let shade = Kind::new(kind).map(|kind| Shade { kind, time: finite(time), size: [finite(across), finite(down)], arguments: if matches!(kind, Kind::Program(_)) { given } else { given.map(|v| v.map(finite)) }, starts: &starts, columns: columns as usize, passes: &passes, inputs });
        if let Some(shade) = shade
            && !region.is_empty()
            && paint_layer(s, start, Effect::Shade(shade, rect(x, y, w, h), region))
        {
            return true;
        }
        let clip = s.clips.last().copied().unwrap_or_default();
        for item in &mut s.frame.items[start..] {
            let seen = item.clip.intersect(&clip);
            item.clip = if seen.is_empty() { Bounds::default() } else { seen };
        }
        unmix(s, start);
        false
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        STAGE, begin, layer::{loom_fade_begin, loom_fade_end, loom_mix_end, loom_round_begin, loom_round_end}, loom_blend, loom_clip_pop, loom_clip_push, loom_gradient, loom_gradient_stop, loom_path_begin, loom_path_close, loom_path_fill, loom_path_line, loom_path_move,
        loom_path_stroke, loom_quad, loom_shadow, loom_smooth_corners, replay::{loom_record_begin, loom_record_end}, reset,
    };
    use super::*;
    use crate::desktop::{glass::set_window_effects, media::tests::exclusive};

    #[test]
    fn channel_rounding_matches_at_every_half_boundary() {
        let old = |value: f32| if value < 0.5 { 0 } else { (value + 0.5) as u8 };
        for channel in -1..=256 {
            let half = channel as f32 + 0.5;
            for offset in -64..=64 {
                let value = f32::from_bits(half.to_bits().wrapping_add_signed(offset));
                assert_eq!(round_channel(value), value.round() as u8);
                assert_eq!(round_channel(value), old(value));
            }
        }
        for value in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
            f32::MIN_POSITIVE,
            -f32::MIN_POSITIVE,
            f32::from_bits(1),
            -f32::from_bits(1),
            0.,
            -0.,
            0.5_f32.next_down(),
            0.5,
            254.5_f32.next_down(),
            254.5,
            255.,
        ] {
            assert_eq!(round_channel(value), value.round() as u8);
            assert_eq!(round_channel(value), old(value));
        }
    }

    fn start() {
        begin(rect(0., 0., 400., 400.), 1.);
        set_window_effects(true);
    }

    fn start_plain() {
        start();
        set_window_effects(false);
    }

    fn square(x: f32, y: f32) {
        loom_quad(x, y, 40., 40., 0., 0., 0., 0., 0xff0000ff, 0., 0);
    }

    fn images() -> Vec<(Bounds<Pixels>, Arc<RenderImage>)> {
        STAGE.with_borrow(|s| {
            s.frame.items.iter().filter_map(|item| match &item.shape {
                Shape::Image(draw) => Some((draw.bounds, draw.data())),
                _ => None,
            }).collect()
        })
    }

    fn count() -> usize {
        STAGE.with_borrow(|s| s.frame.items.len())
    }

    fn held() -> usize {
        STAGE.with_borrow(|s| s.layers.held.len())
    }

    fn sweep() -> usize {
        let mut retired = 0;
        stage(|s| s.layers.sweep(|_| retired += 1));
        retired
    }

    fn turned() -> Vec<Rc<Turned>> {
        STAGE.with_borrow(|s| s.frame.items.iter().filter_map(|item| if let Shape::Turned(turned) = &item.shape { Some(Rc::clone(turned)) } else { None }).collect())
    }

    fn quarter(x: f32, y: f32) -> bool {
        loom_turn_end(0., 1., -1., 0., x, y, 1.)
    }

    fn texel(turned: &Turned, x: u32, y: u32) -> [u8; 4] {
        let EffectContents::Pixels(pixels) = &turned.picture.contents else { panic!() };
        pixels.as_chunks::<4>().0[(y * turned.picture.texture.size[0] + x) as usize]
    }

    fn at(image: &RenderImage, across: f32, down: f32) -> [u8; 4] {
        let size = image.size(0);
        let (w, h) = (size.width.0 as f32, size.height.0 as f32);
        image.as_bytes(0).unwrap().as_chunks::<4>().0[(h * down) as usize * size.width.0 as usize + (w * across) as usize]
    }

    #[test]
    fn reveal_tracks_the_local_mask_and_inverts_rounded_corners() {
        let _guard = exclusive();
        reset();
        let frame = |x: f32, shift: f32, inverted: bool| {
            start();
            loom_reveal_begin();
            square(x, 100.);
            assert!(loom_reveal_end(20., 20., 10., inverted, 1., 0., 0., 1., x + shift, 110.));
            images().pop().unwrap().1
        };
        let normal = frame(40., 10., false);
        assert_eq!(at(&normal, 0.5, 0.5)[3], 255);
        assert_eq!(at(&normal, 0.26, 0.26)[3], 0);
        assert!(Arc::ptr_eq(&normal, &frame(80., 10., false)));
        assert_eq!(at(&frame(80., 21., false), 0.5, 0.5)[3], 0);
        let inverse = frame(40., 10., true);
        assert_eq!(at(&inverse, 0.5, 0.5)[3], 0);
        assert_eq!(at(&inverse, 0.26, 0.26)[3], 255);
        reset();
    }

    #[test]
    fn a_continuous_mask_leaves_its_edges_earlier_than_a_circle_and_keeps_the_diagonal() {
        let mask = |curve, side: f32| {
            let reveal = Reveal { size: [side, 60.], radius: 20., curve, inverted: false, matrix: [1., 0., 0., 1., 0., 0.] };
            let mut map = Pixmap::new(side as u32 * 2, 120).unwrap();
            map.fill(Color::WHITE);
            let (image, bands) = (reveal.draw(map, 2.).unwrap(), reveal.bands(rect(0., 0., side, 60.)));
            let cover = move |x: f32, y: f32| at(&image, x / side, y / 60.)[3];
            let same = (0..side as i32).flat_map(|x| (0..60).map(move |y| (x as f32 + 0.5, y as f32 + 0.5)));
            let same = same.filter(|(x, y)| (cover(*x, *y) > 127) == bands.iter().any(|b| b.contains(&point(px(*x), px(*y))))).count();
            assert!(same as f32 > side * 60. * 0.97, "{side} {same}");
            cover
        };
        let (arc, smooth, narrow) = (mask(CornerCurve::Circular, 100.), mask(CornerCurve::Continuous, 100.), mask(CornerCurve::Continuous, 40.));
        assert_eq!([arc(21., 0.), arc(7.5, 7.5), smooth(32., 0.), smooth(7.5, 7.5), smooth(4.5, 4.5)], [255, 255, 255, 255, 0]);
        assert!((100..200).contains(&smooth(20., 0.)), "{}", smooth(20., 0.));
        for (x, y) in [(79.5, 0.), (79.5, 59.5), (20., 59.5)] {
            assert!(smooth(x, y).abs_diff(smooth(20., 0.)) < 16, "{x} {y} {}", smooth(x, y));
        }
        assert!(narrow(20., 0.) > 240, "{}", narrow(20., 0.));
    }

    #[test]
    fn the_curve_of_a_mask_holds_for_one_mask() {
        let _guard = exclusive();
        reset();
        let corner = |smooth: bool| {
            start();
            loom_reveal_begin();
            square(0., 0.);
            if smooth {
                loom_smooth_corners(true);
            }
            assert!(loom_reveal_end(40., 40., 12., false, 1., 0., 0., 1., 0., 0.));
            images().pop().unwrap().1.as_bytes(0).unwrap().as_chunks::<4>().0.iter().map(|p| p[3] as u32).sum::<u32>()
        };
        let [round, smooth] = [false, true].map(corner);
        assert!(smooth < round, "{smooth} {round}");
        loom_reveal_begin();
        loom_smooth_corners(true);
        assert!(loom_reveal_end(40., 40., 12., false, 1., 0., 0., 1., 0., 0.));
        square(0., 0.);
        STAGE.with_borrow(|s| assert_eq!(s.frame.items.last().unwrap().curve, CornerCurve::Circular));
        reset();
    }

    #[test]
    fn nested_reveals_clip_an_unsupported_shadow_without_replaying_it() {
        let _guard = exclusive();
        reset();
        start();
        loom_reveal_begin();
        loom_reveal_begin();
        loom_shadow(0., 0., 40., 40., 0., 0., 0., 0., 0., 0., 3., 0., true, 0x000000ff);
        assert!(loom_reveal_end(20., 20., 10., true, 1., 0., 0., 1., 10., 10.));
        assert!(loom_reveal_end(30., 40., 0., false, 1., 0., 0., 1., 0., 0.));
        STAGE.with_borrow(|s| {
            assert_eq!(s.frame.items.len(), 1);
            let Shape::Masked(shape, bands) = &s.frame.items[0].shape else { panic!() };
            assert!(matches!(**shape, Shape::Shadow(..)));
            let coverage = |x, y| bands.iter().filter(|b| b.contains(&point(px(x), px(y)))).count();
            assert_eq!(coverage(5., 5.), 1);
            assert_eq!(coverage(11., 11.), 1);
            assert_eq!(coverage(20., 19.), 0);
            assert_eq!(coverage(35., 5.), 0);
            assert!(s.layers.open.is_empty());
        });
        reset();
    }

    #[test]
    fn fallback_bands_follow_a_rotated_diamond() {
        let reveal = Reveal { size: [10., 10.], radius: 0., curve: CornerCurve::Circular, inverted: false, matrix: [1., 1., -1., 1., 20., 10.] };
        let bands = reveal.bands(rect(0., 0., 40., 40.));
        let inside = |x, y| bands.iter().any(|b| b.contains(&point(px(x), px(y))));
        assert!(inside(20., 12.));
        assert!(inside(12., 20.));
        assert!(!inside(12., 12.));
        assert!(!inside(28., 28.));
    }

    #[test]
    fn reveal_rotates_the_mask_and_discards_failed_captures() {
        let _guard = exclusive();
        reset();
        start();
        loom_reveal_begin();
        square(0., 0.);
        assert!(loom_reveal_end(20., 10., 0., false, 0., 1., -1., 0., 20., 10.));
        let image = images().pop().unwrap().1;
        assert_eq!(at(&image, 0.375, 0.625)[3], 255);
        assert_eq!(at(&image, 0.625, 0.375)[3], 0);
        loom_reveal_begin();
        square(40., 40.);
        assert!(!loom_reveal_end(20., 10., f32::NAN, false, 1., 0., 0., 1., 0., 0.));
        assert_eq!(count(), 1);
        reset();
    }

    #[test]
    fn a_group_becomes_one_image_that_keeps_its_color_and_fades_out() {
        let _guard = exclusive();
        reset();
        start();
        square(0., 0.);
        loom_blur_begin();
        square(100., 100.);
        square(140., 100.);
        assert!(loom_blur_end(4.));
        assert_eq!(count(), 2);
        let (bounds, image) = images().pop().unwrap();
        assert_eq!(bounds, rect(88., 88., 104., 64.));
        assert_eq!(at(&image, 0.5, 0.5), [0, 0, 255, 255]);
        assert!(at(&image, 0.01, 0.5)[3] < 6);
        let edge = at(&image, 12. / 104., 0.5)[3];
        assert!((90..=165).contains(&edge), "{edge}");
        reset();
    }

    #[test]
    fn equal_groups_share_an_image_until_a_frame_without_them() {
        let _guard = exclusive();
        reset();
        let frame = |x: f32| {
            start();
            loom_blur_begin();
            square(x, 50.);
            assert!(loom_blur_end(3.));
            images().pop().unwrap().1
        };
        let first = frame(50.);
        assert_eq!(sweep(), 0);
        assert!(Arc::ptr_eq(&first, &frame(50.)));
        assert_eq!(sweep(), 0);
        assert!(Arc::ptr_eq(&first, &frame(180.)));
        assert_eq!((sweep(), held()), (0, 1));
        start();
        assert_eq!((sweep(), held()), (1, 0));
        reset();
    }

    fn softened(sigma: f32) -> Arc<RenderImage> {
        start_plain();
        loom_blur_begin();
        square(50., 50.);
        assert!(loom_blur_end(sigma));
        images().pop().unwrap().1
    }

    #[test]
    fn a_changing_blur_draws_its_content_once_and_ends_exact() {
        let _guard = exclusive();
        reset();
        let known = || STAGE.with_borrow(|s| s.layers.canvases.values().map(|canvas| canvas.map.data().as_ptr()).collect::<Vec<_>>());
        let exact = softened(4.6);
        reset();
        let first = softened(4.);
        sweep();
        let moving = softened(4.4);
        let drawn = known();
        assert_eq!(drawn.len(), 1);
        assert!(moving.size(0).width < first.size(0).width);
        sweep();
        assert!(!Arc::ptr_eq(&moving, &softened(4.6)));
        assert_eq!(known(), drawn);
        sweep();
        let last = softened(4.6);
        assert_eq!((last.size(0), last.as_bytes(0)), (exact.size(0), exact.as_bytes(0)));
        sweep();
        assert!(Arc::ptr_eq(&last, &softened(4.6)));
        sweep();
        assert_eq!((held(), known().len()), (1, 0));
        reset();
    }

    #[test]
    fn equal_groups_with_a_changing_blur_share_an_image() {
        let _guard = exclusive();
        reset();
        let frame = |sigma: f32| {
            start_plain();
            for x in [20., 180.] {
                loom_blur_begin();
                square(x, 50.);
                assert!(loom_blur_end(sigma));
            }
            let shown = images();
            assert!(Arc::ptr_eq(&shown[0].1, &shown[1].1));
            sweep();
            assert_eq!(held(), 1);
        };
        for sigma in [4., 4.2, 4.4, 4.4, 4.4] {
            frame(sigma);
        }
        reset();
    }

    #[test]
    fn a_row_with_a_changing_blur_is_painted_again() {
        let _guard = exclusive();
        reset();
        let whole = |sigma: f32| {
            start_plain();
            loom_record_begin();
            loom_blur_begin();
            square(50., 50.);
            assert!(loom_blur_end(sigma));
            let row = loom_record_end();
            sweep();
            row.whole
        };
        assert_eq!([4., 4.2, 4.4, 4.4, 4.4].map(whole), [true, false, false, true, true]);
        reset();
    }

    #[test]
    fn a_group_that_cannot_be_blurred_stays_as_it_was() {
        let _guard = exclusive();
        reset();
        start();
        loom_blur_begin();
        square(10., 10.);
        loom_shadow(10., 10., 40., 40., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
        assert!(!loom_blur_end(4.));
        assert_eq!((count(), images().len()), (2, 0));
        loom_blur_begin();
        loom_blend(1, false);
        square(10., 10.);
        assert!(loom_blur_end(4.));
        assert_eq!((count(), images().len()), (3, 1));
        for sigma in [0., -1., f32::NAN, f32::INFINITY] {
            loom_blur_begin();
            square(10., 10.);
            assert!(!loom_blur_end(sigma));
        }
        loom_blur_begin();
        assert!(!loom_blur_end(4.));
        assert!(!loom_blur_end(4.));
        assert_eq!((count(), held()), (7, 1));
        reset();
    }

    #[test]
    fn a_picture_with_depth_fills_a_sheet_with_a_partial_pixel() {
        let mut white = Pixmap::new(100, 50).unwrap();
        white.fill(tiny_skia::Color::WHITE);
        let place = Placement { flat: Transform::from_scale(1.001, 1.), depth: [1e-9, 0., 1.] };
        let shown = |sx: f32| projected(&place, white.as_ref(), &rect(0., 0., 100.1, 50.), [0.; 2], [sx, 1.], [101, 50]).unwrap().0.pixel(100, 25).unwrap().alpha();
        assert_eq!((shown(101. / 100.1), shown(1.)), (255, 0));
    }

    #[test]
    fn without_effects_a_blend_in_an_upright_stretched_view_reads_the_window() {
        let _guard = exclusive();
        reset();
        start();
        let supported = loom_glass_supported();
        set_window_effects(false);
        let turned = |a: f32, b: f32, depth: f32| {
            assert!(loom_turn_begin());
            loom_blend(1, false);
            square(10., 10.);
            loom_blend(0, false);
            loom_turn_depth(depth, 0., 1.);
            loom_turn_end(a, b, 0., 1., if a < 0. { 100. } else { 0. }, 0., 1.)
        };
        assert_eq!([turned(2., 0., 0.), turned(2., 0., 0.001), turned(2., 0.5, 0.001), turned(2., 0.5, 0.), turned(-1., 0., 0.)], [false, false, false, true, false]);
        set_window_effects(supported);
        reset();
    }

    #[test]
    fn without_effects_a_view_with_depth_keeps_its_soft_edge() {
        let _guard = exclusive();
        reset();
        start();
        let supported = loom_glass_supported();
        set_window_effects(false);
        for (left, zoom) in [(0.4, 1.), (0., 4.)] {
            assert!(loom_turn_begin());
            loom_quad(left, 0., 40., 40., 0., 0., 0., 0., 0xff0000ff, 0., 0);
            loom_turn_depth(0.001, 0., 1.);
            assert!(loom_turn_end(zoom, 0., 0., 1., 20.7, 0., 1.));
            let (place, image) = images().pop().unwrap();
            assert_eq!(at(&image, 0., 0.5)[3], 0, "{place:?}");
        }
        set_window_effects(supported);
        reset();
    }

    #[test]
    fn without_effects_a_blend_is_a_picture_or_kept_for_one() {
        let _guard = exclusive();
        reset();
        start();
        let supported = loom_glass_supported();
        set_window_effects(false);
        let blends = || STAGE.with_borrow(|s| s.frame.items.iter().filter(|item| matches!(item.shape, super::super::Shape::Blend(..) | super::super::Shape::Group(..))).count());
        let draw = || {
            square(10., 10.);
            loom_blend(17, false);
            square(10., 10.);
            assert!(loom_fade_begin());
            square(20., 20.);
            loom_mix_end(1, false, 0.5)
        };
        assert!(draw());
        assert_eq!((count(), images().len(), blends()), (3, 2, 0));
        for refuses in [false, true] {
            loom_blur_begin();
            assert!(draw());
            assert_eq!(blends(), 3);
            if refuses {
                loom_shadow(10., 10., 40., 40., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
            }
            assert_eq!(loom_blur_end(4.), !refuses);
            assert_eq!(blends(), 0);
        }
        set_window_effects(supported);
        reset();
    }

    #[test]
    fn paths_and_clips_are_drawn_into_the_group() {
        let _guard = exclusive();
        reset();
        start();
        loom_blur_begin();
        loom_clip_push(100., 100., 40., 80.);
        loom_path_begin();
        for (i, (x, y)) in [(100., 100.), (180., 100.), (180., 180.), (100., 180.)].into_iter().enumerate() {
            if i == 0 { loom_path_move(x, y) } else { loom_path_line(x, y) }
        }
        loom_path_close();
        loom_path_fill(0x00ff00ff, false);
        loom_clip_pop();
        assert!(loom_blur_end(2.));
        let (bounds, image) = images().pop().unwrap();
        assert_eq!(bounds, rect(94., 94., 52., 92.));
        assert_eq!(at(&image, 0.5, 0.5), [0, 255, 0, 255]);
        reset();
    }

    fn band<'a>(strips: &'a [[f32; 4]], alphas: &'a [f32]) -> Bend<'a> {
        Bend {
            source: rect(0., 0., 40., 20.),
            height: 20.,
            fade: 4.,
            above: 40.,
            radii: [0.; 4],
            strips,
            alphas,
        }
    }

    #[test]
    fn an_identity_strip_keeps_the_source_row_and_width() {
        let bend = band(&[[0., 1., 20., 1.]], &[1., 0.]);
        assert!(bend.valid(2.));
        for y in [0., 0.5, 6.25, 16.] {
            assert_eq!(bend.row(y), Some([y, 1., 1.]));
        }
    }

    #[test]
    fn a_compressed_strip_interpolates_in_perspective() {
        let mut bend = band(&[[0., 1., 10., 0.5]], &[1., 0.]);
        bend.height = 10.;
        assert!(bend.valid(2.));
        let [source, scale, alpha] = bend.row(5.).unwrap();
        assert!((source - 20. / 3.).abs() < 1e-5);
        assert_eq!((scale, alpha), (0.75, 1.));
        assert_eq!(bend.row(10.), Some([20., 0.5, 0.]));
    }

    #[test]
    fn the_fade_interpolates_the_supplied_mask() {
        let bend = band(&[[0., 1., 20., 1.]], &[1., 0.75, 0.]);
        for (y, alpha) in [(12., 1.), (16., 1.), (17., 0.875), (18., 0.75), (19., 0.375), (20., 0.)] {
            assert_eq!(bend.row(y).unwrap()[2], alpha);
        }
    }

    fn reference_bend(bend: &Bend<'_>, map: &Pixmap, resolution: f32) -> Option<Arc<RenderImage>> {
        let width = map.width() as usize;
        let height = (bend.height * resolution).ceil() as usize;
        let logical_width = f32::from(bend.source.size.width);
        let output_x = width as f32 / logical_width;
        let output_y = height as f32 / bend.height;
        let center = logical_width * resolution / 2.;
        let source = map.data().as_chunks::<4>().0;
        let mut pixels = vec![0u8; width.checked_mul(height)?.checked_mul(4)?];
        let mask = if bend.radii.iter().any(|r| *r > 0.) {
            let mut path = PathBuilder::new();
            rounded(&mut path, [0., -bend.above, f32::from(bend.source.size.width), bend.height], bend.radii);
            let mut mask = Mask::new(width as u32, height as u32)?;
            mask.fill_path(&path.finish()?, FillRule::Winding, true, Transform::from_scale(output_x, output_y));
            Some(mask)
        } else {
            None
        };
        for (row, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
            let y = ((row as f32 + 0.5) / output_y).min(bend.height);
            let [from, scale, alpha] = bend.row(y)?;
            let sy = (from * resolution - 0.5).clamp(0., map.height() as f32 - 1.);
            let y0 = sy as usize;
            let y1 = (y0 + 1).min(map.height() as usize - 1);
            let dy = sy - y0 as f32;
            for (column, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = (column as f32 + 0.5 - width as f32 / 2.) / output_x;
                let sx = center + x * resolution / scale - 0.5;
                if sx <= -1. || sx >= width as f32 {
                    continue;
                }
                let x0 = sx.floor() as i32;
                let dx = sx - x0 as f32;
                let sample = |x: i32, y: usize| {
                    if (0..width as i32).contains(&x) { source[y * width + x as usize] } else { [0; 4] }
                };
                let (a, b) = (sample(x0, y0), sample(x0 + 1, y0));
                let (c, d) = (sample(x0, y1), sample(x0 + 1, y1));
                let opacity = alpha * mask.as_ref().map_or(1., |m| f32::from(m.data()[row * width + column]) / 255.);
                for channel in 0..4 {
                    let top = mix(f32::from(a[channel]), f32::from(b[channel]), dx);
                    let bottom = mix(f32::from(c[channel]), f32::from(d[channel]), dx);
                    pixel[channel] = (mix(top, bottom, dy) * opacity).round() as u8;
                }
            }
        }
        bitmap(width as u32, height as u32, pixels)
    }

    #[test]
    fn sampled_bends_match_reference_pixels() {
        let profiles: [&[[f32; 4]]; 3] = [
            &[[0., 1., 21., 1.]],
            &[[0., 1., 7., 0.87], [7., 0.87, 14., 0.65], [14., 0.65, 21., 0.3]],
            &[[0., 0.5, 10., 1.], [10., 1., 21., 1.5]],
        ];
        let fades: [&[f32]; 3] = [&[1., 0.], &[0.3, 1., 0.25], &[0., 0.]];
        let mut rng = 43u32;
        for width in [3.25f32, 40., 127.5, 640.] {
            for resolution in [0.75f32, 1., 1.25, 2.] {
                let mut map = Pixmap::new((width * resolution).ceil() as u32, (30. * resolution).ceil() as u32).unwrap();
                for (i, pixel) in map.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let [r, g, b, a] = rng.to_le_bytes();
                    let a = if i / 7 % 3 == 0 { 0 } else { a };
                    let most = if i % 7 == 3 { 255 } else { a };
                    *pixel = [r.min(most), g.min(most), b.min(most), a];
                }
                for strips in profiles {
                    for alphas in fades {
                        for radii in [[0.; 4], [3., 5., 8., 4.]] {
                            let bend = Bend { source: rect(0., 0., width, 30.), height: 21., fade: 6., above: 40., radii, strips, alphas };
                            assert!(bend.valid(resolution));
                            let expected = reference_bend(&bend, &map, resolution).unwrap();
                            let actual = bend.draw(&map, resolution).unwrap();
                            assert_eq!(actual.as_bytes(0).unwrap(), expected.as_bytes(0).unwrap());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_fractional_scale_fades_to_the_center_of_the_last_row() {
        let mut bend = band(&[[0., 1., 21., 1.]], &[1., 0.]);
        bend.source = rect(0., 0., 40., 21.);
        bend.height = 21.;
        bend.fade = 6.;
        assert!(bend.valid(1.25));
        let mut map = Pixmap::new(50, 27).unwrap();
        map.fill(tiny_skia::Color::WHITE);
        let image = bend.draw(&map, 1.25).unwrap();
        let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
        assert_eq!(pixels.len(), 50 * 27);
        let last = 21. / 27. / 2. / 6. * 255.;
        assert!((f32::from(pixels[26 * 50 + 25][3]) - last).abs() <= 1.);
        assert_eq!(pixels[10 * 50 + 25][3], 255);
    }

    #[test]
    fn a_bend_can_sample_below_the_window_and_falls_back_inside_it() {
        let _guard = exclusive();
        reset();
        begin(rect(0., 0., 40., 40.), 1.);
        let geometry = [0., 0., 0., 0., 0., 1., 10., 1.];
        let alphas = [1., 0.];
        let capture = |sunken: bool| {
            loom_clip_push(0., 30., 40., 10.);
            loom_bend_begin();
            loom_clip_push(0., 30., 40., 20.);
            square(0., 40.);
            if sunken {
                loom_shadow(0., 30., 40., 20., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
            }
            loom_clip_pop();
            let result = loom_bend_end(10., 2., 30., geometry.as_slice().into(), alphas.as_slice().into());
            loom_clip_pop();
            result
        };
        assert!(capture(false));
        let (bounds, image) = images().pop().unwrap();
        assert_eq!(bounds, rect(0., 30., 40., 10.));
        assert_eq!(at(&image, 0.5, 0.2)[3], 0);
        assert_eq!(at(&image, 0.5, 0.7), [0, 0, 255, 255]);
        begin(rect(0., 0., 40., 40.), 1.);
        assert!(!capture(true));
        assert!(images().is_empty());
        STAGE.with_borrow(|s| {
            assert_eq!(s.clips, [rect(0., 0., 40., 40.)]);
            assert!(s.frame.items.is_empty());
        });
        reset();
    }

    fn painted(width: u32, height: u32, bgra: [u8; 4]) -> Arc<RenderImage> {
        let image = BgraImage::from_bgra(width, height, bgra.repeat((width * height) as usize)).unwrap();
        Arc::new(RenderImage::from_frames([ImageFrame { image, delay: Duration::ZERO }]))
    }

    fn picture(data: &Arc<RenderImage>) {
        let (bounds, image) = (rect(100., 100., 40., 40.), rect(80., 100., 80., 40.));
        super::super::image(media::Draw { bounds, image, radii: Corners::default(), opacity: 1., data: data.clone() });
    }

    #[test]
    fn a_picture_is_cropped_blurred_and_replaced_with_its_next_frame() {
        let _guard = exclusive();
        reset();
        let sources = || STAGE.with_borrow(|s| s.layers.sources.pictures.len());
        let frame = |data: &Arc<RenderImage>| {
            start_plain();
            loom_blur_begin();
            square(140., 100.);
            picture(data);
            assert!(loom_blur_end(2.));
            images().pop().unwrap()
        };
        let green = painted(1000, 500, [0, 128, 0, 255]);
        let (bounds, first) = frame(&green);
        assert_eq!(bounds, rect(94., 94., 92., 52.));
        assert_eq!((at(&first, 0.25, 0.5), at(&first, 0.8, 0.5)), ([0, 128, 0, 255], [0, 0, 255, 255]));
        assert_eq!((sweep(), sources()), (0, 1));
        assert!(Arc::ptr_eq(&first, &frame(&green).1));
        let half = painted(10, 5, [200, 100, 0, 128]);
        let [b, g, r, a] = at(&frame(&half).1, 0.25, 0.5);
        assert!(b.abs_diff(100) < 2 && g.abs_diff(50) < 2 && r == 0 && a.abs_diff(128) < 2, "{b} {g} {r} {a}");
        assert_eq!((held(), Arc::strong_count(&green), Arc::strong_count(&half)), (2, 1, 1));
        assert_eq!(sweep(), 0);
        start_plain();
        assert_eq!((sweep(), sweep(), sources(), held()), (2, 0, 0, 0));
        assert_eq!((Arc::strong_count(&green), Arc::strong_count(&half)), (1, 1));
        reset();
    }

    #[test]
    fn dropped_picture_is_not_pinned_and_fresh_image_does_not_collide() {
        let _guard = exclusive();
        reset();
        let blur_picture = |data: &Arc<RenderImage>| {
            start_plain();
            loom_blur_begin();
            picture(data);
            assert!(loom_blur_end(2.));
            images().pop().unwrap().1
        };
        let first = painted(16, 16, [0, 200, 0, 255]);
        let blurred_first = blur_picture(&first);
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(at(&blurred_first, 0.5, 0.5), [0, 200, 0, 255]);
        drop(first);
        let second = painted(16, 16, [200, 0, 0, 255]);
        let blurred_second = blur_picture(&second);
        assert_eq!(Arc::strong_count(&second), 1);
        assert!(!Arc::ptr_eq(&blurred_first, &blurred_second));
        assert_eq!(at(&blurred_second, 0.5, 0.5), [200, 0, 0, 255]);
        reset();
    }

    #[test]
    fn a_source_swaps_red_and_blue_and_keeps_every_channel_below_its_alpha() {
        let bgra: Vec<_> = (0..=255).flat_map(|a| (0..=255).map(move |c: u8| [c, 255 - c, c / 2, a])).collect();
        let image = BgraImage::keep_premultiplied(256, 256, bgra.as_flattened().to_vec()).unwrap();
        let data = Arc::new(RenderImage::from_frames([ImageFrame { image, delay: Duration::ZERO }]));
        let mut sources = Sources::default();
        let map = source(&mut sources, &data, blur::SOURCE_SIDE).unwrap();
        for ([b, g, r, a], shown) in bgra.into_iter().zip(map.data().as_chunks::<4>().0) {
            assert_eq!(*shown, [r.min(a), g.min(a), b.min(a), a]);
        }
    }

    #[test]
    fn a_captured_picture_keeps_its_opacity() {
        let _guard = exclusive();
        reset();
        let green = painted(10, 5, [0, 128, 0, 255]);
        let frame = |opacity: f32| {
            start_plain();
            loom_blur_begin();
            let whole = rect(100., 100., 80., 40.);
            super::super::image(media::Draw { bounds: whole, image: whole, radii: Corners::default(), opacity, data: green.clone() });
            assert!(loom_blur_end(2.));
            at(&images().pop().unwrap().1, 0.5, 0.5)
        };
        assert_eq!(frame(1.), [0, 128, 0, 255]);
        let [b, g, r, a] = frame(0.5);
        assert!(b == 0 && g.abs_diff(64) < 2 && r == 0 && a.abs_diff(128) < 2, "{b} {g} {r} {a}");
        assert_eq!(sweep(), 0);
        reset();
    }

    #[test]
    fn a_shadow_lies_under_the_shape_and_reaches_further() {
        let _guard = exclusive();
        reset();
        start();
        loom_blur_begin();
        loom_shadow(100., 100., 40., 40., 0., 0., 0., 0., 0., 10., 4., 0., false, 0x0000ffff);
        square(100., 100.);
        assert!(loom_blur_end(1.));
        let (bounds, image) = images().pop().unwrap();
        assert_eq!(bounds, rect(85., 95., 70., 70.));
        assert_eq!(at(&image, 0.5, 0.4), [0, 0, 255, 255]);
        let [b, _, r, a] = at(&image, 0.5, 48. / 70.);
        assert!(b > 150 && r < 10 && a > 150, "{b} {r} {a}");
        reset();
    }

    #[test]
    fn a_large_blur_is_drawn_small() {
        let _guard = exclusive();
        reset();
        start();
        loom_blur_begin();
        loom_quad(0., 0., 400., 400., 0., 0., 0., 0., 0x3390ecff, 0., 0);
        assert!(loom_blur_end(40.));
        let size = images().pop().unwrap().1.size(0);
        assert!(size.width.0 <= 70 && size.height.0 <= 70, "{size:?}");
        reset();
    }

    #[test]
    fn a_turned_picture_keeps_its_pixels_and_moves_its_corners() {
        let _guard = exclusive();
        reset();
        let green = painted(10, 5, [0, 128, 0, 255]);
        let frame = |x: f32| {
            start();
            loom_clip_push(0., 0., 300., 300.);
            assert!(loom_turn_begin());
            picture(&green);
            assert!(quarter(x, 0.));
            loom_clip_pop();
            STAGE.with_borrow(|s| assert_eq!((s.clips.len(), s.frame.items[0].clip), (1, rect(0., 0., 300., 300.))));
            turned().pop().unwrap()
        };
        let first = frame(300.);
        assert_eq!((first.picture.texture.size, first.bounds()), ([42, 42], rect(159., 99., 42., 42.)));
        assert_eq!((texel(&first, 0, 20), texel(&first, 1, 1), texel(&first, 40, 40)), ([0; 4], [0, 128, 0, 255], [0, 128, 0, 255]));
        sweep();
        assert!(Rc::ptr_eq(&first.picture, &frame(280.).picture));
        sweep();
        start();
        sweep();
        STAGE.with_borrow(|s| assert!(s.layers.turned.is_empty() && s.layers.sources.pictures.is_empty()));
        reset();
    }

    #[test]
    fn plain_shapes_stay_exact_and_what_cannot_be_turned_is_taken_back() {
        let _guard = exclusive();
        reset();
        start();
        square(0., 0.);
        assert!(loom_turn_begin());
        square(100., 100.);
        assert!(!quarter(300., 0.));
        assert!(loom_turn_begin());
        picture(&painted(4, 4, [9; 4]));
        loom_shadow(10., 10., 40., 40., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
        assert!(!quarter(300., 0.));
        assert!(loom_turn_begin());
        picture(&painted(4, 4, [9; 4]));
        assert!(!loom_turn_end(f32::NAN, 0., 0., 1., 0., 0., 1.));
        assert!(!quarter(0., 0.));
        assert_eq!((count(), STAGE.with_borrow(|s| s.clips.len())), (1, 1));
        assert!(loom_turn_begin());
        assert!(quarter(0., 0.));
        assert!(loom_turn_begin());
        loom_clip_push(100., 100., 20., 20.);
        square(100., 100.);
        loom_clip_pop();
        assert!(quarter(300., 0.));
        assert_eq!(turned().pop().unwrap().picture.texture.size, [22, 22]);
        reset();
    }

    #[test]
    fn only_shapes_that_stay_exact_are_given_back() {
        let _guard = exclusive();
        reset();
        let triangle = || {
            loom_path_begin();
            loom_path_move(0., 0.);
            loom_path_line(40., 0.);
            loom_path_line(20., 40.);
            loom_path_close();
        };
        let given = |[a, b, c, d]: [f32; 4], shape: &dyn Fn()| {
            start();
            assert!(loom_turn_begin());
            shape();
            !loom_turn_end(a, b, c, d, 100., 100., 1.)
        };
        let filled = || {
            triangle();
            loom_path_fill(0x00ff00ff, false);
        };
        let stroked = || {
            triangle();
            loom_path_stroke(0x00ff00ff, 4., 0, 0);
        };
        let rounded = || loom_quad(0., 0., 40., 40., 8., 8., 8., 8., 0xff0000ff, 0., 0);
        let bordered = || loom_quad(0., 0., 40., 40., 0., 0., 0., 0., 0xff0000ff, 4., 0x00ff00ff);
        let shade = || {
            loom_gradient(90.);
            loom_gradient_stop(0., 0xff0000ff);
            loom_gradient_stop(1., 0x0000ffff);
        };
        let shaded = || {
            shade();
            square(0., 0.);
        };
        let shaded_path = || {
            shade();
            filled();
        };
        for (turn, exact) in [([0.6, 0.8, -0.8, 0.6], true), ([-2., 0., 0., 2.], true), ([1., 0., 0.5, 1.], false), ([1., 0.5, 0.5, 1.], false), ([2., 0., 0., 1.], false), ([0.6, 0.8, -0.4, 0.3], false)] {
            assert!(given(turn, &|| square(0., 0.)) && given(turn, &filled), "{turn:?}");
            assert!([&stroked as &dyn Fn(), &rounded, &bordered].iter().all(|shape| given(turn, shape) == exact), "{turn:?}");
            assert!(!given(turn, &shaded) && !given(turn, &shaded_path), "{turn:?}");
        }
        let green = painted(10, 5, [0, 128, 0, 255]);
        let photo = |radius: f32| {
            let bounds = rect(0., 0., 40., 20.);
            let radii = Corners::all(px(radius));
            super::super::image(media::Draw { bounds, image: bounds, radii, opacity: 1., data: green.clone() });
        };
        for (turn, exact) in [([2., 0., 0., 1.], true), ([0.5, 0., 0., 3.], true), ([-2., 0., 0., 1.], false), ([0., 2., -1., 0.], false), ([2., 0., 0.5, 1.], false)] {
            assert_eq!(given(turn, &|| photo(0.)), exact, "{turn:?}");
            assert!(!given(turn, &|| photo(6.)), "{turn:?}");
        }
        let blurred = || {
            loom_blur_begin();
            square(0., 0.);
            assert!(loom_blur_end(2.));
        };
        assert!(!given([2., 0., 0., 1.], &blurred));
        reset();
    }

    #[test]
    fn only_the_seen_part_of_a_tall_view_is_drawn() {
        let _guard = exclusive();
        reset();
        let tall = |x: f32| {
            start();
            assert!(loom_turn_begin());
            loom_quad(0., -9000., 100., 18000., 0., 0., 0., 0., 0xff0000ff, 0., 0);
            picture(&painted(4, 4, [9; 4]));
            loom_turn_end(-1., 0., 0., 1., x, 0., 1.)
        };
        assert!(tall(200.));
        assert_eq!(turned().pop().unwrap().picture.texture.size, [142, 402]);
        assert!(!tall(-900.));
        reset();
    }

    #[test]
    fn a_large_picture_is_turned_in_detail_and_turns_nest() {
        let _guard = exclusive();
        reset();
        begin(rect(0., 0., 2000., 2000.), 1.);
        set_window_effects(true);
        let fine = painted(1600, 1000, [0, 0, 200, 255]);
        assert!(loom_turn_begin());
        super::super::image(media::Draw::whole(rect(0., 0., 1600., 1000.), Arc::clone(&fine)));
        assert!(quarter(1200., 0.));
        assert_eq!(STAGE.with_borrow(|s| s.layers.sources.pictures.values().map(|source| source.map.width()).collect::<Vec<_>>()), [1600]);
        begin(rect(0., 0., 400., 400.), 1.);
        assert!(loom_turn_begin());
        assert!(loom_turn_begin());
        square(0., 0.);
        picture(&fine);
        assert!(quarter(200., 0.));
        assert!(loom_turn_end(-1., 0., 0., 1., 200., 0., 1.));
        let outer = turned().pop().unwrap();
        assert_eq!(turned().len(), 1);
        let [left, top] = [outer.place.flat.tx, outer.place.flat.ty];
        let pixel = |x: f32, y: f32| texel(&outer, (left - x) as u32, (y - top) as u32);
        assert_eq!((pixel(20., 20.), pixel(120., 120.), pixel(60., 60.)), ([255, 0, 0, 255], [200, 0, 0, 255], [0; 4]));
        reset();
    }

    #[test]
    fn a_view_between_two_pixels_is_blended_with_its_neighbors() {
        let _guard = exclusive();
        reset();
        start();
        let supported = loom_glass_supported();
        let moved = |x: f32| loom_turn_end(1., 0., 0., 1., x, 0., 1.);
        assert!(loom_turn_begin());
        square(0., 0.);
        assert!(moved(10.25));
        assert_eq!(turned().pop().unwrap().place.flat.tx, 9.25);
        assert!(loom_turn_begin());
        assert!(loom_turn_begin());
        square(0., 0.);
        assert!(moved(10.25));
        assert!(quarter(200., 0.));
        let outer = turned().pop().unwrap();
        let nested = |across: f32| texel(&outer, (across - outer.place.flat.ty) as u32, 20)[3];
        assert_eq!([9., 11., 49., 51.].map(nested), [0, 255, 255, 0]);
        assert!((190..=192).contains(&nested(10.)) && (63..=65).contains(&nested(50.)), "{} {}", nested(10.), nested(50.));
        set_window_effects(false);
        assert!(loom_turn_begin());
        square(0., 0.);
        assert!(moved(10.25));
        let (place, flat) = images().pop().unwrap();
        let alpha = |x: f32| flat.as_bytes(0).unwrap().as_chunks::<4>().0[20 * flat.size(0).width.0 as usize + (x - f32::from(place.left())) as usize][3];
        assert_eq!([11., 49.].map(alpha), [255, 255]);
        assert!((190..=192).contains(&alpha(10.)) && (63..=65).contains(&alpha(50.)), "{} {}", alpha(10.), alpha(50.));
        set_window_effects(supported);
        reset();
    }

    fn block(x: f32, y: f32, w: f32, h: f32) {
        loom_path_begin();
        loom_path_move(x, y);
        for (x, y) in [(x + w, y), (x + w, y + h), (x, y + h)] {
            loom_path_line(x, y);
        }
        loom_path_close();
        loom_path_fill(0x00ff00ff, false);
    }

    #[test]
    fn a_shadow_takes_the_shape_of_the_content_and_moves_without_a_new_blur() {
        let _guard = exclusive();
        reset();
        let frame = |x: f32| {
            start();
            loom_clip_push(0., 0., 300., 300.);
            loom_shade_begin();
            block(x, 100., 20., 60.);
            block(x + 60., 100., 20., 60.);
            loom_clip_push(x, 100., 80., 10.);
            square(x, 100.);
            loom_clip_pop();
            assert!(loom_shade_end(0., 5., 2., 0x0000ff80));
            loom_clip_pop();
            assert_eq!(count(), 4);
            STAGE.with_borrow(|s| {
                assert!(matches!(s.frame.items[0].shape, Shape::Image(_)) && s.layers.drawn.is_empty() && s.clips.len() == 1);
                assert_eq!([1, 3].map(|i| s.frame.items[i].clip), [rect(0., 0., 300., 300.), rect(x, 100., 80., 10.)]);
            });
            sweep();
            images().pop().unwrap()
        };
        let (bounds, image) = frame(100.);
        assert_eq!(bounds, rect(93., 98., 94., 74.));
        let [b, g, r, a] = at(&image, 17. / 94., 0.7);
        assert!(b.abs_diff(128) < 3 && g == 0 && r == 0 && a.abs_diff(128) < 3, "{b} {g} {r} {a}");
        assert_eq!(at(&image, 0.5, 0.7), [0; 4]);
        let (moved, same) = frame(140.);
        assert_eq!(moved, rect(133., 98., 94., 74.));
        assert!(Arc::ptr_eq(&image, &same));
        reset();
    }

    #[test]
    fn content_without_a_shadow_stays_and_a_captured_path_keeps_its_steps() {
        let _guard = exclusive();
        reset();
        start();
        assert!(!loom_shade_end(0., 0., 2., 0xff));
        loom_shade_begin();
        assert!(!loom_shade_end(0., 0., 2., 0xff));
        loom_shade_begin();
        square(10., 10.);
        assert!(!loom_shade_end(f32::NAN, 0., 2., 0xff));
        assert_eq!((count(), images().len()), (1, 0));
        loom_blur_begin();
        loom_shade_begin();
        block(100., 100., 40., 40.);
        assert!(loom_shade_end(60., 0., 0., 0x0000ffff));
        assert!(loom_blur_end(1.));
        let (bounds, image) = images().pop().unwrap();
        assert_eq!(count(), 2);
        let pixel = |x: f32, y: f32| at(&image, (x - f32::from(bounds.origin.x)) / f32::from(bounds.size.width), (y - f32::from(bounds.origin.y)) / f32::from(bounds.size.height));
        assert_eq!((pixel(120., 120.), pixel(180., 120.), pixel(150., 120.)), ([0, 255, 0, 255], [255, 0, 0, 255], [0; 4]));
        reset();
    }

    #[test]
    fn layers_inside_a_captured_view_are_drawn_like_on_the_screen() {
        let _guard = exclusive();
        reset();
        start();
        assert!(loom_turn_begin());
        loom_quad(100., 100., 40., 40., 0., 0., 0., 0., 0xffffffff, 0., 0);
        assert!(loom_fade_begin());
        square(100., 100.);
        loom_quad(110., 110., 20., 20., 0., 0., 0., 0., 0x0000ffff, 0., 0);
        assert!(loom_fade_end(0.5));
        loom_round_begin();
        block(150., 100., 40., 40.);
        loom_round_end(150., 100., 40., 40., 20., 0., 0., 0., false);
        assert!(loom_turn_end(-1., 0., 0., 1., 300., 0., 0.5));
        let turned = turned().pop().unwrap();
        let [w, _] = turned.picture.texture.size;
        let pixel = |x: u32, y: u32| texel(&turned, x + w - 192, y - 98);
        assert_eq!([pixel(105, 105), pixel(120, 120)], [[255, 128, 128, 255], [128, 128, 255, 255]]);
        assert_eq!([pixel(151, 101), pixel(170, 120), pixel(188, 101)], [[0; 4], [0, 255, 0, 255], [0, 255, 0, 255]]);
        assert_eq!(turned.opacity, 0.5);
        reset();
    }

    fn effect(kind: u32, time: f32, view: [f32; 4], given: &[[f32; 4]]) -> bool {
        let [x, y, w, h] = view;
        for v in given {
            shader::loom_shader_argument(v[0], v[1], v[2], v[3]);
        }
        loom_effect_end(kind, time, x, y, w, h, w, h, [].as_slice().into(), 0)
    }

    #[test]
    fn an_effect_replaces_the_content_of_its_view() {
        let _guard = exclusive();
        reset();
        start();
        square(0., 0.);
        loom_effect_begin(100., 100., 40., 40., 0.);
        square(80., 100.);
        square(120., 100.);
        assert!(effect(1, 0., [100., 100., 40., 40.], &[[0., 0., 1., 1.]]));
        assert_eq!(count(), 2);
        let (bounds, image) = images().pop().unwrap();
        assert_eq!(bounds, rect(100., 100., 40., 40.));
        assert_eq!((at(&image, 0.2, 0.5), at(&image, 0.9, 0.9)), ([255, 0, 0, 255], [255, 0, 0, 255]));
        STAGE.with_borrow(|s| assert_eq!(s.clips.len(), 1));
        reset();
    }

    #[test]
    fn an_effect_draws_only_what_its_clip_shows() {
        let _guard = exclusive();
        reset();
        start();
        loom_clip_push(110., 0., 10., 400.);
        loom_effect_begin(100., 100., 40., 40., 4.);
        square(100., 100.);
        assert!(effect(0, 0., [100., 100., 40., 40.], &[[1., 0., 0., 0.]]));
        loom_clip_pop();
        assert_eq!(images()[0].0, rect(106., 100., 18., 40.));
        STAGE.with_borrow(|s| assert_eq!(s.frame.items[0].clip, rect(110., 0., 10., 400.)));
        reset();
    }

    #[test]
    fn a_rejected_fill_restores_the_clip_and_discards_the_capture() {
        let _guard = exclusive();
        reset();
        start();
        loom_clip_push(4., 4., 20., 20.);
        stage(|s| s.layers.fill_pixels = STILL_AREA as usize);
        loom_fill_begin(0., 0., 40., 40.);
        square(0., 0.);
        loom_fill_pass(4., 0., 0, 0., 0., 0., 0., 1., 1.);
        assert!(!loom_fill_end(0., 0., 40., 40., 0., 0., 0., 0., 1., 40., 40.));
        square(0., 0.);
        STAGE.with_borrow(|s| {
            assert_eq!(s.frame.items.len(), 1);
            assert_eq!(s.frame.items[0].clip, rect(4., 4., 20., 20.));
            assert!(s.layers.passes.is_empty());
        });
        loom_clip_pop();
        reset();
    }

    #[test]
    fn changing_fill_passes_keeps_the_source_until_it_disappears() {
        let _guard = exclusive();
        reset();
        let frame = |radius: f32, scale: f32| {
            begin(rect(0., 0., 400., 400.), scale);
            loom_fill_begin(100., 100., 40., 40.);
            square(100., 100.);
            loom_fill_pass(radius, 0., 0, 0., 0., 0., 0., 1., 1.);
            assert!(loom_fill_end(100., 100., 40., 40., 0., 0., 0., 0., 1., 40., 40.));
            let source = STAGE.with_borrow(|s| s.layers.canvases.values().map(|canvas| canvas.map.data().as_ptr()).collect::<Vec<_>>());
            (source, images().pop().unwrap().1)
        };
        let (source, first) = frame(2., 1.);
        assert_eq!(source.len(), 1);
        sweep();
        let (same, hit) = frame(2., 1.);
        assert_eq!(same, source);
        assert!(Arc::ptr_eq(&first, &hit));
        sweep();
        let (same, changed) = frame(30., 1.);
        assert_eq!(same, source);
        assert_ne!(first.as_bytes(0), changed.as_bytes(0));
        sweep();
        let (_, larger) = frame(2., 2.);
        assert_eq!(larger.as_bytes(0).unwrap().len(), 80 * 80 * 4);
        sweep();
        start();
        sweep();
        assert_eq!((held(), STAGE.with_borrow(|s| s.layers.canvases.len())), (0, 0));
        reset();
    }

    #[test]
    fn a_moving_effect_draws_its_content_once() {
        let _guard = exclusive();
        reset();
        let frame = |time: f32| {
            start();
            loom_effect_begin(100., 100., 40., 40., 4.);
            square(100., 100.);
            assert!(effect(4, time, [100., 100., 40., 40.], &[]));
            let known = STAGE.with_borrow(|s| s.layers.canvases.values().map(|canvas| canvas.map.data().as_ptr()).collect::<Vec<_>>());
            (known, images().pop().unwrap().1)
        };
        let (first, still) = frame(0.1);
        assert_eq!(first.len(), 1);
        sweep();
        let (second, moved) = frame(0.2);
        assert_eq!(first, second);
        assert!(!Arc::ptr_eq(&still, &moved));
        sweep();
        assert!(Arc::ptr_eq(&moved, &frame(0.2).1));
        sweep();
        start();
        sweep();
        assert_eq!((held(), STAGE.with_borrow(|s| s.layers.canvases.len())), (0, 0));
        reset();
    }

    #[test]
    fn noise_is_drawn_once_for_each_step_of_its_grain() {
        let _guard = exclusive();
        let frame = |index: usize| {
            start();
            loom_effect_begin(100., 100., 40., 40., 0.);
            square(100., 100.);
            loom_quad(110., 110., 20., 20., 5., 5., 5., 5., 0x20c04080, 0., 0);
            assert!(effect(3, index as f32 / 60., [100., 100., 40., 40.], &[[0.5, 0., 0., 0.]]));
            sweep();
            let content = STAGE.with_borrow(|s| s.layers.canvases.values().map(|canvas| canvas.map.data().as_ptr()).collect::<Vec<_>>());
            (content, images().pop().unwrap().1)
        };
        let expected: Vec<_> = (1..60).map(|index| {
            reset();
            frame(index).1.as_bytes(0).unwrap().to_vec()
        }).collect();
        reset();
        let content = frame(1).0;
        assert_eq!(content.len(), 1);
        let mut shown: Vec<Arc<RenderImage>> = Vec::new();
        for (index, expected) in (1..60).zip(&expected) {
            let (known, image) = frame(index);
            assert_eq!(known, content);
            assert!(image.as_bytes(0) == Some(expected.as_slice()), "frame {index}");
            if shown.last().is_none_or(|last| !Arc::ptr_eq(last, &image)) {
                shown.push(image);
            }
        }
        assert_eq!(shown.len(), 24);
        assert!(shown.windows(2).all(|pair| pair[0].as_bytes(0) != pair[1].as_bytes(0)));
        reset();
    }

    #[test]
    fn a_content_shadow_takes_the_shape_of_the_effect() {
        let _guard = exclusive();
        reset();
        let wave = [[4., 0., 0., 0.], [1e6, 0., 0., 0.], [1., 0., 0., 0.]];
        let frame = |time: f32| {
            start();
            loom_clip_push(0., 0., 300., 300.);
            loom_shade_begin();
            loom_effect_begin(100., 100., 40., 40., 4.);
            square(100., 100.);
            assert!(effect(4, time, [100., 100., 40., 40.], &wave));
            assert!(loom_shade_end(60., 0., 0., 0x0000ffff));
            loom_clip_pop();
            sweep();
            STAGE.with_borrow(|s| assert!(s.frame.items.iter().all(|item| item.clip == rect(0., 0., 300., 300.)) && s.layers.open.is_empty()));
            let [(place, shadow), (view, shown)] = images().try_into().unwrap();
            assert_eq!(view, rect(100., 100., 40., 40.));
            let down = |y: f32| at(&shadow, (180. - f32::from(place.origin.x)) / f32::from(place.size.width), (y - f32::from(place.origin.y)) / f32::from(place.size.height));
            ([down(120.), down(138.)], [at(&shown, 0.5, 0.5), at(&shown, 0.5, 0.95)], shadow)
        };
        let (cast, shown, still) = frame(0.);
        assert_eq!((cast, shown), ([[255, 0, 0, 255]; 2], [[0, 0, 255, 255]; 2]));
        assert!(Arc::ptr_eq(&still, &frame(0.).2));
        let (cast, shown, _) = frame(std::f32::consts::FRAC_PI_2);
        assert_eq!((cast, shown), ([[255, 0, 0, 255], [0; 4]], [[0, 0, 255, 255], [0; 4]]));
        assert_eq!(held(), 2);
        reset();
    }

    #[test]
    fn content_that_cannot_be_captured_stays_as_it_was() {
        let _guard = exclusive();
        reset();
        start();
        loom_clip_push(0., 0., 120., 120.);
        loom_effect_begin(100., 100., 40., 40., 30.);
        square(100., 100.);
        loom_shadow(100., 100., 40., 40., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
        assert!(!effect(1, 0., [100., 100., 40., 40.], &[]));
        STAGE.with_borrow(|s| assert_eq!(s.frame.items[0].clip, rect(100., 100., 20., 20.)));
        assert!(!effect(1, 0., [100., 100., 40., 40.], &[]));
        loom_effect_begin(100., 100., 40., 40., 0.);
        square(100., 100.);
        assert!(!effect(u32::MAX, 0., [100., 100., 40., 40.], &[]));
        loom_effect_begin(300., 300., 40., 40., 0.);
        square(300., 300.);
        assert!(!effect(1, 0., [300., 300., 40., 40.], &[]));
        assert_eq!((count(), images().len(), held()), (3, 0, 0));
        STAGE.with_borrow(|s| assert_eq!(s.clips.len(), 2));
        reset();
    }

    #[test]
    fn a_picture_keeps_its_detail_under_an_effect() {
        let _guard = exclusive();
        reset();
        let stripes: Vec<u8> = (0..1024 * 1024).flat_map(|i| if i % 1024 % 2 == 0 { [0, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
        let image = BgraImage::from_premultiplied_bgra(1024, 1024, stripes).unwrap();
        let data = Arc::new(RenderImage::from_frames([ImageFrame { image, delay: Duration::ZERO }]));
        begin(rect(0., 0., 512., 512.), 2.);
        loom_effect_begin(0., 0., 512., 512., 0.);
        let whole = rect(0., 0., 512., 512.);
        super::super::image(media::Draw { bounds: whole, image: whole, radii: Corners::default(), opacity: 1., data });
        assert!(effect(1, 0., [0., 0., 512., 512.], &[[0., 0., 0., 1.], [0.0001, 0., 0., 0.]]));
        let shown = images().pop().unwrap().1;
        assert_eq!(shown.size(0).width.0, 1024);
        assert_ne!(at(&shown, 0.25, 0.5), at(&shown, 0.251, 0.5));
        reset();
    }

    fn snapshot_of(area: [f32; 4], draw: impl Fn()) -> Option<([u32; 2], Vec<[u8; 4]>)> {
        let id = media::loom_image_create();
        loom_snapshot_begin();
        draw();
        let [x, y, w, h] = area;
        let taken = loom_snapshot_end(id, x, y, w, h);
        let size = [media::loom_image_width(id), media::loom_image_height(id)];
        let mut bgra = vec![0; (size[0] * size[1] * 4) as usize];
        let read = media::loom_image_read(id, bgra.as_mut_slice().into());
        media::loom_image_close(id);
        assert_eq!(taken, read);
        taken.then(|| (size, bgra.as_chunks::<4>().0.to_vec()))
    }

    #[test]
    fn a_saved_backdrop_fades_like_a_live_backdrop() {
        use crate::desktop::backdrop::{LoomBackdrop, loom_backdrop};

        let _guard = exclusive();
        reset();
        media::reset();
        let levels = std::array::from_fn::<_, 32, _>(|i| 1. - i as f32 / 31.);
        for edge in [0., 40.] {
            for (left, opacity) in [(0., 0.5), (30., 0.5), (0., 0.25)] {
                let draw = |x, opacity| {
                    let look = LoomBackdrop { blur: 8., saturation: 1., opacity, edge, ..Default::default() };
                    assert!(loom_backdrop(x, 10., 40., 40., 3., 3., 3., 3., look, levels[..].into()));
                };
                start();
                let mark = loom_snapshot_mark();
                draw(0., 0.8);
                let end = loom_snapshot_mark();
                drop(super::super::end());

                start();
                let picture = media::loom_image_create();
                assert!(loom_snapshot_previous(picture, mark, end, 0., 10., 40., 40.));
                media::loom_snapshot_paint(picture, left, 10., 40., 40., opacity);
                draw(left, 0.8 * opacity);
                let frame = super::super::end();
                assert_eq!(frame.items().len(), 2);
                assert!(frame.items()[0].shape == frame.items()[1].shape, "edge {edge}, x {left}, opacity {opacity}");
                media::loom_image_close(picture);
            }
        }
        reset();
    }

    #[test]
    fn a_saved_page_scales_like_a_live_page() {
        let _guard = exclusive();
        reset();
        media::reset();
        let draw = |x: f32, y: f32, scale: f32| {
            loom_clip_push(x + 4. * scale, y, 40. * scale, 40. * scale);
            loom_quad(x, y, 20. * scale, 32. * scale, 0., 0., 0., 0., 0xff0000ff, 0., 0);
            loom_clip_pop();
        };
        for (before, after) in [(1., 0.5), (0.5, 1.)] {
            start();
            let mark = loom_snapshot_mark();
            draw(10., 20., before);
            let end = loom_snapshot_mark();
            drop(super::super::end());

            start();
            let picture = media::loom_image_create();
            assert!(loom_snapshot_previous(picture, mark, end, 10., 20., 40. * before, 40. * before));
            let actual = snapshot_of([80., 60., 40., 40.], || {
                loom_clip_push(80., 60., 40., 40.);
                media::loom_snapshot_paint(picture, 80., 60., 40. * after, 40. * after, 1.);
                loom_clip_pop();
            }).unwrap();
            let expected = snapshot_of([80., 60., 40., 40.], || draw(80., 60., after)).unwrap();
            assert!(actual == expected, "scale {before} to {after}");
            media::loom_image_close(picture);
        }
        reset();
    }

    #[test]
    fn a_page_snapshot_uses_only_the_last_frame_in_its_own_window() {
        let _guard = exclusive();
        reset();
        media::reset();
        let view = rect(0., 0., 1200., 800.);
        begin(view, 2.);
        square(0., 0.);
        let start = loom_snapshot_mark();
        square(40., 0.);
        let end = loom_snapshot_mark();
        square(80., 0.);
        drop(super::super::end());
        let image = media::loom_image_create();
        let take = || loom_snapshot_previous(image, start, end, 0., 0., 120., 40.);
        let mut other = super::super::Stage::default();
        super::super::swap(&mut other);
        begin(view, 2.);
        for _ in 0..3 { square(0., 0.); }
        assert_ne!(loom_snapshot_mark(), end);
        drop(super::super::end());
        begin(view, 2.);
        assert!(!take());
        drop(super::super::end());
        super::super::swap(&mut other);
        begin(view, 2.);
        assert!(take());
        let (_, pixels) = snapshot_of([0., 0., 120., 40.], || media::loom_snapshot_paint(image, 0., 0., 120., 40., 1.)).unwrap();
        assert_eq!([pixels[40], pixels[120], pixels[200]], [[0; 4], [0, 0, 255, 255], [0; 4]]);
        media::loom_image_close(image);
        let capped = media::loom_image_create();
        loom_snapshot_begin();
        square(0., 0.);
        assert!(loom_snapshot_end(capped, 0., 0., 1200., 800.));
        assert_eq!([media::loom_image_width(capped), media::loom_image_height(capped)], [2048, 1366]);
        square(0., 0.);
        drop(super::super::end());
        begin(view, 2.);
        assert!(!take());
        media::loom_image_close(capped);
        reset();
    }

    #[test]
    fn a_child_snapshot_skips_an_unsupported_inset_shadow_only() {
        let _guard = exclusive();
        reset();
        media::reset();
        begin(rect(0., 0., 80., 40.), 1.);
        let image = media::loom_image_create();
        loom_snapshot_begin();
        square(0., 0.);
        loom_shadow(0., 0., 40., 40., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
        square(40., 0.);
        assert!(loom_snapshot_children(image, 80., 40.));
        let mut pixels = vec![0; 80 * 40 * 4];
        assert!(media::loom_image_read(image, pixels.as_mut_slice().into()));
        assert!(pixels.as_chunks::<4>().0.iter().all(|pixel| *pixel == [0, 0, 255, 255]));
        assert_eq!(count(), 0);
        media::loom_image_close(image);
        reset();
    }

    #[test]
    fn a_snapshot_keeps_the_pixels_of_its_area_and_draws_nothing() {
        let _guard = exclusive();
        reset();
        media::reset();
        begin(rect(0., 0., 400., 400.), 2.);
        square(300., 300.);
        loom_clip_push(0., 0., 5., 5.);
        let taken = || {
            snapshot_of([0., 0., 50., 40.], || {
                square(10., 10.);
                loom_quad(45., 0., 5., 40., 0., 0., 0., 0., 0x0000ff80, 0., 0);
                loom_clip_push(200., 200., 10., 10.);
                square(200., 200.);
                loom_clip_pop();
            })
        };
        let (size, pixels) = taken().unwrap();
        loom_clip_pop();
        assert_eq!(size, [100, 80]);
        let at = |x: usize, y: usize| pixels[y * 100 + x];
        assert_eq!([at(4, 4), at(40, 40)], [[0; 4], [0, 0, 255, 255]]);
        assert_eq!(at(95, 4), [128, 0, 0, 128]);
        assert_eq!(count(), 1);
        STAGE.with_borrow(|s| assert!(s.layers.open.is_empty() && s.clips.len() == 1));
        drop(super::super::end());
        assert_eq!(taken().unwrap().1, pixels);
        assert_eq!(count(), 0);
        reset();
    }

    #[test]
    fn a_snapshot_is_small_enough_empty_or_refused() {
        let _guard = exclusive();
        reset();
        media::reset();
        begin(rect(0., 0., 400., 400.), 2.);
        set_window_effects(true);
        assert_eq!(snapshot_of([0., 0., 4096., 8.], || square(0., 0.)).unwrap().0, [2048, 4]);
        assert!(snapshot_of([0., 0., 2., 2.], || {}).unwrap().1.iter().all(|pixel| *pixel == [0; 4]));
        assert!(snapshot_of([0., 0., 0., 8.], || square(0., 0.)).is_none());
        let refused = || loom_shadow(0., 0., 40., 40., 0., 0., 0., 0., 0., 2., 4., 0., true, 0x000000ff);
        assert!(snapshot_of([0., 0., 40., 40.], refused).is_none());
        let blended = || {
            square(0., 0.);
            loom_blend(17, false);
            loom_quad(0., 0., 40., 40., 0., 0., 0., 0., 0x0000ffff, 0., 0);
        };
        assert!(snapshot_of([0., 0., 40., 40.], blended).unwrap().1.iter().all(|pixel| *pixel == [255, 0, 255, 255]));
        assert_eq!(count(), 0);
        assert!(!loom_snapshot_end(0, 0., 0., 1., 1.));
        reset();
    }

    #[test]
    fn a_view_whose_first_part_is_a_layer_is_blurred_where_it_stands() {
        let _guard = exclusive();
        reset();
        let supported = loom_glass_supported();
        crate::desktop::glass::set_window_effects(true);
        let blurred = |faded: bool| {
            start_plain();
            loom_blur_begin();
            assert!(!faded || loom_fade_begin());
            square(300., 300.);
            loom_quad(310., 310., 20., 20., 0., 0., 0., 0., 0x0000ffff, 0., 0);
            assert!(!faded || loom_fade_end(0.5));
            assert!(loom_blur_end(2.));
            images().pop().unwrap()
        };
        let ((plain, sharp), (place, image)) = (blurred(false), blurred(true));
        assert_eq!((place, image.size(0)), (plain, sharp.size(0)));
        assert!((127..=129).contains(&at(&image, 0.5, 0.5)[3]));
        crate::desktop::glass::set_window_effects(supported);
        reset();
    }

    #[test]
    fn gather_cursor_handles_mixed_shapes_sparse_paths_and_large_groups() {
        let _guard = exclusive();
        reset();
        start();
        square(0., 0.);
        block(10., 10., 12., 12.);
        loom_blur_begin();
        let total = 512usize;
        let mut expected_drawn = Vec::new();
        STAGE.with_borrow(|s| assert_eq!(s.frame.items.len(), 2));
        for i in 0..total {
            if i % 3 == 0 {
                square((i % 16) as f32 * 4., (i / 16) as f32 * 4.);
            } else {
                STAGE.with_borrow(|s| expected_drawn.push(s.frame.items.len()));
                block((i % 16) as f32 * 4., (i / 16) as f32 * 4., 6., 6.);
            }
        }
        let gathered = STAGE.with_borrow(|s| {
            let group = Group::gather(&s.frame.items[2..], 2, &s.frame.stops, &s.layers.drawn).unwrap();
            let indices: Vec<usize> = group.parts.iter().filter_map(|(_, part)| match part {
                Part::Path(idx, ..) => Some(s.layers.drawn[*idx].item),
                _ => None,
            }).collect();
            assert_eq!(indices, expected_drawn);
            assert!(s.layers.drawn.windows(2).all(|w| w[0].item < w[1].item));
            let missing_one: Vec<Drawn> = s.layers.drawn.iter().skip(1).map(|d| Drawn { item: d.item, contours: Rc::clone(&d.contours) }).collect();
            assert!(Group::gather(&s.frame.items[2..], 2, &s.frame.stops, &missing_one).is_none());
            group.parts.len()
        });
        assert_eq!(gathered, total);
        reset();
    }

    #[test]
    fn shift_forget_and_shade_split_preserve_sorted_drawn_indices() {
        let _guard = exclusive();
        reset();
        start();
        loom_shade_begin();
        block(10., 10., 10., 10.);
        square(20., 10.);
        loom_shade_begin();
        for i in 0..64 {
            if i % 2 == 0 {
                square(i as f32, 30.);
            } else {
                block(i as f32, 30., 8., 8.);
            }
        }
        assert!(loom_shade_end(1., 2., 1., 0x0000ff80));
        STAGE.with_borrow(|s| {
            assert!(s.layers.drawn.windows(2).all(|w| w[0].item < w[1].item));
            assert_eq!(s.layers.drawn.len(), 33);
        });
        assert!(loom_shade_end(0., 3., 1., 0x00ff0080));
        STAGE.with_borrow(|s| assert!(s.layers.drawn.is_empty()));
        stage(|s| {
            let contours = Contours::new(PathStyleKey::Fill(false), &[], &[]);
            for item in [2, 7, 10, 15, 22, 30] {
                s.layers.drawn.push(Drawn { item, contours: Rc::clone(&contours) });
            }
            s.layers.shift(10);
            let shifted: Vec<usize> = s.layers.drawn.iter().map(|d| d.item).collect();
            assert_eq!(shifted, [2, 7, 11, 16, 23, 31]);
            assert!(s.layers.drawn.windows(2).all(|w| w[0].item < w[1].item));
            s.layers.forget(20);
            let kept: Vec<usize> = s.layers.drawn.iter().map(|d| d.item).collect();
            assert_eq!(kept, [2, 7, 11, 16]);
            s.layers.forget(0);
            assert!(s.layers.drawn.is_empty());
        });
        reset();
    }

    fn written(rows: &[(&std::ffi::CStr, u32)], sizes: &[f32]) -> Vec<u32> {
        rows.iter().flat_map(|(text, color)| sizes.iter().map(move |size| (*text, *color, *size))).map(|(text, color, size)| {
            text::loom_text_begin();
            text::loom_text_span(text.into(), c"IBM Plex Sans".into(), size, 400., 0, color, 0., 0.);
            text::loom_text_line(0, u32::MAX, false, 0, 0);
            text::loom_text_end()
        }).collect()
    }

    fn write(ids: &[u32], scale: f32) {
        for (row, id) in ids.iter().enumerate() {
            super::super::loom_text_paint(*id, 0, 10.3, 20.6 + row as f32 * 14.2, scale, 1., false, 0);
        }
    }

    #[test]
    fn a_letter_drawn_again_looks_like_a_new_one() {
        let _guard = exclusive();
        reset();
        text::reset();
        text::tests::install_bundled();
        let ids = written(&[(c"banana bandana", 0x204060ff), (c"nab a banana", 0xff000080), (c"banana bandana", 0x204060ff)], &[12., 15.5]);
        start();
        write(&ids, 1.07);
        let mut glyphs = Glyphs::new();
        STAGE.with_borrow(|s| for resolution in [0.4, 1., 1.75] {
            let group = Group::gather(&s.frame.items, 0, &s.frame.stops, &[]).unwrap();
            let [left, top, right, bottom] = edges(&group.bounds);
            let [width, height] = [right - left, bottom - top].map(|side| (side * resolution).ceil() as u32);
            let mut plain = Pixmap::new(width, height).unwrap();
            for (_, part) in &group.parts {
                let Part::Glyph { origin, params, color, .. } = part else { panic!() };
                let params = RenderGlyphParams { scale_factor: resolution, ..params.clone() };
                let (place, coverage) = letter(&params, *color).unwrap();
                let at = [(origin[0] - left, place.origin.x), (origin[1] - top, place.origin.y)].map(|(v, by)| (v * resolution).round() as i32 + by.0);
                cover(&mut plain, at, place.size.width.0, &coverage, channels(*color), None, None);
            }
            let known = glyphs.len();
            let drawn = group.draw(resolution, &[], &mut Sources::default(), &mut glyphs, false).unwrap();
            assert!(drawn == plain, "{resolution}");
            assert!((glyphs.len() - known) * 3 < group.parts.len(), "{} {known} {}", glyphs.len(), group.parts.len());
        });
        reset();
        text::reset();
    }

    #[test]
    fn a_zooming_letter_in_a_picture_is_rastered_in_the_steps_of_the_window() {
        let _guard = exclusive();
        text::reset();
        text::tests::install_bundled();
        set_window_effects(false);
        let id = written(&[(c"o", 0xff)], &[14.])[0];
        let paint = |scale: f32| super::super::loom_text_paint(id, 0, 10. * scale, 20., scale, 1., false, 0);
        let rastered = || STAGE.with_borrow_mut(|s| {
            s.layers.sweep(drop);
            s.layers.glyphs.keys().map(|(params, _)| f32::from(params.font_size)).collect::<Vec<_>>()
        });
        let scales = [0.9, 0.904, 0.92, 0.92];
        let sizes = |open: fn(), close: fn()| {
            reset();
            scales.map(|scale| {
                begin(rect(0., 0., 400., 400.), 2.);
                square(0., 0.);
                open();
                square(0., 0.);
                paint(scale);
                close();
                rastered()
            })
        };
        let steps = [12.625, 12.625, 12.875, 14. * 0.92].map(|size| vec![size]);
        assert_eq!(sizes(|| loom_round_begin(), || loom_round_end(0., 0., 400., 400., 60., 60., 60., 60., true)), steps);
        assert_eq!(sizes(|| assert!(loom_fade_begin()), || assert!(loom_fade_end(0.5))), steps);
        assert_eq!(sizes(|| assert!(loom_fade_begin()), || assert!(loom_mix_end(1, false, 1.))), steps);
        assert_eq!(sizes(|| {}, || { loom_blend(1, false); square(0., 0.); }), steps);
        let [first, second, third, _] = scales.map(|scale| vec![14. * scale]);
        let exact = [first, second, third, vec![]];
        assert_eq!(sizes(|| loom_blur_begin(), || assert!(loom_blur_end(1.))), exact);
        assert_eq!(sizes(|| assert!(loom_turn_begin()), || assert!(quarter(100., 0.))), exact);
        super::super::end();
        loom_snapshot_begin();
        assert!(loom_fade_begin());
        square(0., 0.);
        paint(0.904);
        assert!(loom_fade_end(0.5));
        loom_snapshot_end(0, 0., 0., 40., 40.);
        assert_eq!(rastered(), [14. * 0.904]);
        reset();
        text::reset();
    }

    #[test]
    fn letters_are_kept_until_a_frame_draws_none_of_them() {
        let _guard = exclusive();
        reset();
        text::reset();
        text::tests::install_bundled();
        let ids = written(&[(c"abc", 0xff)], &[12.]);
        let known = |sigma: f32| {
            start_plain();
            loom_blur_begin();
            write(&ids, 1.);
            assert!(loom_blur_end(sigma));
            STAGE.with_borrow_mut(|s| s.layers.sweep(drop));
            STAGE.with_borrow(|s| s.layers.glyphs.len())
        };
        assert_eq!([5., 4., 4.].map(known), [3, 3, 0]);
        reset();
        text::reset();
    }

    #[test]
    fn write_key_reuses_scratch_buffer_and_cache_hits_share_image() {
        let _guard = exclusive();
        reset();
        start();
        loom_blur_begin();
        for i in 0..8 {
            block(i as f32 * 10. + 20., 20., 12., 12.);
        }
        let first = STAGE.with_borrow_mut(|s| {
            let group = Group::gather(&s.frame.items, 0, &s.frame.stops, &s.layers.drawn).unwrap();
            let mut key = std::mem::take(&mut s.layers.scratch_key);
            group.write_key(&mut key, 1., 2., &s.layers.drawn);
            let first = key.clone();
            let ptr = key.as_ptr();
            let cap = key.capacity();
            group.write_key(&mut key, 1., 2., &s.layers.drawn);
            assert_eq!(key.as_ptr(), ptr);
            assert_eq!(key.capacity(), cap);
            assert_eq!(key, first);
            s.layers.put_scratch_key(key);
            first
        });
        assert!(loom_blur_end(2.));
        let cached = images().pop().unwrap().1;
        let cap_after_first = STAGE.with_borrow(|s| s.layers.scratch_key.capacity());
        assert!(first.len() > 0 && cap_after_first >= first.len());
        start();
        loom_blur_begin();
        for i in 0..8 {
            block(i as f32 * 10. + 60., 60., 12., 12.);
        }
        assert!(loom_blur_end(2.));
        let hit = images().pop().unwrap().1;
        assert!(Arc::ptr_eq(&cached, &hit));
        assert_eq!(STAGE.with_borrow(|s| s.layers.scratch_key.capacity()), cap_after_first);
        reset();
    }

    #[test]
    fn effect_shade_reuses_scratch_key_and_canvas_cache() {
        let _guard = exclusive();
        reset();
        start();
        loom_effect_begin(0., 0., 40., 40., 0.);
        square(0., 0.);
        assert!(effect(1, 0., [0., 0., 40., 40.], &[]));
        let first = images().pop().unwrap().1;
        let cap = STAGE.with_borrow(|s| s.layers.scratch_key.capacity());
        assert!(cap > 0);
        start();
        loom_effect_begin(0., 0., 40., 40., 0.);
        square(0., 0.);
        assert!(effect(1, 0., [0., 0., 40., 40.], &[]));
        let hit = images().pop().unwrap().1;
        assert!(Arc::ptr_eq(&first, &hit));
        assert_eq!(STAGE.with_borrow(|s| s.layers.scratch_key.capacity()), cap);
        start();
        loom_effect_begin(0., 0., 40., 40., 0.);
        square(0., 0.);
        assert!(effect(1, 1., [0., 0., 40., 40.], &[]));
        assert_eq!(STAGE.with_borrow(|s| s.layers.canvases.len()), 1);
        reset();
    }
}

#[cfg(all(test, feature = "capture"))]
mod shots {
    use super::*;
    use super::super::{STAGE, layer::{loom_fade_begin, loom_fade_end}, loom_clip_pop, loom_clip_push, loom_quad, loom_text_paint};
    use crate::desktop::{blend::capture::{quad, shot, shot_at}, glass::set_window_effects, text::{loom_text_begin, loom_text_end, loom_text_line, loom_text_span}};
    use image::{RgbaImage, imageops::rotate90};
    use std::cell::Cell;

    const PAGE: u32 = 0xe0f0ffff;

    pub(super) fn written(text: &std::ffi::CStr, opacity: f32) {
        loom_text_begin();
        loom_text_span(text.into(), c".SystemUIFont".into(), 24., 400., 0, 0x102030ff, 0., 0.);
        loom_text_line(0, u32::MAX, false, 0, 0);
        loom_text_paint(loom_text_end(), 0, 12., 40., 1., opacity, false, 0);
    }

    fn turned(text: &std::ffi::CStr, opacity: f32) {
        quad(0., 0., 60., PAGE);
        assert!(loom_turn_begin());
        written(text, opacity);
        assert!(loom_turn_end(0., 1., -1., 0., 60., 0., 1.));
    }

    fn page() -> RgbaImage {
        shot("emoji-page", 60., || quad(0., 0., 60., PAGE))
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Cover {
        None,
        Fade,
        Turn,
        TurnWithEffects,
    }

    thread_local! {
        static COVERED: Cell<(Cover, f32)> = const { Cell::new((Cover::None, 0.)) };
    }

    fn covered() {
        let (cover, y) = COVERED.get();
        set_window_effects(cover == Cover::TurnWithEffects);
        quad(0., 0., 90., PAGE);
        quad(0., 0., 45., 0xffe0c0ff);
        match cover {
            Cover::Fade => assert!(loom_fade_begin()),
            Cover::Turn | Cover::TurnWithEffects => assert!(loom_turn_begin()),
            Cover::None => {}
        }
        loom_clip_push(3.3, y, 80.3, 70.);
        loom_quad(1., y - 2., 88., 3.8, 0., 0., 0., 0., 0x20a040ff, 0., 0);
        loom_quad(4.3, y + 4.1, 61.7, 22.3, 0., 0., 0., 0., 0x3390ecff, 1., 0xff0000ff);
        loom_quad(4.3, y + 31.1, 61.7, 0.5, 0., 0., 0., 0., 0x000000ff, 0., 0);
        loom_text_begin();
        loom_text_span(c"will move".into(), c".SystemUIFont".into(), 13., 400., 1, 0x102030ff, 0., 0.);
        loom_text_line(0, u32::MAX, false, 0, 0);
        let id = loom_text_end();
        for row in 0..4 {
            loom_text_paint(id, 0, 7.4 + row as f32 * 0.35, y + 18. + row as f32 * 14.3, 1., 1., false, 0);
        }
        loom_clip_pop();
        match cover {
            Cover::Fade => assert!(loom_fade_end(0.998)),
            Cover::Turn | Cover::TurnWithEffects => assert!(loom_turn_end(1., 0., 0., 1., 0., 0., 1.)),
            Cover::None => {}
        }
    }

    #[test]
    fn a_view_keeps_its_pixels_when_it_starts_to_fade_or_turn() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            for y in [3., 3.5, 5.2] {
                let shown = |cover| {
                    COVERED.set((cover, y));
                    shot_at("covered", 90., scale, covered)
                };
                let plain = shown(Cover::None);
                for cover in [Cover::Fade, Cover::Turn, Cover::TurnWithEffects] {
                    let gap = gap(&plain, &shown(cover));
                    assert!(gap <= 3, "{cover:?} at {y}, {scale}x: {gap}");
                }
            }
        }
    }

    fn gap(a: &RgbaImage, b: &RgbaImage) -> u8 {
        a.pixels().flat_map(|pixel| pixel.0).zip(b.pixels().flat_map(|pixel| pixel.0)).map(|(a, b)| a.abs_diff(b)).max().unwrap()
    }

    #[test]
    fn a_turned_emoji_is_the_upright_one_seen_from_the_side() {
        let scenes: [(fn(), fn()); 2] = [
            (|| turned(c"👋", 1.), || { quad(0., 0., 60., PAGE); written(c"👋", 1.); }),
            (|| turned(c"👋", 0.4), || { quad(0., 0., 60., PAGE); written(c"👋", 0.4); }),
        ];
        for (aside, upright) in scenes {
            let (aside, upright) = (shot("emoji-aside", 60., aside), shot("emoji-upright", 60., upright));
            assert!(gap(&upright, &page()) > 60);
            assert!(gap(&aside, &rotate90(&upright)) <= 3, "{}", gap(&aside, &rotate90(&upright)));
        }
    }

    #[test]
    fn a_slanted_emoji_keeps_its_colors_in_every_row() {
        fn slanted() {
            quad(0., 0., 60., PAGE);
            assert!(loom_turn_begin());
            written(c"👋", 1.);
            assert!(loom_turn_end(1., 0., 1., 1., -30.25, 0., 1.));
        }
        fn upright() {
            quad(0., 0., 60., PAGE);
            written(c"👋", 1.);
        }
        let (slanted, upright, page) = (shot("emoji-slanted", 60., slanted), shot("emoji-straight", 60., upright), page());
        let mut inked = 0;
        for (x, y, pixel) in upright.enumerate_pixels() {
            let Some(shown) = (x + y).checked_sub(60).filter(|x| *x < 120).map(|x| slanted.get_pixel(x, y)) else {
                assert_eq!(pixel, page.get_pixel(x, y));
                continue;
            };
            assert!(pixel.0.iter().zip(shown.0).all(|(a, b)| a.abs_diff(b) <= 3), "{x} {y} {pixel:?} {shown:?}");
            inked += u32::from(pixel.0[0].abs_diff(pixel.0[2]) > 60);
        }
        assert!(inked > 300, "{inked}");
    }

    #[test]
    fn a_blur_softens_an_emoji_and_the_letters_next_to_it() {
        fn sharp() {
            quad(0., 0., 60., PAGE);
            written(c"a👋", 1.);
        }
        fn soft() {
            quad(0., 0., 60., PAGE);
            loom_blur_begin();
            written(c"a👋", 1.);
            assert!(loom_blur_end(2.));
        }
        let steepest = |shot: &RgbaImage| {
            shot.rows().flat_map(|row| row.map(|pixel| pixel.0[2]).collect::<Vec<_>>().windows(2).map(|pair| pair[0].abs_diff(pair[1])).collect::<Vec<_>>()).max().unwrap()
        };
        let (sharp, soft) = (shot("emoji-sharp", 60., sharp), shot("emoji-soft", 60., soft));
        assert!(gap(&soft, &page()) > 40);
        assert!(steepest(&soft) * 3 < steepest(&sharp), "{} {}", steepest(&soft), steepest(&sharp));
    }

    #[test]
    fn a_faded_emoji_in_a_blur_fades_once() {
        fn blurred(opacity: f32) {
            quad(0., 0., 60., PAGE);
            loom_blur_begin();
            written(c"👋", opacity);
            assert!(loom_blur_end(2.));
        }
        let [full, half] = [("emoji-full", (|| blurred(1.)) as fn()), ("emoji-half", || blurred(0.5))].map(|(name, scene)| shot(name, 60., scene));
        assert!(gap(&full, &page()) > 40);
        for ((full, half), page) in full.pixels().zip(half.pixels()).zip(page().pixels()) {
            for ((full, half), page) in full.0.into_iter().zip(half.0).zip(page.0) {
                let middle = (f32::from(full) + f32::from(page)) / 2.;
                assert!((f32::from(half) - middle).abs() <= 3., "{half} {middle}");
            }
        }
    }

    #[test]
    fn an_emoji_casts_a_shadow_of_one_color() {
        fn lit() {
            quad(0., 0., 60., 0xffffffff);
            loom_shade_begin();
            written(c"👋", 1.);
            assert!(loom_shade_end(0., 0., 1., 0x0000ffff));
            STAGE.with_borrow_mut(|s| s.frame.items.truncate(2));
        }
        let shot = shot("emoji-shadow", 60., lit);
        assert!(shot.pixels().any(|pixel| pixel.0[0] < 20));
        assert!(shot.pixels().all(|pixel| pixel.0[0] == pixel.0[1] && pixel.0[2] == 255));
    }

    fn plain() -> RgbaImage {
        fn scene() {
            quad(0., 0., 60., 0xffffffff);
            written(c"👋", 1.);
        }
        shot("emoji-plain", 60., scene)
    }

    pub(super) fn gap_on_white(map: &[u8]) -> u8 {
        let laid = map.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [r, g, b, a].map(|v| v.saturating_add(255 - a)));
        gap(&RgbaImage::from_raw(120, 120, laid.collect()).unwrap(), &plain())
    }

    #[test]
    fn a_snapshot_keeps_the_colors_of_an_emoji() {
        thread_local! {
            static SEEN: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
        }
        fn scene() {
            loom_snapshot_begin();
            written(c"👋", 1.);
            let map = stage(|s| {
                let start = s.layers.open.last()?.start;
                snapshot(s, start, rect(0., 0., 60., 60.), false)
            });
            SEEN.set(map.map(|map| map.data().to_vec()).unwrap_or_default());
            loom_snapshot_end(0, 0., 0., 60., 60.);
        }
        shot("emoji-snapshot", 60., scene);
        let gap = gap_on_white(&SEEN.take());
        assert!(gap <= 16, "{gap}");
    }

    #[test]
    fn a_colored_glyph_is_kept_once_for_every_ink() {
        thread_local! {
            static KEPT: Cell<usize> = const { Cell::new(0) };
        }
        fn scene() {
            quad(0., 0., 60., PAGE);
            for (opacity, sigma) in [(1., 2.), (0.5, 2.)] {
                loom_blur_begin();
                written(c"👋", opacity);
                assert!(loom_blur_end(sigma));
            }
            KEPT.set(KEPT.get().max(STAGE.with_borrow(|s| s.layers.glyphs.len())));
        }
        shot("emoji-kept", 60., scene);
        let is_colored = plain().pixels().any(|pixel| pixel.0[0].abs_diff(pixel.0[2]) > 60);
        assert_eq!(KEPT.get(), if is_colored { 1 } else { 2 });
    }
}

#[cfg(all(test, feature = "capture"))]
mod mixing {
    use super::{loom_reveal_begin, loom_reveal_end};
    use super::super::{layer::{loom_fade_begin, loom_fade_end, loom_mix_end}, loom_blend, loom_gradient, loom_gradient_stop, loom_quad};
    use crate::desktop::blend::{MODES, capture::{quad, shot}};

    const CELL: f32 = 8.;
    const BELOW: [u32; 6] = [0x3366ccff, 0xe0a040ff, 0xffffffff, 0x000000ff, 0xd0408080, 0];
    const ABOVE: [u32; 6] = [0x808080ff, 0xf0c0a080, 0x2060c0ff, 0xffffff40, 0x000000ff, 0xc0302000];

    fn cells(modes: std::ops::RangeInclusive<u32>, each: impl Fn(u32, bool, f32, f32, u32)) {
        let first = *modes.start();
        for (mode, linear) in modes.flat_map(|mode| [(mode, false), (mode, true)]) {
            let row = ((mode - first) * 2 + u32::from(linear)) as f32 * CELL;
            for (column, (below, above)) in BELOW.iter().flat_map(|below| ABOVE.map(|above| (*below, above))).enumerate() {
                let x = column as f32 * CELL;
                quad(x, row, CELL, below);
                each(mode, linear, x + 2., row + 2., above);
            }
        }
    }

    fn boxes<const FIRST: u32>() {
        cells(FIRST..=MODES.min(FIRST + 3), |mode, linear, x, y, color| {
            loom_blend(mode, linear);
            quad(x, y, CELL / 2., color);
        });
    }

    fn views<const FIRST: u32>() {
        cells(FIRST..=MODES.min(FIRST + 3), |mode, linear, x, y, color| {
            assert!(loom_fade_begin());
            quad(x, y, CELL / 2., color);
            loom_mix_end(mode, linear, 0.75);
        });
    }

    fn shapes() {
        quad(0., 0., 320., 0x4a7fb0ff);
        for i in 0..24 {
            let (x, y) = ((i % 6) as f32 * 50. + 4., (i / 6) as f32 * 60. + 6.);
            loom_gradient(i as f32 * 15.);
            loom_gradient_stop(0., 0xff8040ff);
            loom_gradient_stop(0.4, 0x20c06080);
            loom_gradient_stop(1., 0x4020ffff);
            loom_blend(i % MODES + 1, i % 2 == 0);
            loom_quad(x, y, 40., 48., i as f32, 4., 20., 0., 0, 0., 0);
        }
    }

    fn on_the_screen(scene: fn()) {
        assert!(loom_fade_begin());
        scene();
        assert!(loom_fade_end(1.));
    }

    fn in_a_picture(scene: fn()) {
        loom_reveal_begin();
        scene();
        assert!(loom_reveal_end(320., 320., 0., false, 1., 0., 0., 1., 0., 0.));
    }

    fn furthest(shader: &image::RgbaImage, processor: &image::RgbaImage) -> (u8, u32, u32) {
        let gap = |(a, b): (&image::Rgba<u8>, &image::Rgba<u8>)| a.0.iter().zip(b.0).map(|(a, b)| a.abs_diff(b)).max().unwrap();
        let size = shader.width();
        shader.pixels().zip(processor.pixels()).map(gap).zip(0u32..).map(|(gap, at)| (gap, at % size, at / size)).max().unwrap()
    }

    fn compare<const FIRST: u32>() {
        let scenes: [(&str, fn(), fn()); 2] = [
            ("boxes", || on_the_screen(boxes::<FIRST>), || in_a_picture(boxes::<FIRST>)),
            ("views", || on_the_screen(views::<FIRST>), || in_a_picture(views::<FIRST>)),
        ];
        for (name, screen, picture) in scenes {
            let (shader, processor) = (shot(name, 320., screen), shot(name, 320., picture));
            let (gap, x, y) = furthest(&shader, &processor);
            let (row, column) = (y / 16, (x / 16) as usize % 36);
            let colors = [shader.get_pixel(x, y).0, processor.get_pixel(x, y).0];
            assert!(gap <= 2, "{name}: {colors:?} in mode {} linear {} below {:08x} above {:08x}", FIRST + row / 2, row % 2, BELOW[column / 6], ABOVE[column % 6]);
        }
    }

    #[test]
    fn the_processor_mixes_like_the_shader() {
        compare::<1>();
        compare::<5>();
        compare::<9>();
        compare::<13>();
        compare::<17>();
    }

    #[test]
    fn a_picture_with_too_many_mixed_pixels_is_not_drawn() {
        use super::super::{begin, rect, reset};
        let _guard = crate::desktop::media::tests::exclusive();
        for (mode, side, is_mixed) in [(1, 1400., true), (1, 1500., false), (14, 500., true), (14, 520., false)] {
            reset();
            begin(rect(0., 0., 2000., 2000.), 1.);
            loom_reveal_begin();
            quad(0., 0., side, 0x3366ccff);
            loom_blend(mode, false);
            quad(0., 0., side, 0xe0a040ff);
            assert!(loom_reveal_end(2000., 2000., 0., false, 1., 0., 0., 1., 0., 0.));
            let pictures = super::super::STAGE.with_borrow(|s| s.frame.items.iter().filter(|item| matches!(item.shape, super::Shape::Image(_))).count());
            assert_eq!(pictures == 1, is_mixed, "{mode} {side}");
        }
        reset();
    }

    #[test]
    fn corners_and_gradients_are_mixed_on_the_processor_as_well() {
        let (shader, processor) = (shot("shapes", 320., || on_the_screen(shapes)), shot("shapes", 320., || in_a_picture(shapes)));
        let far = shader.pixels().zip(processor.pixels()).filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 3)).count();
        assert!(far < 200, "{far} pixels, the furthest {:?}", furthest(&shader, &processor));
    }

    #[test]
    fn combine_fast_paths_match_general_formula() {
        use super::{IntSize, Layer, Pixmap, combine};
        let levels = [0u8, 1, 64, 127, 128, 191, 254, 255];
        let mut drawn_bytes = Vec::new();
        let mut first_bytes = Vec::new();
        let mut second_bytes = Vec::new();
        for &a in &levels {
            for &b in &levels {
                drawn_bytes.extend_from_slice(&[a / 2, a / 3, a, a]);
                first_bytes.extend_from_slice(&[b / 3, b / 2, b, b]);
                second_bytes.extend_from_slice(&[b, b / 4, b / 2, b]);
            }
        }
        let side = levels.len() as u32;
        let first = Pixmap::from_vec(first_bytes, IntSize::from_wh(side, side).unwrap()).unwrap();
        let second = Pixmap::from_vec(second_bytes, IntSize::from_wh(side, side).unwrap()).unwrap();
        for (index, layer) in [Layer::Mask, Layer::Over(1.), Layer::Over(0.5), Layer::Cross(0.25), Layer::Erase, Layer::Outside, Layer::Keep { clears: false }].into_iter().enumerate() {
            let mut fast = Pixmap::from_vec(drawn_bytes.clone(), IntSize::from_wh(side, side).unwrap()).unwrap();
            combine(&mut fast, layer, &[first.clone(), second.clone()]);
            let mut reference = drawn_bytes.clone();
            for ((d, f), s) in reference.as_chunks_mut::<4>().0.iter_mut().zip(first.data().as_chunks::<4>().0).zip(second.data().as_chunks::<4>().0) {
                let alpha = f32::from(d[3]) / 255.;
                *d = [0, 1, 2, 3].map(|i| {
                    let v = match layer {
                        Layer::Keep { .. } | Layer::Mix(..) | Layer::Blur(_) => f32::from(d[i]),
                        Layer::Mask => f32::from(f[i]) * (1. - alpha) + f32::from(s[i]) * alpha,
                        Layer::Over(opacity) => f32::from(d[i]) * opacity + f32::from(f[i]) * (1. - alpha * opacity),
                        Layer::Cross(progress) => {
                            let top = |v: u8, s: u8| f32::from(s) * (1. - progress) + f32::from(v) * progress;
                            top(d[i], s[i]) + f32::from(f[i]) * (1. - top(d[3], s[3]) / 255.)
                        }
                        Layer::Erase => f32::from(f[i]) * (1. - alpha),
                        Layer::Outside => f32::from(d[i]) * (1. - f32::from(f[3]) / 255.),
                    };
                    (v + 0.5) as u8
                });
            }
            assert_eq!(fast.data(), reference.as_slice(), "layer {index}");
        }
    }

    #[test]
    fn alpha_shadow_cache_absorbs_ulp_drift_and_matches_rgba_shadow() {
        use super::{Hsla, Pixmap, Sources, Transform, rgba, stamp, stamp_alpha};
        let mut sources = Sources::default();
        let color = Hsla::from(rgba(0x00000040));
        let mut a = Pixmap::new(160, 120).unwrap();
        let mut b = Pixmap::new(160, 120).unwrap();
        a.fill(tiny_skia::Color::WHITE);
        b.fill(tiny_skia::Color::WHITE);
        let place = [11., 11., 149., 109.];
        assert!(sources.alpha_shadow([120., 80.0000], [12., 12., 12., 4.], 3., color, 1., |sh| {
            stamp_alpha(&mut a, sh, place, place, Transform::identity(), None, &[]);
        }));
        assert_eq!(sources.alpha_shadows.len(), 1);
        let mut c = Pixmap::new(160, 120).unwrap();
        c.fill(tiny_skia::Color::WHITE);
        let cells = [[10, 10, 45, 50], [110, 60, 155, 115]];
        assert!(sources.alpha_shadow([120., 80.0001], [12., 12., 12., 4.], 3., color, 1., |sh| {
            stamp_alpha(&mut c, sh, place, place, Transform::identity(), None, &cells);
        }));
        assert_eq!(sources.alpha_shadows.len(), 1);
        for [l, t, r, bot] in cells {
            for y in t..bot {
                for x in l..r {
                    let idx = (y as usize * 160 + x as usize) * 4;
                    assert_eq!(&c.data()[idx..idx + 4], &a.data()[idx..idx + 4]);
                }
            }
        }
        assert!(sources.shadow([120., 80.0000], [12., 12., 12., 4.], 3., color, 1., |sh| {
            stamp(&mut b, sh, place, place, [0.; 4], 1., Transform::identity(), None, &[]);
        }));
        let max_diff = a.data().iter().zip(b.data()).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
        assert!(max_diff <= 1, "max_diff={max_diff}");
    }
}

#[cfg(all(test, feature = "capture"))]
mod softening {
    use super::{Layer, Shape, loom_blur_begin, loom_blur_end};
    use super::super::{STAGE, loom_clip_pop, loom_clip_push};
    use crate::desktop::blend::capture::{near, quad, shot};

    fn blurred(sigma: f32, content: fn()) {
        STAGE.with_borrow_mut(|s| s.layers.softened = [Vec::new(), vec![(0, true)]]);
        loom_blur_begin();
        content();
        assert!(loom_blur_end(sigma));
        assert!(STAGE.with_borrow(|s| s.frame.items.iter().any(|item| matches!(item.shape, Shape::Group(Layer::Blur(_), _)))));
    }

    fn below(x: f32) -> f32 {
        let steps = 400;
        let bell = |t: f32| (-t * t / 2.).exp() / (2. * std::f32::consts::PI).sqrt();
        0.5 + (0..steps).map(|i| bell(x * (i as f32 + 0.5) / steps as f32) * x / steps as f32).sum::<f32>()
    }

    fn compare(name: &str, sigma: f32, [left, top, right, bottom]: [f32; 4], shown: [f32; 4], draw: fn()) {
        let picture = shot(name, 120., draw);
        let share = |low: f32, high: f32| (0..240).map(|i| (i as f32 + 0.5) / 2.).map(|at| below((high - at) / sigma) - below((low - at) / sigma)).collect::<Vec<_>>();
        let (across, down) = (share(left, right), share(top, bottom));
        let mut most = 0.;
        for (x, y, pixel) in picture.enumerate_pixels() {
            let at = [x, y].map(|v| (v as f32 + 0.5) / 2.);
            let is_shown = at[0] > shown[0] && at[1] > shown[1] && at[0] < shown[2] && at[1] < shown[3];
            let expected = if is_shown { 255. * (1. - across[x as usize] * down[y as usize]) } else { 255. };
            most = f32::max(most, (f32::from(pixel.0[1]) - expected).abs());
        }
        assert!(most < 4., "{name}: {most}");
    }

    const WINDOW: [f32; 4] = [0., 0., 120., 120.];

    #[test]
    fn the_graphics_card_blurs_by_the_bell_curve() {
        compare("soft-small", 1.5, [40., 30., 80., 90.], WINDOW, || {
            quad(0., 0., 120., 0xffffffff);
            blurred(1.5, || [30., 50.].into_iter().for_each(|y| quad(40., y, 40., 0xff0000ff)));
        });
        compare("soft-middle", 5., [40., 40., 80., 80.], WINDOW, || {
            quad(0., 0., 120., 0xffffffff);
            blurred(5., || quad(40., 40., 40., 0xff0000ff));
        });
        compare("soft-large", 14., [40., 40., 80., 80.], WINDOW, || {
            quad(0., 0., 120., 0xffffffff);
            blurred(14., || quad(40., 40., 40., 0xff0000ff));
        });
    }

    #[test]
    fn a_blur_ends_at_the_window_and_at_the_clip() {
        compare("soft-window", 8., WINDOW, WINDOW, || {
            quad(0., 0., 120., 0xffffffff);
            blurred(8., || quad(-10., -10., 140., 0xff0000ff));
        });
        compare("soft-clip", 5., [40., 40., 70., 80.], [30., 35., 70., 100.], || {
            quad(0., 0., 120., 0xffffffff);
            loom_clip_push(30., 35., 40., 65.);
            blurred(5., || quad(40., 40., 40., 0xff0000ff));
            loom_clip_pop();
        });
    }

    #[test]
    fn a_blurred_view_lies_between_what_is_below_and_above() {
        let picture = shot("soft-between", 120., || {
            quad(0., 0., 120., 0x204060ff);
            blurred(3., || {
                quad(20., 20., 60., 0xff0000ff);
                blurred_inside();
            });
            quad(50., 50., 10., 0x00ff00ff);
        });
        for (x, y, color) in [(5., 5., 0x204060), (40., 40., 0xff0000), (55., 55., 0x00ff00), (110., 60., 0x204060)] {
            near(&picture, x, y, color, 1).unwrap();
        }
    }

    fn blurred_inside() {
        loom_blur_begin();
        quad(90., 90., 8., 0xffff00ff);
        assert!(loom_blur_end(2.));
    }
}

#[cfg(test)]
mod level {
    use super::*;

    type Quad = (Bounds<Pixels>, Bounds<Pixels>, Corners<Pixels>, Ink, f32);

    fn group(bounds: Bounds<Pixels>, quads: &[&Quad]) -> Group {
        let mut group = Group { fit_pixels: false, is_sharp: true, lacks_steps: false, is_partial: false, start: None, parts: Vec::new(), areas: Vec::new(), bounds: Bounds::default() };
        for (clip, quad, radii, ink, border) in quads.iter().copied() {
            group.add(*clip, *quad, Part::Quad(*quad, *radii, ink.clone(), *border, rgba(0xff0000ff).into()));
        }
        group.bounds = bounds;
        group
    }

    fn shine(angle: f32) -> Ink {
        let color: Hsla = rgba(0x748391ff).into();
        Ink::Gradient(angle, vec![(0., color.opacity(0.)), (0.5, color.opacity(0.35)), (1., color.opacity(0.))])
    }

    fn drawn_both_ways(group: &Group, scale: f32) -> (Option<[u32; 2]>, bool) {
        let size = group.size(scale);
        let draw = |cells: &[[i32; 4]]| group.draw_within(cells, size, scale, &[], &mut Sources::default(), &mut Glyphs::default(), true).unwrap();
        (group.level_rows(size, scale), draw(&[]).data() == draw(&[[0, 0, size[0] as i32, size[1] as i32]]).data())
    }

    #[test]
    fn a_group_that_is_the_same_in_every_row_is_drawn_from_one_row() {
        let square = rect(20., 90., 190., 190.);
        let around = rect(19., 89., 192., 192.);
        let none = Corners::default();
        let base = (square, square, none, Ink::Solid(rgba(0x74839133).into()), 0.);
        let lit = (rect(61., 90., 120., 190.), square, none, shine(90.), 0.);
        for scale in [1., 1.25, 1.5, 2.] {
            let (rows, same) = drawn_both_ways(&group(around, &[&base, &lit]), scale);
            assert_eq!(rows.is_some(), scale == 1. || scale == 2.);
            assert!(same, "at scale {scale}");
        }
        let rounded = (square, square, Corners::all(px(8.)), Ink::Solid(rgba(0xff0000ff).into()), 0.);
        let bordered = (square, square, none, Ink::Solid(rgba(0xff0000ff).into()), 1.);
        let slanted = (square, square, none, shine(89.99), 0.);
        let cut = (rect(20., 90., 190., 100.), square, none, Ink::Solid(rgba(0xff0000ff).into()), 0.);
        for other in [rounded, bordered, slanted, cut] {
            let (rows, same) = drawn_both_ways(&group(around, &[&base, &other]), 1.);
            assert_eq!(rows, None);
            assert!(same);
        }
        let past_the_bounds = (around, around, none, shine(90.), 0.);
        let (rows, same) = drawn_both_ways(&group(rect(19., 89., 192., 190.), &[&past_the_bounds]), 1.);
        assert_eq!(rows, Some([0, 190]));
        assert!(same);
        let mut offset = group(rect(19., 89., 192., 190.), &[&past_the_bounds]);
        offset.start = Some([2, 2]);
        let (rows, same) = drawn_both_ways(&offset, 1.);
        assert_eq!(rows, None);
        assert!(same);
    }
}
