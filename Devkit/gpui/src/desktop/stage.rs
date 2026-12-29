#[cfg(feature = "desktop")]
#[path = "../../../../rust/render/gpui.rs"]
pub mod runtime_render;
mod arc;
mod conic;
pub(super) mod cycle;
mod damage;
mod hidden;
mod layer;
mod drawing;
mod part;
mod replay;
pub(super) mod soft;

pub use {cycle::Steps, damage::SHOWS_DAMAGE};
#[cfg(all(feature = "capture", feature = "desktop"))]
pub(crate) use part::{blink_count, blink_tick, scene_count, scene_tick};
#[cfg(all(test, feature = "capture"))]
pub use {cycle::loom_path_cycle, part::{loom_part_begin, loom_part_end}, layer::{loom_fade_begin, loom_fade_end, loom_mix_end, loom_round_begin, loom_round_end}, soft::{loom_blur_begin, loom_blur_end}};

use super::{
    backdrop::Backdrop,
    blend::{Blend, MAX_STOPS, Pattern, soft::Painted},
    glass::{Glass, loom_glass_supported},
    group::{self, Group},
    media, pointer, shader, text,
    turn::Turned,
    window::{loom_host_redraw, loom_host_wake, staged_at},
};
use gpui::{
    Background, BorderStyle, Bounds, BoxShadow, ContentMask, CornerCurve, Corners, Edges, FillOptions,
    FillRule, Hsla, LineCap, LineJoin, Path, PathBuilder, PathStyle, Pixels, Point, RenderImage, Rgba, StrokeOptions, Window,
    fill, linear_color_stop, linear_gradient, point, px, quad, rgba, size,
};
use safer_ffi::prelude::*;
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    mem::take,
    ops::Range,
    rc::Rc,
    sync::Arc,
};
use text::finite;

const MAX_ITEMS: usize = 200_000;
const PATH_CACHE_SETS: usize = 128;
const PIXEL_TOLERANCE: f32 = 1. / 1024.;
/// The tolerance of gpui's `round_to_device_pixel`; `Canvas.tolerance` in LoomDesktop has to stay the same number.
pub(super) const GPUI_TOLERANCE: f32 = 1. / 256.;
const PATH_CACHE_STEPS: usize = 12;
const MAX_STEPS: usize = 1 << 20;
const MITER_LIMIT: f32 = 10.;
const STROKE_REACH: f32 = 4.;
const SPARE_ITEM_BUFFERS: usize = 2;
const SHRINK_ITEM_BYTES: usize = 16 * 1024;
const SHRINK_LOW_FRAMES: u8 = 64;
const MIN_SHRUNK_ITEMS: usize = 64;
const MAX_RETAINED_STOPS: usize = 64;
const SHRUNK_STOPS: usize = 8;

type Stop = (f32, Hsla);

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct LoomSpeck {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
}

impl LoomSpeck {
    fn bounds(&self) -> Bounds<Pixels> {
        rect(self.x, self.y, self.w, self.h)
    }
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomPathPlace {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl LoomPathPlace {
    fn at(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        [self.a * x + self.c * y + self.tx, self.b * x + self.d * y + self.ty].map(|v| finite(v as f32))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Solid(Hsla),
    FadeSheet { color: Hsla, children: u32 },
    Gradient { angle: f32, start: u32, len: u16 },
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Cubic([f32; 6]),
    Close,
}

#[derive(PartialEq)]
enum Shape {
    Masked(Box<Shape>, std::sync::Arc<[Bounds<Pixels>]>),
    Quad(Bounds<Pixels>, Corners<Pixels>, Fill, Edges<Pixels>, Hsla),
    Specks(Vec<LoomSpeck>),
    Shadow(Bounds<Pixels>, Corners<Pixels>, BoxShadow),
    Path(Outline, Fill),
    Text(u32, u32, f32, f32, f32, bool, f32, Option<Hsla>),
    Image(media::Draw),
    Glass(Glass),
    Blend(Blend, Bounds<Pixels>, Corners<Pixels>, Fill),
    Pattern(Box<Pattern>),
    Backdrop(Box<Backdrop>),
    Turned(Rc<Turned>),
    Group(Group, Bounds<Pixels>),
}

#[derive(Clone)]
struct Outline {
    contours: Rc<Contours>,
    bounds: Bounds<Pixels>,
    area: Bounds<Pixels>,
    key: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum PathStyleKey {
    Fill(bool),
    Stroke { width: u32, cap: u32, join: u32, miter: u32 },
}

impl PathStyleKey {
    fn builder(self, path: PathBuilder) -> PathBuilder {
        path.with_style(match self {
            Self::Fill(even_odd) => PathStyle::Fill(FillOptions { fill_rule: if even_odd { FillRule::EvenOdd } else { FillRule::NonZero } }),
            Self::Stroke { width, cap, join, miter } => PathStyle::Stroke(StrokeOptions {
                line_width: f32::from_bits(width),
                line_cap: [LineCap::Butt, LineCap::Round, LineCap::Square][cap.min(2) as usize],
                line_join: [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel][join.min(2) as usize],
                miter_limit: f32::from_bits(miter),
            }),
        })
    }
}

struct Contours {
    style: PathStyleKey,
    steps: Vec<Step>,
    dash: Vec<f32>,
    path: OnceCell<Option<Path>>,
    soft_path: OnceCell<Option<tiny_skia::Path>>,
}

impl Contours {
    fn new(style: PathStyleKey, steps: &[Step], dash: &[f32]) -> Rc<Self> {
        Rc::new(Self { style, steps: steps.to_vec(), dash: dash.to_vec(), path: OnceCell::new(), soft_path: OnceCell::new() })
    }

    fn path(&self) -> Option<&Path> {
        self.path.get_or_init(|| {
            let path = self.style.builder(roomy(&self.steps));
            let dash: Vec<_> = self.dash.iter().copied().map(px).collect();
            contours(&self.steps, if dash.is_empty() { path } else { path.dash_array(&dash) })
        }).as_ref()
    }
}

#[derive(Default)]
pub struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

type LongPaths = HashMap<u64, CachedPath, BuildHasherDefault<KeyHasher>>;

struct CachedPath {
    outline: Outline,
    cut: Option<Rc<Contours>>,
    stays: bool,
    whole: bool,
}

impl CachedPath {
    fn new(outline: &Outline) -> Self {
        Self { outline: outline.clone(), cut: None, stays: false, whole: false }
    }

    fn shown(&mut self, clip: Option<&Bounds<Pixels>>) -> Outline {
        let outline = &self.outline;
        if clip.is_none_or(|clip| outline.bounds.is_contained_within(clip)) {
            self.whole = true;
            return outline.clone();
        }
        if !self.stays || !self.whole {
            return outline.clone();
        }
        let whole = &outline.contours;
        let cut = self.cut.get_or_insert_with(|| Contours::new(whole.style, &whole.steps, &whole.dash));
        Outline { contours: Rc::clone(cut), ..outline.clone() }
    }

    fn outlines(&self, key: u64, style: PathStyleKey, steps: &[Step]) -> bool {
        self.outline.key == key && self.outline.contours.style == style && self.outline.contours.steps == steps
    }
}

impl Outline {
    fn paint(&self, fill: &Fill, stops: &[Stop], window: &mut Window) {
        let Some(path) = self.contours.path() else { return };
        fill.paint(stops, window, self.bounds, self.area, None, |window, background, _| {
            window.paint_path(path.clone(), background);
        });
    }
}

impl PartialEq for Outline {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

#[derive(PartialEq)]
struct Item {
    clip: Bounds<Pixels>,
    shape: Shape,
    curve: CornerCurve,
}

#[derive(Default)]
struct Frame {
    #[cfg(feature = "desktop")]
    page_text: Vec<Rc<text::batch::Retained>>,
    snapshot: u32,
    viewport: Bounds<Pixels>,
    items: Vec<Item>,
    stops: Vec<Stop>,
    colors: Vec<u32>,
    cycles: Vec<cycle::Cycling>,
    arcs: Vec<arc::Arc>,
    places: Vec<Bounds<Pixels>>,
    hidden: usize,
    specks: usize,
}

impl Frame {
    fn clear(&mut self) {
        #[cfg(feature = "desktop")]
        self.page_text.clear();
        self.snapshot = 0;
        self.items.clear();
        self.stops.clear();
        self.colors.clear();
        self.cycles.clear();
        self.arcs.clear();
        self.places.clear();
        self.hidden = 0;
        self.specks = 0;
    }
}

struct OpenGroup {
    bounds: Bounds<Pixels>,
    kept: usize,
    start: usize,
}

#[derive(Default)]
struct StepCaches {
    conics: conic::Cache,
    drawings: drawing::Drawings,
    layers: soft::Layers,
    long_paths: LongPaths,
    earlier_long_paths: LongPaths,
}

#[derive(Default)]
pub struct Stage {
    of_steps: StepCaches,
    conics: conic::Cache,
    drawings: drawing::Drawings,
    layers: soft::Layers,
    scale: f32,
    frame: Frame,
    spares: Vec<Frame>,
    speck_pool: Vec<Vec<LoomSpeck>>,
    oversized_cap: usize,
    low_frames: u8,
    clips: Vec<Bounds<Pixels>>,
    stops: Vec<Stop>,
    angle: f32,
    #[cfg(feature = "desktop")]
    trimmed: loom_render::stroke::Stroke,
    steps: Vec<Step>,
    dash: Vec<f32>,
    miter: f32,
    paths: Vec<[Option<CachedPath>; 2]>,
    long_paths: LongPaths,
    earlier_long_paths: LongPaths,
    kept: u64,
    name: Option<u64>,
    cursor: u32,
    blend: Option<Blend>,
    cycle: Option<cycle::Cycle>,
    arc: Option<arc::Pending>,
    curve: CornerCurve,
    groups: Vec<OpenGroup>,
    parts: part::Parts,
    layering: layer::Open,
    text_scales: [Vec<f32>; 2],
    is_single: bool,
    is_painting: bool,
    replay: replay::Replay,
    lingering: Vec<Arc<RenderImage>>,
}

#[derive(Clone, Default)]
pub struct Scene {
    frame: Option<Rc<Frame>>,
    cursor: u32,
    time: f64,
    parts: Vec<part::Part>,
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        self.cursor == other.cursor && self.looks_like(other)
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let Some(rc) = self.frame.take() else { return };
        let Ok(frame) = Rc::try_unwrap(rc) else { return };
        if frame.items.capacity() == 0 && frame.stops.capacity() == 0 {
            return;
        }
        let mut frame = Some(frame);
        let _ = STAGE.try_with(|stage| {
            if let Ok(mut s) = stage.try_borrow_mut()
                && let Some(frame) = frame.take()
            {
                s.recycle(frame);
            }
        });
    }
}

thread_local! {
    static STAGE: RefCell<Stage> = RefCell::default();
}

pub fn swap(kept: &mut Stage) {
    STAGE.with_borrow_mut(|s| std::mem::swap(s, kept));
}

pub fn retire(kept: &mut Stage) {
    let mut retired = take(&mut kept.lingering);
    kept.sweep_caches(&mut retired);
    stage(|s| s.lingering.append(&mut retired));
}

fn oversized_items(capacity: usize) -> bool {
    capacity * size_of::<Item>() > SHRINK_ITEM_BYTES
}

fn oversized_stops(capacity: usize) -> bool {
    capacity * size_of::<Stop>() > SHRINK_ITEM_BYTES
}

impl Stage {
    fn start(&mut self, clip: Bounds<Pixels>) {
        self.clips.clear();
        self.clips.push(clip);
        self.stops.clear();
        self.angle = 0.;
        self.steps.clear();
        self.dash.clear();
        self.blend = None;
        (self.cycle, self.arc) = (None, None);
        self.curve = CornerCurve::Circular;
    }
}

pub fn begin(viewport: Bounds<Pixels>, scale: f32) {
    shader::begin();
    STAGE.with_borrow_mut(|s| {
        s.is_painting = true;
        s.scale = scale;
        s.layers.begin();
        let mut items = take(&mut s.frame.items);
        s.drain_specks(&mut items);
        s.frame.items = items;
        s.frame.clear();
        if s.frame.items.capacity() == 0
            && let Some(best) = s
                .spares
                .iter()
                .enumerate()
                .max_by_key(|(_, spare)| spare.items.capacity())
                .map(|(index, _)| index)
        {
            s.frame = s.spares.swap_remove(best);
        }
        s.frame.viewport = viewport;
        s.start(viewport);
        s.cursor = 0;
        s.groups.clear();
        s.parts.begin();
        s.layering.clear();
        s.text_scales.swap(0, 1);
        s.text_scales[0].clear();
        s.replay.begin();
    });
}

pub fn scale() -> f32 {
    stage(|s| s.scale)
}

pub fn expect_single_frame() {
    stage(|s| s.is_single = true);
}

pub fn end() -> Scene {
    let (scene, moves, next) = STAGE.with_borrow_mut(|s| {
        (s.is_single, s.is_painting) = (false, false);
        let parts = s.end_parts();
        s.frame.hidden = s.frame.covered_prefix(&parts, s.scale);
        let next = s.end_cycles();
        s.end_arcs();
        let cap = s.frame.items.capacity();
        let used = s.frame.items.len();
        let stops_used = s.frame.stops.len();
        let local_peak = s.spares.iter().map(|f| f.items.capacity()).fold(cap, usize::max);
        if oversized_items(local_peak) {
            s.oversized_cap = s.oversized_cap.max(local_peak);
        }
        if oversized_items(s.oversized_cap) {
            if used <= s.oversized_cap / 4 {
                s.low_frames = s.low_frames.saturating_add(1);
                if s.low_frames >= SHRINK_LOW_FRAMES {
                    if oversized_items(cap) {
                        s.frame.items.shrink_to(used.max(MIN_SHRUNK_ITEMS));
                    }
                    if oversized_stops(s.frame.stops.capacity()) && stops_used <= s.frame.stops.capacity() / 4 {
                        s.frame.stops.shrink_to(stops_used.max(MIN_SHRUNK_ITEMS));
                    }
                    for spare in &mut s.spares {
                        if oversized_items(spare.items.capacity()) {
                            spare.items.shrink_to(MIN_SHRUNK_ITEMS);
                        }
                        if oversized_stops(spare.stops.capacity()) {
                            spare.stops.shrink_to(MIN_SHRUNK_ITEMS);
                        }
                    }
                    let clear_after = SHRINK_LOW_FRAMES + SPARE_ITEM_BUFFERS as u8;
                    if s.low_frames >= clear_after
                        && !oversized_items(s.frame.items.capacity())
                        && !s.spares.iter().any(|spare| oversized_items(spare.items.capacity()))
                    {
                        s.oversized_cap = 0;
                        s.low_frames = 0;
                        s.speck_pool.clear();
                    }
                }
            } else {
                s.low_frames = 0;
            }
        }
        s.frame.measure(s.frame.viewport, s.scale);
        let frame = (!s.frame.items.is_empty()).then(|| Rc::new(take(&mut s.frame)));
        s.layers.forget(0);
        if let Some(old) = s.replay.keep(frame.clone()).and_then(|old| Rc::try_unwrap(old).ok()) {
            s.recycle(old);
        }
        (Scene { frame, cursor: pointer::show(s.cursor), time: staged_at(), parts }, s.layers.asks_again(), next)
    });
    if moves {
        loom_host_redraw();
    }
    if let Some(next) = next {
        loom_host_wake((next - scene.time).max(0.001));
    }
    scene
}

pub fn reset() {
    group::reset();
    STAGE.with_borrow_mut(|s| *s = Stage::default());
}

pub fn sweep(cx: &mut gpui::App, window: &mut Window) {
    stage(|s| {
        let mut retired = take(&mut s.lingering);
        s.sweep_caches(&mut retired);
        s.swap_caches();
        s.sweep_caches(&mut retired);
        s.swap_caches();
        text::sweep(|data| retired.push(data));
        s.drop_pictures(retired, cx, window);
    });
}

pub fn turn_parts(scene: &Scene, time: f64, cx: &mut gpui::App, window: &mut Window) -> Option<Scene> {
    stage(|s| {
        s.swap_caches();
        s.layers.begin_step(&mut s.of_steps.layers);
    });
    let next = scene.step(time);
    stage(|s| {
        let mut retired = take(&mut s.lingering);
        s.sweep_caches(&mut retired);
        s.layers.end_step(&mut s.of_steps.layers);
        s.swap_caches();
        s.drop_pictures(retired, cx, window);
    });
    next
}

impl Scene {
    pub fn looks_like(&self, other: &Self) -> bool {
        self.cycles_alike(other)
            && self.parts_alike(other)
            && match (&self.frame, &other.frame) {
                (Some(a), Some(b)) if Rc::ptr_eq(a, b) => true,
                _ => self.items_alike(other) && self.stops() == other.stops(),
            }
    }

    pub(super) fn cursor_differs(&self, other: &Self) -> bool {
        self.cursor != other.cursor
    }

    fn items(&self) -> &[Item] {
        self.frame.as_deref().map_or(&[], |f| f.items.as_slice())
    }

    fn stops(&self) -> &[Stop] {
        self.frame.as_deref().map_or(&[], |f| f.stops.as_slice())
    }

    pub fn len(&self) -> u32 {
        self.items().len() as u32
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(finite(x)), px(finite(y))), size(px(finite(w).max(0.)), px(finite(h).max(0.))))
}

pub fn corners(a: f32, b: f32, c: f32, d: f32) -> Corners<Pixels> {
    let r = |v| px(finite(v).max(0.));
    Corners { top_left: r(a), top_right: r(b), bottom_right: r(c), bottom_left: r(d) }
}

impl Stage {
    fn visible_clip(&mut self, bounds: Option<Bounds<Pixels>>) -> Option<Bounds<Pixels>> {
        let clip = self.clips.last().filter(|_| self.frame.items.len() < MAX_ITEMS);
        let visible = clip.filter(|clip| !clip.is_empty() && bounds.is_none_or(|b| b.intersects(clip)));
        if visible.is_none() {
            self.replay.cull(clip);
        }
        visible.copied()
    }

    fn blend(&mut self, blend: Blend, bounds: Bounds<Pixels>, radii: Corners<Pixels>, fill: Fill, clip: Bounds<Pixels>, curve: CornerCurve) -> bool {
        if loom_glass_supported() || self.layers.is_open() {
            self.frame.items.push(Item { clip, shape: Shape::Blend(blend, bounds, radii, fill), curve });
            return true;
        }
        let bounds = keep_thin(bounds, self.scale);
        let color = |color: Hsla| {
            let Rgba { r, g, b, a } = color.into();
            [r, g, b, a]
        };
        let (angle, stops) = match fill {
            Fill::Solid(solid) | Fill::FadeSheet { color: solid, .. } => (0., vec![(0., color(solid))]),
            Fill::Gradient { angle, start, len } => (angle, self.frame.stops[start as usize..][..usize::from(len)].iter().map(|stop| (stop.0, color(stop.1))).collect()),
        };
        self.layers.mix(self.frame.items.len());
        soft::paint_below(self, &Painted { blend, bounds, radii: radii.clamp_radii_for_quad_size(bounds.size), angle, stops })
    }

    fn fades_part_by_part(&self) -> bool {
        loom_glass_supported() || !self.layering.fades.is_empty()
    }

    fn keeps_groups(&self) -> bool {
        loom_glass_supported() || self.layers.is_in_panel()
    }

    fn draws_in_software(&self) -> bool {
        !loom_glass_supported() && self.depth() > 0
    }

    fn keeps_steps(&self, area: &Bounds<Pixels>) -> bool {
        self.draws_in_software() || !loom_glass_supported() && self.is_single || self.layers.reads(area)
    }

    fn zooms(&mut self, scale: f32) -> bool {
        if scale == 1. || !self.is_painting {
            return false;
        }
        let [now, before] = &mut self.text_scales;
        now.push(scale);
        let zooms = !self.is_single && before.get(now.len() - 1) != Some(&scale);
        if zooms && !loom_glass_supported() && self.is_layered() {
            self.replay.lose();
        }
        zooms
    }

    fn push(&mut self, bounds: Option<Bounds<Pixels>>, shape: Shape) {
        let curve = take(&mut self.curve);
        let Some(clip) = self.visible_clip(bounds) else { return };
        self.frame.items.push(Item { clip, shape, curve });
    }

    fn long_path(&mut self, key: u64) -> Option<&mut CachedPath> {
        if let Some(cached) = self.earlier_long_paths.remove(&key) {
            self.long_paths.insert(key, CachedPath { stays: true, ..cached });
        }
        self.long_paths.get_mut(&key)
    }

    fn swap_caches(&mut self) {
        let steps = &mut self.of_steps;
        std::mem::swap(&mut self.conics, &mut steps.conics);
        std::mem::swap(&mut self.drawings, &mut steps.drawings);
        std::mem::swap(&mut self.layers, &mut steps.layers);
        std::mem::swap(&mut self.long_paths, &mut steps.long_paths);
        std::mem::swap(&mut self.earlier_long_paths, &mut steps.earlier_long_paths);
    }

    fn sweep_caches(&mut self, retired: &mut Vec<Arc<RenderImage>>) {
        self.sweep_pictures(|data| retired.push(data));
        self.sweep_long_paths();
    }

    fn drop_pictures(&mut self, retired: Vec<Arc<RenderImage>>, cx: &mut gpui::App, window: &mut Window) {
        for data in retired {
            if Arc::strong_count(&data) > 1 {
                self.lingering.push(data);
            } else {
                cx.drop_image(data, Some(window));
            }
        }
    }

    fn sweep_long_paths(&mut self) {
        self.earlier_long_paths.clear();
        std::mem::swap(&mut self.long_paths, &mut self.earlier_long_paths);
    }

    fn drain_specks(&mut self, items: &mut Vec<Item>) {
        for item in items.drain(..) {
            if let Shape::Specks(mut buf) = item.shape
                && self.speck_pool.len() < 128
                && buf.capacity() <= 8192
            {
                buf.clear();
                self.speck_pool.push(buf);
            }
        }
    }

    fn take_specks(&mut self) -> Vec<LoomSpeck> {
        self.speck_pool.pop().unwrap_or_default()
    }

    fn return_specks(&mut self, mut buf: Vec<LoomSpeck>) {
        if self.speck_pool.len() < 128 && buf.capacity() > 0 && buf.capacity() <= 8192 {
            buf.clear();
            self.speck_pool.push(buf);
        }
    }

    fn recycle(&mut self, mut frame: Frame) {
        self.drain_specks(&mut frame.items);
        frame.clear();
        if self.low_frames >= SHRINK_LOW_FRAMES {
            if oversized_items(frame.items.capacity()) {
                frame.items.shrink_to(MIN_SHRUNK_ITEMS);
            }
            if oversized_stops(frame.stops.capacity()) {
                frame.stops.shrink_to(MIN_SHRUNK_ITEMS);
            }
        } else if oversized_items(frame.items.capacity()) {
            self.oversized_cap = self.oversized_cap.max(frame.items.capacity());
        }
        if self.frame.items.capacity() == 0 && self.frame.stops.capacity() == 0 {
            self.frame = frame;
            return;
        }
        if self.frame.items.is_empty() && frame.items.capacity() > self.frame.items.capacity() {
            std::mem::swap(&mut self.frame, &mut frame);
        }
        if self.spares.len() < SPARE_ITEM_BUFFERS {
            self.spares.push(frame);
        } else if let Some(smallest) = self.spares.iter_mut().min_by_key(|spare| spare.items.capacity())
            && frame.items.capacity() > smallest.items.capacity()
        {
            *smallest = frame;
        }
    }

    fn clear_stops(&mut self, count: usize) {
        self.stops.clear();
        if self.stops.capacity() > MAX_RETAINED_STOPS && count <= SHRUNK_STOPS {
            self.stops.shrink_to(SHRUNK_STOPS);
        }
    }

    fn fill(&mut self, color: u32) -> Fill {
        let count = self.stops.len();
        let fill = match self.stops.as_slice() {
            [] => Fill::Solid(rgba(color).into()),
            [(_, color)] => Fill::Solid(*color),
            stops => {
                let start = self.frame.stops.len() as u32;
                let len = stops.len() as u16;
                self.frame.stops.extend_from_slice(stops);
                Fill::Gradient { angle: self.angle, start, len }
            }
        };
        self.clear_stops(count);
        fill
    }
}

fn two(angle: f32, a: Stop, b: Stop) -> Background {
    linear_gradient(angle, linear_color_stop(a.1, a.0), linear_color_stop(b.1, b.0))
}

fn each_layer(
    quad: Option<(Bounds<Pixels>, Corners<Pixels>)>,
    angle: f32,
    stops: &[Stop],
    mut f: impl FnMut(Option<Bounds<Pixels>>, Stop, Stop, bool),
) {
    let many = stops.len() > 2;
    let opaque = many && stops.iter().all(|stop| stop.1.a >= 1.);
    let angle_from_x_axis = angle % 360. - 90.;
    let axis_aligned = angle_from_x_axis % 90. == 0.;
    if many
        && let Some((bounds, radii)) = quad
        && (axis_aligned || !opaque || radii != Corners::default())
        && strip(bounds, angle, 0., 1.).is_some()
    {
        let last = stops.len() - 2;
        for (i, pair) in stops.windows(2).enumerate() {
            let from = if i == 0 { 0. } else { pair[0].0 };
            let to = if i == last { 1. } else { pair[1].0 };
            if let Some(mask) = strip(bounds, angle, from, to) {
                f(Some(mask), pair[0], pair[1], true);
            }
        }
        return;
    }
    if opaque {
        let last = stops.len() - 2;
        for (i, pair) in stops.windows(2).enumerate() {
            let from = if i == 0 { pair[0].1 } else { Hsla { a: 0., ..pair[1].1 } };
            f(None, (pair[0].0, from), pair[1], i == last);
        }
        return;
    }
    f(None, stops[0], stops[stops.len() - 1], true);
}

#[cfg(test)]
fn layers(
    quad: Option<(Bounds<Pixels>, Corners<Pixels>)>,
    angle: f32,
    stops: &[Stop],
) -> Vec<(Option<Bounds<Pixels>>, Stop, Stop)> {
    let mut out = Vec::new();
    each_layer(quad, angle, stops, |mask, from, to, _| out.push((mask, from, to)));
    out
}

const QUAD_CELLS: f32 = 1024.;
const PATH_CELLS: f32 = 128.;

fn needs_cells(bounds: Bounds<Pixels>, quad: bool, angle: f32, stops: &[Stop]) -> bool {
    stops.len() > 2 && !(quad && strip(bounds, angle, 0., 1.).is_some()) && stops.iter().any(|stop| stop.1.a < 1.)
}

fn each_cell(
    bounds: Bounds<Pixels>,
    area: Bounds<Pixels>,
    scale: f32,
    angle: f32,
    stops: &[Stop],
    limit: f32,
    mut emit: impl FnMut(Bounds<Pixels>, Stop, Stop),
) {
    if area.is_empty() {
        return;
    }
    let mut stack = [(0., Hsla::default()); 16];
    let mut heap = Vec::new();
    let monotonic: &[Stop] = if stops.len() <= stack.len() {
        let mut reached = f32::NEG_INFINITY;
        for (dst, stop) in stack.iter_mut().zip(stops) {
            reached = reached.max(stop.0);
            *dst = (reached, stop.1);
        }
        &stack[..stops.len()]
    } else {
        let mut reached = f32::NEG_INFINITY;
        heap.extend(stops.iter().map(|stop| {
            reached = reached.max(stop.0);
            (reached, stop.1)
        }));
        &heap
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    let (dx, dy) = (sin, -cos);
    let (width, height) = (f32::from(bounds.size.width) * scale, f32::from(bounds.size.height) * scale);
    let length = (dx * width).abs() + (dy * height).abs();
    if length <= 0. {
        emit(area, monotonic[0], monotonic[1]);
        return;
    }
    let rows = dx.abs() >= dy.abs();
    let (main, cross) = if rows { (dx, dy) } else { (dy, dx) };
    let device = |from: Pixels, to: Pixels| ((f32::from(from) * scale).floor(), (f32::from(to) * scale).ceil());
    let (across, down) = (device(area.left(), area.right()), device(area.top(), area.bottom()));
    let ((left, right), (top, bottom)) = if rows { (across, down) } else { (down, across) };
    let center = bounds.center();
    let (x, y) = (f32::from(center.x) * scale, f32::from(center.y) * scale);
    let (middle, level) = if rows { (x, y) } else { (y, x) };
    let last = monotonic.len() - 2;
    let lit = monotonic.windows(2).filter(|pair| pair[0].1.a > 0. || pair[1].1.a > 0.).count();
    let step = ((bottom - top) * lit as f32 / limit).ceil().max(1.);
    let step = if cross.abs() < 1e-3 { bottom - top } else { step };
    let inv_scale = 1. / scale;
    let inv_main = 1. / main;
    let (start, stop) = if main > 0. { (left, right) } else { (right, left) };
    let mut row = top;
    while row < bottom {
        let end = (row + step).min(bottom);
        let row_offset = cross * ((row + end) * 0.5 - level);
        let edge = |at: f32| {
            let along = (at - 0.5) * length - row_offset;
            (middle + along * inv_main).round().clamp(left, right)
        };
        for (i, pair) in monotonic.windows(2).enumerate() {
            if pair[0].1.a <= 0. && pair[1].1.a <= 0. {
                continue;
            }
            let from = if i == 0 { start } else { edge(pair[0].0) };
            let to = if i == last { stop } else { edge(pair[1].0) };
            let (low, high) = (from.min(to), from.max(to));
            if high > low {
                let cell = |v: f32| px(v * inv_scale);
                let bounds = if rows {
                    Bounds::new(point(cell(low), cell(row)), size(cell(high - low), cell(end - row)))
                } else {
                    Bounds::new(point(cell(row), cell(low)), size(cell(end - row), cell(high - low)))
                };
                emit(bounds, pair[0], pair[1]);
            }
        }
        row = end;
    }
}

#[cfg(test)]
fn cells(bounds: Bounds<Pixels>, area: Bounds<Pixels>, scale: f32, angle: f32, stops: &[Stop], limit: f32) -> Vec<(Bounds<Pixels>, Stop, Stop)> {
    let mut out = Vec::new();
    each_cell(bounds, area, scale, angle, stops, limit, |mask, from, to| out.push((mask, from, to)));
    out
}

impl Fill {
    fn paint(
        &self,
        stops: &[Stop],
        window: &mut Window,
        bounds: Bounds<Pixels>,
        area: Bounds<Pixels>,
        radii: Option<Corners<Pixels>>,
        draw: impl Fn(&mut Window, Background, bool),
    ) {
        match *self {
            Fill::Solid(color) | Fill::FadeSheet { color, .. } => draw(window, color.into(), true),
            Fill::Gradient { angle, start, len } => {
                let slice = &stops[start as usize..start as usize + usize::from(len)];
                if let [a, b] = *slice {
                    draw(window, two(angle, a, b), true);
                    return;
                }
                if needs_cells(bounds, radii.is_some(), angle, slice) {
                    let limit = if radii.is_some() { QUAD_CELLS } else { PATH_CELLS };
                    let area = area.intersect(&window.content_mask().bounds);
                    each_cell(bounds, area, window.scale_factor(), angle, slice, limit, |mask, from, to| {
                        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                            draw(window, two(angle, from, to), false);
                        });
                    });
                    if radii.is_some() {
                        draw(window, rgba(0).into(), true);
                    }
                    return;
                }
                let scale = window.scale_factor();
                each_layer(radii.map(|radii| (bounds, radii)), angle, slice, |mask, from, to, bordered| {
                    let background = two(angle, from, to);
                    match mask.map(|mask| strip_pixels(mask, scale)) {
                        Some(bounds) => window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            draw(window, background, bordered);
                        }),
                        None => draw(window, background, bordered),
                    }
                });
            }
        }
    }
}

fn strip(bounds: Bounds<Pixels>, angle: f32, from: f32, to: f32) -> Option<Bounds<Pixels>> {
    let (from, to) = (from.clamp(0., 1.), to.clamp(0., 1.));
    let (o, s) = (bounds.origin, bounds.size);
    let vertical = |a: f32, b: f32| Bounds::new(point(o.x, o.y + s.height * a), size(s.width, s.height * (b - a)));
    let across = |a: f32, b: f32| Bounds::new(point(o.x + s.width * a, o.y), size(s.width * (b - a), s.height));
    match angle.rem_euclid(360.).round() as i32 % 360 {
        0 => Some(vertical(1. - to, 1. - from)),
        90 => Some(across(from, to)),
        180 => Some(vertical(from, to)),
        270 => Some(across(1. - to, 1. - from)),
        _ => None,
    }
}

fn on_pixels(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let round = |at: Point<Pixels>| at.map(|v| px((f32::from(v) * scale).round() / scale));
    Bounds::from_corners(round(bounds.origin), round(bounds.bottom_right()))
}

fn strip_pixels(strip: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let whole = |edge: Pixels| px(snapped(edge, scale) / scale);
    Bounds::from_corners(strip.origin.map(whole), strip.bottom_right().map(whole))
}

impl Item {
    fn is_outside(&self) -> bool {
        match &self.shape {
            Shape::Quad(bounds, ..) => !bounds.intersects(&self.clip),
            Shape::Image(draw) => !draw.bounds.intersects(&self.clip),
            _ => false,
        }
    }

    fn covers(&self, background: &Item) -> bool {
        let Shape::Quad(base, _, Fill::Solid(_), _, _) = &background.shape else { return false };
        let Shape::Quad(bounds, radii, Fill::Solid(color), edges, _) = &self.shape else { return false };
        color.a == 1. && self.clip == background.clip && bounds == base
            && *radii == Corners::default() && *edges == Edges::default()
    }

    fn covers_viewport(&self, viewport: Bounds<Pixels>, scale: f32) -> bool {
        if viewport.is_empty() || self.clip.left() > viewport.left() || self.clip.top() > viewport.top()
            || self.clip.right() < viewport.right() || self.clip.bottom() < viewport.bottom()
        {
            return false;
        }
        let spans = |b: Bounds<Pixels>| {
            b.left() <= viewport.left() && b.top() <= viewport.top() && b.right() >= viewport.right() && b.bottom() >= viewport.bottom()
        };
        match &self.shape {
            Shape::Quad(bounds, radii, Fill::Solid(color), edges, _) => {
                color.a >= 1. && bounds.size.height + px(2.) >= viewport.size.height && *radii == Corners::default() && *edges == Edges::default() && spans(settled(keep_thin(*bounds, scale), scale))
            }
            Shape::Image(draw) => {
                draw.opacity >= 1. && draw.radii == Corners::default() && media::is_opaque(&draw.data)
                    && spans(settled(draw.bounds, scale).intersect(&settled(draw.image, scale)))
            }
            _ => false,
        }
    }
}

fn visible_tail(all: &[Item], viewport: Bounds<Pixels>, scale: f32) -> &[Item] {
    let mut depth = 0usize;
    for i in (1..all.len()).rev() {
        match &all[i].shape {
            Shape::Backdrop(_) | Shape::Glass(_) => break,
            Shape::Blend(..) if depth == 0 => break,
            Shape::Group(Group::Keep { .. }, _) => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Shape::Group(group @ (Group::Over(_) | Group::Cross(_) | Group::Mask | Group::Blur(_)), _) => depth += group.reads(),
            Shape::Group(Group::Mix(..) | Group::Erase | Group::Outside, _) => {
                if depth == 0 {
                    break;
                }
                depth += 1;
            }
            _ if depth == 0 && all[i].covers_viewport(viewport, scale) => return &all[i..],
            _ => {}
        }
    }
    match all {
        [background, next, ..] if next.covers(background) => &all[1..],
        items => items,
    }
}

#[cfg(test)]
thread_local! {
    static PAINTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub fn painted_items() -> usize {
    PAINTED.get()
}

fn clip_run_end(items: &[Item], start: usize) -> usize {
    let clip = items[start].clip;
    let mut end = start + 1;
    while end < items.len() && items[end].clip == clip {
        end += 1;
    }
    end
}

impl Scene {
    pub fn show_cursor(&self, window: &mut Window) {
        window.set_window_cursor_style(pointer::style(self.cursor));
    }

    pub fn paint(&self, window: &mut Window, cx: &mut gpui::App) {
        self.show_cursor(window);
        group::begin_frame();
        let all = self.items();
        let shown = self.frame.as_deref().map_or(all, |frame| visible_tail(all, frame.viewport, window.scale_factor()));
        self.paint_items(all.len() - shown.len()..all.len(), &mut text::Letters::default(), window, cx);
        self.mark_whole(window);
    }

    fn paint_items(&self, range: Range<usize>, letters: &mut text::Letters, window: &mut Window, cx: &mut gpui::App) {
        let mut start = range.start;
        for (items, shown) in self.parts_in(&range) {
            self.paint_run(start..items.start, letters, window, cx);
            shown.paint_run(0..shown.items().len(), letters, window, cx);
            start = items.end;
        }
        self.paint_run(start..range.end, letters, window, cx);
    }

    fn paint_run(&self, range: Range<usize>, letters: &mut text::Letters, window: &mut Window, cx: &mut gpui::App) {
        let (items, stops) = (&self.items()[..range.end], self.stops());
        let mut turning = self.cycles_in(&range).iter().peekable();
        let mut last_text: Option<(u32, Rc<text::Block>)> = None;
        let mut i = match items {
            [background, next, ..] if range.start == 0 && next.covers(background) => 1,
            _ => range.start,
        };
        while i < range.end {
            let end = clip_run_end(items, i);
            let clip = items[i].clip;
            let run = &items[i..end];
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                for (at, item) in (i..).zip(run).filter(|(_, item)| !item.is_outside()) {
                    #[cfg(test)]
                    PAINTED.set(PAINTED.get() + 1);
                    let turned = turning.next_if(|cycling| cycling.item == at).map(|cycling| cycling.color(self.colors(), self.time));
                    let mut paint = |window: &mut Window| match item.curve {
                        _ if let (Shape::Path(outline, _), Some(color)) = (&item.shape, turned) => outline.paint(&Fill::Solid(color), stops, window),
                        CornerCurve::Circular => item.shape.paint(stops, window, cx, &mut last_text, letters),
                        curve => window.with_corner_curve(curve, |window| item.shape.paint(stops, window, cx, &mut last_text, letters)),
                    };
                    match items.get(at + 1).and_then(|next| item.hidden_by(next, window.scale_factor())) {
                        Some(hidden) => hidden::around(clip, hidden).for_each(|bounds| window.with_content_mask(Some(ContentMask { bounds }), &mut paint)),
                        None => paint(window),
                    }
                }
            });
            i = end;
        }
    }
}

impl Shape {
    fn paint(&self, stops: &[Stop], window: &mut Window, cx: &mut gpui::App, last_text: &mut Option<(u32, Rc<text::Block>)>, letters: &mut text::Letters) {
        match self {
            Shape::Masked(shape, bands) => {
                let clip = window.content_mask().bounds;
                for band in bands.iter().filter(|b| b.intersects(&clip)) {
                    window.with_content_mask(Some(ContentMask { bounds: *band }), |window| shape.paint(stops, window, cx, last_text, letters));
                }
            }
            Shape::Quad(bounds, radii, fill, edges, border) => {
                let bounds = &settled(keep_thin(*bounds, window.scale_factor()), window.scale_factor());
                let radii = radii.clamp_radii_for_quad_size(bounds.size);
                fill.paint(
                    stops,
                    window,
                    *bounds,
                    *bounds,
                    Some(radii),
                    |window, background, bordered| {
                        let edges = if bordered { *edges } else { Edges::default() };
                        window.paint_quad(quad(
                            *bounds,
                            radii,
                            background,
                            edges,
                            *border,
                            BorderStyle::Solid,
                        ));
                    },
                );
            }
            Shape::Specks(specks) => window.paint_layer(|window| {
                let scale = window.scale_factor();
                for speck in specks {
                    window.paint_quad(fill(settled(keep_thin(speck.bounds(), scale), scale), rgba(speck.color)));
                }
            }),
            Shape::Shadow(bounds, radii, shadow) => {
                let radii = radii.clamp_radii_for_quad_size(bounds.size);
                if shadow.inset {
                    window.paint_inset_shadows(settled(*bounds, window.scale_factor()), radii, std::slice::from_ref(shadow));
                } else {
                    window.paint_drop_shadows(*bounds, radii, std::slice::from_ref(shadow));
                }
            }
            Shape::Path(outline, fill) => outline.paint(fill, stops, window),
            Shape::Text(id, line, x, baseline, scale, zooms, opacity, ink) => {
                if last_text.as_ref().is_none_or(|(cached_id, _)| *cached_id != *id) {
                    *last_text = text::block(*id).map(|block| (*id, block));
                }
                if let Some((_, block)) = last_text.as_ref() {
                    block.paint_with(*id, *line as usize, *x, *baseline, *scale, *zooms, *opacity, *ink, letters, window, cx);
                }
            }
            Shape::Image(draw) => draw.paint(window),
            Shape::Glass(glass) => window.paint_backdrop_effect(glass.effect.clone()),
            Shape::Pattern(pattern) => pattern.paint(window),
            Shape::Backdrop(backdrop) => backdrop.paint(window),
            Shape::Turned(turned) => turned.paint(window),
            Shape::Group(group, bounds) => group.paint(*bounds, window),
            Shape::Blend(blend, bounds, radii, fill) => {
                let bounds = keep_thin(*bounds, window.scale_factor());
                let radii = radii.clamp_radii_for_quad_size(bounds.size);
                match *fill {
                    Fill::Solid(color) | Fill::FadeSheet { color, .. } => blend.paint(bounds, radii, 0., &[(0., color)], window),
                    Fill::Gradient { angle, start, len } => {
                        let stops = &stops[start as usize..start as usize + usize::from(len)];
                        blend.paint(bounds, radii, angle, stops, window);
                    }
                }
            }
        }
    }
}

pub fn settled(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let axis = |start: Pixels, length: Pixels| {
        let end = start + length;
        let (from, to) = (settled_edge(start, scale), settled_edge(end, scale));
        if (from, to) == (start, end) { (start, length) } else { (from, to - from) }
    };
    let (x, width) = axis(bounds.origin.x, bounds.size.width);
    let (y, height) = axis(bounds.origin.y, bounds.size.height);
    Bounds::new(point(x, y), size(width, height))
}

pub fn settled_edge(edge: Pixels, scale: f32) -> Pixels {
    let at = f32::from(edge) * scale;
    let tie = at.floor() + 0.5;
    if (at - tie).abs() < PIXEL_TOLERANCE { px((tie - PIXEL_TOLERANCE) / scale) } else { edge }
}

pub fn snapped(edge: Pixels, scale: f32) -> f32 {
    let edge = f32::from(settled_edge(edge, scale)) * scale;
    ((edge.abs() - GPUI_TOLERANCE).abs() - 0.5).ceil().copysign(edge)
}

fn as_painted(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    strip_pixels(keep_thin(bounds, scale), scale)
}

fn keep_thin(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let axis = |start: Pixels, length: Pixels| {
        let thin = (0.49..1.).contains(&(f32::from(length) * scale));
        if !thin || snapped(start, scale) != snapped(start + length, scale) {
            return (start, length);
        }
        (px((f32::from(start) * scale + PIXEL_TOLERANCE).floor() / scale), px(1. / scale))
    };
    let (x, width) = axis(bounds.origin.x, bounds.size.width);
    let (y, height) = axis(bounds.origin.y, bounds.size.height);
    Bounds::new(point(x, y), size(width, height))
}

fn stage<T>(f: impl FnOnce(&mut Stage) -> T) -> T {
    STAGE.with_borrow_mut(f)
}

#[cfg(test)]
pub(super) fn held_pictures() -> Vec<gpui::ImageId> {
    stage(|s| s.layers.held_pictures())
}

#[cfg(test)]
pub(super) fn cached_things() -> [usize; 34] {
    stage(|s| {
        let of_page = [s.conics.len(), s.drawings.len(), s.long_paths.len(), s.earlier_long_paths.len()];
        let (page, steps) = (s.layers.cached_things(), s.of_steps.layers.cached_things());
        let steps_only = [s.of_steps.conics.len(), s.of_steps.drawings.len(), s.of_steps.long_paths.len() + s.of_steps.earlier_long_paths.len(), s.lingering.len()];
        let mut all = of_page.into_iter().chain(page).chain(steps_only).chain(steps);
        std::array::from_fn(|_| all.next().unwrap())
    })
}

#[cfg(test)]
pub(super) fn cached_held_pictures() -> usize {
    stage(|s| s.layers.cached_held_pictures())
}

pub fn forget_glyphs() {
    stage(|s| [&mut s.layers, &mut s.of_steps.layers].map(soft::Layers::forget_glyphs));
}

pub fn pixel_scale() -> Option<f32> {
    stage(|s| (!s.layers.is_open() && !s.layers.is_in_panel()).then_some(s.scale))
}

pub fn image(draw: media::Draw) {
    stage(|s| s.push(Some(draw.bounds), Shape::Image(draw)));
}

pub fn backdrop(backdrop: Backdrop) -> bool {
    stage(|s| {
        if s.fades_part_by_part() {
            s.push(Some(backdrop.bounds), Shape::Backdrop(Box::new(backdrop)));
            return true;
        }
        soft::paint_below(s, &backdrop)
    })
}

pub fn pattern(pattern: Pattern) -> bool {
    stage(|s| {
        if s.fades_part_by_part() {
            s.push(Some(pattern.bounds), Shape::Pattern(Box::new(pattern)));
            return true;
        }
        soft::paint_below(s, &pattern)
    })
}

pub fn glass(glass: Glass) {
    stage(|s| s.push(None, Shape::Glass(glass)));
}

#[ffi_export]
pub fn loom_clip_push(x: f32, y: f32, w: f32, h: f32) {
    stage(|s| {
        let clip = rect(x, y, w, h);
        if let Some(outer) = s.clips.last() {
            s.replay.cut(&clip, outer);
        }
        let clip = s.clips.last().map_or(clip, |c| c.intersect(&clip));
        s.clips.push(clip);
    });
}

#[ffi_export]
pub fn loom_clip_pop() {
    stage(|s| {
        if s.clips.len() > 1 {
            s.clips.pop();
        }
    });
}

#[ffi_export]
pub fn loom_gradient(angle: f32) {
    stage(|s| {
        s.angle = finite(angle);
        s.stops.clear();
    });
}

#[ffi_export]
pub fn loom_gradient_stop(at: f32, color: u32) {
    stage(|s| {
        if s.stops.len() < 256 {
            s.stops.push((finite(at), rgba(color).into()));
        }
    });
}

#[ffi_export]
pub fn loom_blend(mode: u32, linear: bool) {
    stage(|s| s.blend = Blend::new(mode, linear));
}

#[ffi_export]
pub fn loom_smooth_corners(on: bool) {
    stage(|s| s.curve = if on { CornerCurve::Continuous } else { CornerCurve::Circular });
}

#[ffi_export]
pub fn loom_group_begin(x: f32, y: f32, w: f32, h: f32, clears: bool) -> bool {
    stage(|s| {
        let bounds = rect(x, y, w, h);
        let Some(clip) = s.visible_clip(Some(bounds)).filter(|_| s.groups.len() < group::MAX_DEPTH) else { return false };
        s.replay.cut(&bounds, &clip);
        let bounds = bounds.intersect(&clip);
        s.clips.push(bounds);
        s.groups.push(OpenGroup { bounds, kept: 1, start: s.frame.items.len() });
        s.frame.items.push(Item { clip: bounds, shape: Shape::Group(Group::Keep { clears }, bounds), curve: CornerCurve::Circular });
        true
    })
}

#[ffi_export]
pub fn loom_group_next() {
    stage(|s| {
        let Some(open) = s.groups.last_mut() else { return };
        open.kept += 1;
        let bounds = open.bounds;
        s.frame.items.push(Item { clip: bounds, shape: Shape::Group(Group::Keep { clears: true }, bounds), curve: CornerCurve::Circular });
    });
}

#[ffi_export]
pub fn loom_group_end(kind: u32, opacity: f32) -> bool {
    stage(|s| {
        let Some(group) = Group::finish(kind, finite(opacity).clamp(0., 1.)) else { return false };
        let Some(open) = s.groups.last_mut().filter(|open| open.kept >= group.reads()) else { return false };
        open.kept -= group.reads();
        let (bounds, start, is_done) = (open.bounds, open.start, open.kept == 0);
        if is_done {
            s.groups.pop();
            s.clips.pop();
        }
        s.frame.items.push(Item { clip: bounds, shape: Shape::Group(group, bounds), curve: CornerCurve::Circular });
        let is_split = is_done && !s.keeps_groups() && matches!(group, Group::Mask) && soft::split_fade(s, start);
        if is_done && !is_split {
            s.parts.lose(start);
        }
        let is_flat = match group {
            _ if is_split || !is_done || s.keeps_groups() => true,
            Group::Erase | Group::Outside => !s.groups.is_empty(),
            _ => soft::flatten(s, start, None, &[], 1.),
        };
        if !is_flat {
            s.frame.items.truncate(start);
            s.layers.forget(start);
        }
        is_flat
    })
}

#[ffi_export]
pub fn loom_specks(specks: c_slice::Ref<'_, LoomSpeck>) {
    stage(|s| {
        let Some(clip) = s.visible_clip(None) else { return };
        let remaining = MAX_ITEMS.saturating_sub(s.frame.specks);
        let mut drawn = s.take_specks();
        drawn.extend(specks.iter().filter(|speck| speck.bounds().intersects(&clip)).take(remaining).copied());
        if drawn.len() < specks.len() {
            s.replay.cull(Some(&clip));
        }
        if !drawn.is_empty() {
            let added = drawn.len();
            let before = s.frame.items.len();
            s.push(None, Shape::Specks(drawn));
            if s.frame.items.len() > before {
                s.frame.specks += added;
            }
        } else {
            s.return_specks(drawn);
        }
    });
}

#[ffi_export]
pub fn loom_quad(x: f32, y: f32, w: f32, h: f32, a: f32, b: f32, c: f32, d: f32, color: u32, border: f32, border_color: u32) {
    stage(|s| {
        let bounds = rect(x, y, w, h);
        let curve = take(&mut s.curve);
        let blend = take(&mut s.blend).filter(|_| s.stops.len() <= MAX_STOPS);
        let Some(clip) = s.visible_clip(Some(bounds)) else {
            s.clear_stops(s.stops.len());
            return;
        };
        let fill = s.fill(color);
        let edges = Edges::all(px(finite(border).max(0.)));
        let radii = corners(a, b, c, d);
        s.filled_quad(bounds, radii, fill, edges, rgba(border_color).into(), clip, curve, blend);
    });
}

impl Stage {
    fn filled_quad(&mut self, bounds: Bounds<Pixels>, radii: Corners<Pixels>, fill: Fill, edges: Edges<Pixels>, border: Hsla, clip: Bounds<Pixels>, curve: CornerCurve, blend: Option<Blend>) {
        let fill = match blend {
            Some(blend) if self.blend(blend, bounds, radii, fill, clip, curve) => {
                if edges == Edges::default() {
                    return;
                }
                Fill::Solid(rgba(0).into())
            }
            _ => fill,
        };
        if matches!(fill, Fill::Solid(color) if color.a <= 0.) && (edges == Edges::default() || border.a <= 0.) {
            return;
        }
        let shape = Shape::Quad(bounds, radii, fill, edges, border);
        self.frame.items.push(Item { clip, shape, curve });
    }
}

#[ffi_export]
pub fn loom_shadow(x: f32, y: f32, w: f32, h: f32, a: f32, b: f32, c: f32, d: f32, dx: f32, dy: f32, blur: f32, spread: f32, inset: bool, color: u32) {
    let shadow = BoxShadow {
        color: rgba(color).into(),
        offset: point(px(finite(dx)), px(finite(dy))),
        blur_radius: px(finite(blur).max(0.)),
        spread_radius: px(finite(spread)),
        inset,
    };
    stage(|s| s.push(None, Shape::Shadow(rect(x, y, w, h), corners(a, b, c, d), shadow)));
}

#[ffi_export]
pub fn loom_path_begin() {
    stage(|s| {
        s.steps.clear();
        s.dash.clear();
        s.kept = 0;
        s.name = None;
        (s.cycle, s.arc) = (None, None);
        s.miter = MITER_LIMIT;
    });
}

impl Step {
    fn moved(self, x: f32, y: f32) -> Self {
        match self {
            Self::Move(a, b) => Self::Move(a + x, b + y),
            Self::Line(a, b) => Self::Line(a + x, b + y),
            Self::Cubic([a, b, c, d, e, f]) => Self::Cubic([a + x, b + y, c + x, d + y, e + x, f + y]),
            Self::Close => Self::Close,
        }
    }
}

fn step(step: Step) {
    stage(|s| {
        if s.steps.len() < MAX_STEPS {
            s.steps.push(step);
        }
    });
}

#[ffi_export]
pub fn loom_path_move(x: f32, y: f32) {
    step(Step::Move(finite(x), finite(y)));
}

#[ffi_export]
pub fn loom_path_line(x: f32, y: f32) {
    step(Step::Line(finite(x), finite(y)));
}

#[ffi_export]
pub fn loom_path_cubic(ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
    step(Step::Cubic([ax, ay, bx, by, x, y].map(finite)));
}

#[ffi_export]
pub fn loom_path_close() {
    step(Step::Close);
}

#[ffi_export]
pub fn loom_path_dash(length: f32) {
    stage(|s| {
        if s.dash.len() < 32 {
            s.dash.push(finite(length).max(0.01));
        }
    });
}

#[ffi_export]
pub fn loom_path_trace(verbs: c_slice::Ref<'_, u8>, points: c_slice::Ref<'_, f32>, place: LoomPathPlace) {
    stage(|s| s.trace(&verbs, &points, place));
}

#[cfg(feature = "desktop")]
#[ffi_export]
pub fn loom_path_cut(
    verbs: c_slice::Ref<'_, u8>, points: c_slice::Ref<'_, f32>, dash: c_slice::Ref<'_, f64>,
    verb: usize, count: usize, point: usize, start: f64, end: f64, phase: f64, scale: f64, place: LoomPathPlace,
) -> bool {
    use loom_render::stroke::{StrokeOutlines, Trim};
    let Some(verbs) = verbs.get(verb..).and_then(|v| v.get(..count)) else { return false };
    let Some(points) = points.get(point..) else { return false };
    let trim = Trim { start, end, dash: &dash, phase, scale };
    stage(|s| {
        let mut path = std::mem::take(&mut s.trimmed);
        let result = StrokeOutlines::with_cached(|cache| cache.trace_part(verbs, points, trim, &mut path));
        if result.is_ok() { s.trace(&path.verbs, &path.points, place); }
        s.trimmed = path;
        result.unwrap_or(false)
    })
}

impl Stage {
    fn trace(&mut self, verbs: &[u8], points: &[f32], place: LoomPathPlace) {
        let mut points = points.chunks_exact(2).map(|p| [f64::from(p[0]), f64::from(p[1])]);
        let (mut start, mut last) = ([0.; 2], [0.; 2]);
        let room = MAX_STEPS.saturating_sub(self.steps.len());
        self.steps.extend(verbs.iter().take(room).map_while(|verb| {
            let mut next = || points.next();
            Some(match verb {
                0 => {
                    start = next()?;
                    last = start;
                    let [x, y] = place.at(last);
                    Step::Move(x, y)
                }
                1 => {
                    last = next()?;
                    let [x, y] = place.at(last);
                    Step::Line(x, y)
                }
                2 | 3 => {
                    let (from, a, b) = (last, next()?, next()?);
                    last = if *verb == 3 { next()? } else { b };
                    let near = |end: [f64; 2]| [0, 1].map(|i| end[i] + (a[i] - end[i]) * 2. / 3.);
                    let [a, b] = if *verb == 3 { [a, b] } else { [near(from), near(b)] };
                    let ([ax, ay], [bx, by], [x, y]) = (place.at(a), place.at(b), place.at(last));
                    Step::Cubic([ax, ay, bx, by, x, y])
                }
                4 => {
                    last = start;
                    Step::Close
                }
                _ => return None,
            })
        }));
    }
}

#[ffi_export]
pub fn loom_path_miter(limit: f32) {
    stage(|s| s.miter = finite(limit).max(1.));
}

fn extent(steps: &[Step], spread: f32) -> Bounds<Pixels> {
    let (mut low, mut high, mut from) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2], [0.; 2]);
    let mut reach = |axis: usize, v: f32| {
        low[axis] = low[axis].min(v);
        high[axis] = high[axis].max(v);
    };
    for step in steps {
        let to = match *step {
            Step::Move(x, y) | Step::Line(x, y) => [x, y],
            Step::Cubic([ax, ay, bx, by, x, y]) => {
                let mut bend = |axis: usize, start: f32, a: f32, b: f32, end: f32| {
                    let (p, q, r) = (end - 3. * b + 3. * a - start, 2. * (b - 2. * a + start), a - start);
                    let root = (q * q - 4. * p * r).max(0.).sqrt();
                    let sum = -(q + root.copysign(q));
                    let mut turn = |t: f32| {
                        if t > 0. && t < 1. {
                            let u = 1. - t;
                            reach(axis, u * u * u * start + 3. * u * u * t * a + 3. * u * t * t * b + t * t * t * end);
                        }
                    };
                    turn(sum / (2. * p));
                    turn(2. * r / sum);
                };
                bend(0, from[0], ax, bx, x);
                bend(1, from[1], ay, by, y);
                [x, y]
            }
            Step::Close => continue,
        };
        reach(0, to[0]);
        reach(1, to[1]);
        from = to;
    }
    rect(low[0] - spread, low[1] - spread, high[0] - low[0] + 2. * spread, high[1] - low[1] + 2. * spread)
}

fn roomy(steps: &[Step]) -> PathBuilder {
    let curves = steps.iter().filter(|step| matches!(step, Step::Cubic(_))).count();
    let mut path = lyon_path::Path::builder();
    path.reserve(steps.len(), 2 * curves);
    path.into()
}

fn point_reach(steps: &[Step], limit: f32) -> f32 {
    let toward = |from: [f32; 2], to: [f32; 2]| {
        let (x, y) = (to[0] - from[0], to[1] - from[1]);
        (x.abs().max(y.abs()) > 1. / 4096.).then(|| [x / x.hypot(y), y / x.hypot(y)])
    };
    let mut reach = STROKE_REACH;
    let mut corner = |before: Option<[f32; 2]>, after: Option<[f32; 2]>| {
        if let (Some(a), Some(b)) = (before, after) {
            let sharpness = (a[0] + b[0]).hypot(a[1] + b[1]) / 2.;
            if sharpness * limit > 0.99 {
                reach = reach.max((1. / sharpness).min(limit));
            }
        }
    };
    let (mut start, mut from, mut first, mut last) = ([0.; 2], [0.; 2], None, None);
    for step in steps {
        let (to, leaves, arrives) = match *step {
            Step::Move(x, y) => {
                (start, from, first, last) = ([x, y], [x, y], None, None);
                continue;
            }
            Step::Line(x, y) => ([x, y], toward(from, [x, y]), toward(from, [x, y])),
            Step::Cubic([ax, ay, bx, by, x, y]) => {
                let (a, b, to) = ([ax, ay], [bx, by], [x, y]);
                let straight = toward(from, to);
                (to, toward(from, a).or(toward(from, b)).or(straight), toward(b, to).or(toward(a, to)).or(straight))
            }
            Step::Close => (start, toward(from, start), toward(from, start)),
        };
        corner(last, leaves);
        first = first.or(leaves);
        last = arrives.or(last);
        if leaves.is_some() {
            from = to;
        }
        if *step == Step::Close {
            corner(last, first);
            (from, first, last) = (start, None, None);
        }
    }
    reach
}

fn contours(steps: &[Step], mut path: PathBuilder) -> Option<Path> {
    let at = |x: f32, y: f32| point(px(x), px(y));
    for step in steps {
        match *step {
            Step::Move(x, y) => path.move_to(at(x, y)),
            Step::Line(x, y) => path.line_to(at(x, y)),
            Step::Cubic([ax, ay, bx, by, x, y]) => path.cubic_bezier_to(at(x, y), at(ax, ay), at(bx, by)),
            Step::Close => path.close(),
        }
    }
    path.build().ok()
}

#[inline(always)]
fn mix_u64(hash: u64, value: u64) -> u64 {
    (hash ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(27)
}

#[inline(always)]
fn pack_f32s(a: f32, b: f32) -> u64 {
    u64::from(a.to_bits()) | (u64::from(b.to_bits()) << 32)
}

fn path_key(style: PathStyleKey, dash: &[f32], steps: &[Step]) -> u64 {
    let mut hash = match style {
        PathStyleKey::Fill(even_odd) => mix_u64(0x517c_c1b7_2722_0a95, u64::from(even_odd)),
        PathStyleKey::Stroke { width, cap, join, miter } => {
            let h = mix_u64(0x94d0_49bb_1331_11eb, u64::from(width) | (u64::from(cap) << 32));
            let mut h = mix_u64(h, u64::from(join) | (u64::from(miter) << 32));
            h = mix_u64(h, dash.len() as u64);
            for d in dash {
                h = mix_u64(h, u64::from(d.to_bits()));
            }
            h
        }
    };
    hash = mix_u64(hash, steps.len() as u64);
    for step in steps {
        match *step {
            Step::Move(x, y) => {
                hash = mix_u64(hash, 0x1000_0000_0000_0001 ^ pack_f32s(x, y));
            }
            Step::Line(x, y) => {
                hash = mix_u64(hash, 0x2000_0000_0000_0002 ^ pack_f32s(x, y));
            }
            Step::Cubic([ax, ay, bx, by, x, y]) => {
                hash = mix_u64(hash, 0x3000_0000_0000_0003 ^ pack_f32s(ax, ay));
                hash = mix_u64(hash, pack_f32s(bx, by));
                hash = mix_u64(hash, pack_f32s(x, y));
            }
            Step::Close => {
                hash = mix_u64(hash, 0x4000_0000_0000_0004);
            }
        }
    }
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash
}

fn outline(s: &mut Stage, style: PathStyleKey) -> Option<Outline> {
    if !matches!(s.steps.first(), Some(Step::Move(..))) {
        return None;
    }
    let name = s.name.take().filter(|_| s.dash.is_empty());
    let key = name.unwrap_or_else(|| path_key(style, &s.dash, &s.steps));
    let long = name.is_some() || s.dash.is_empty() && s.steps.len() > PATH_CACHE_STEPS;
    let set = (s.dash.is_empty() && !long).then_some(key as usize & (PATH_CACHE_SETS - 1));
    if let Some(index) = set
        && let Some(bucket) = s.paths.get_mut(index)
    {
        if let Some(cached) = bucket[0].as_ref()
            && cached.outlines(key, style, &s.steps)
        {
            return Some(cached.outline.clone());
        }
        if let Some(cached) = bucket[1].as_ref()
            && cached.outlines(key, style, &s.steps)
        {
            let outline = cached.outline.clone();
            bucket.swap(0, 1);
            return Some(outline);
        }
    }
    if long {
        s.kept = key;
        if let Some(cached) = s.long_paths.get_mut(&key).filter(|c| c.outlines(key, style, &s.steps)) {
            return Some(cached.shown(s.clips.last()));
        }
        if let Some(mut cached) = s.earlier_long_paths.remove(&key).filter(|c| c.outlines(key, style, &s.steps)) {
            cached.stays = true;
            let outline = cached.shown(s.clips.last());
            s.long_paths.insert(key, cached);
            return Some(outline);
        }
    }
    let (width, reach) = match style {
        PathStyleKey::Fill(_) => (0., 0.),
        PathStyleKey::Stroke { width, join, miter, .. } => (f32::from_bits(width), if join == 0 { point_reach(&s.steps, f32::from_bits(miter)) } else { STROKE_REACH }),
    };
    let bounds = extent(&s.steps, width / 2.);
    let outline = Outline { contours: Contours::new(style, &s.steps, &s.dash), bounds, area: bounds.dilate(px(reach * width / 2. + 1.)), key };
    if let Some(index) = set {
        if s.paths.is_empty() {
            s.paths.resize_with(PATH_CACHE_SETS, || [None, None]);
        }
        let bucket = &mut s.paths[index];
        bucket[1] = bucket[0].take();
        bucket[0] = Some(CachedPath::new(&outline));
    }
    if long {
        s.long_paths.insert(key, CachedPath::new(&outline));
    }
    Some(outline)
}

impl Stage {
    fn outline_at(&mut self, old: &Outline, by: Point<Pixels>) -> Option<Outline> {
        let Contours { style, steps, dash, .. } = &*old.contours;
        let (x, y) = (f32::from(by.x), f32::from(by.y));
        self.steps.clear();
        self.steps.extend(steps.iter().map(|step| step.moved(x, y)));
        self.dash.clone_from(dash);
        outline(self, *style)
    }

    fn placed_path(&mut self, old: &Outline, fill: &Fill, by: Point<Pixels>, stops: &[Stop]) -> Option<Shape> {
        let path = if by == Point::default() { old.clone() } else { self.outline_at(old, by)? };
        self.layers.record(self.keeps_steps(&path.area), self.frame.items.len(), &path.contours);
        replay::moved(&Shape::Path(path, *fill), Point::default(), |start, len| {
            let at = self.frame.stops.len() as u32;
            self.frame.stops.extend_from_slice(&stops[start as usize..start as usize + len as usize]);
            at
        })
    }
}

#[ffi_export]
pub fn loom_path_fill(color: u32, even_odd: bool) {
    stage(|s| {
        if s.visible_clip(None).is_none() {
            s.clear_stops(s.stops.len());
            return;
        }
        let style = PathStyleKey::Fill(even_odd);
        if let Some(path) = outline(s, style) {
            let fill = s.fill(color);
            s.layers.record(s.keeps_steps(&path.area), s.frame.items.len(), &path.contours);
            s.push_path(path, fill);
        } else {
            s.clear_stops(s.stops.len());
        }
    });
}

#[ffi_export]
pub fn loom_path_stroke(color: u32, width: f32, cap: u32, join: u32) {
    stage(|s| {
        if s.visible_clip(None).is_none() {
            s.clear_stops(s.stops.len());
            return;
        }
        let width = finite(width).max(0.);
        let style = PathStyleKey::Stroke { width: width.to_bits(), cap, join, miter: s.miter.to_bits() };
        if width > 0. && let Some(path) = outline(s, style) {
            let fill = s.fill(color);
            s.layers.record(s.keeps_steps(&path.area), s.frame.items.len(), &path.contours);
            s.push_path(path, fill);
        } else {
            s.clear_stops(s.stops.len());
        }
    });
}

#[ffi_export]
pub fn loom_path_name(name: u64) {
    stage(|s| s.name = Some(name));
}

#[ffi_export]
pub fn loom_path_kept() -> u64 {
    stage(|s| s.kept)
}

#[ffi_export]
pub fn loom_path_again(kept: u64, color: u32) -> bool {
    stage(|s| {
        let Some(clip) = s.visible_clip(None) else {
            s.clear_stops(s.stops.len());
            return true;
        };
        if s.layers.is_open() || s.draws_in_software() {
            return false;
        }
        let Some(cached) = s.long_path(kept) else { return false };
        let outline = cached.shown(Some(&clip));
        s.layers.record(s.keeps_steps(&outline.area), s.frame.items.len(), &outline.contours);
        let fill = s.fill(color);
        s.push(None, Shape::Path(outline, fill));
        true
    })
}

#[ffi_export]
pub fn loom_text_paint(id: u32, line: u32, x: f32, baseline: f32, scale: f32, opacity: f32, tinted: bool, color: u32) {
    let (scale, ink) = (finite(scale), tinted.then(|| rgba(color).into()));
    let zooms = stage(|s| {
        let zooms = s.zooms(scale);
        s.push(None, Shape::Text(id, line, finite(x), finite(baseline), scale, zooms, finite(opacity), ink));
        zooms
    });
    if zooms {
        loom_host_redraw();
    }
}

#[ffi_export]
pub fn loom_cursor(kind: u32) {
    stage(|s| s.cursor = kind);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALES: [f32; 8] = [1., 1.1, 1.25, 4. / 3., 1.5, 1.75, 1.8, 2.];

    #[derive(Default)]
    struct Drawn(Vec<Rc<Contours>>);

    impl Drawn {
        fn draw(&mut self, stage: &mut Stage, style: PathStyleKey) -> Outline {
            let outline = outline(stage, style).unwrap();
            if !self.0.iter().any(|contours| Rc::ptr_eq(contours, &outline.contours)) {
                self.0.push(Rc::clone(&outline.contours));
            }
            outline
        }
    }

    #[test]
    fn equal_visual_frames_only_need_a_cursor_comparison() {
        reset();
        let frame = |color| {
            begin(rect(0., 0., 200., 200.), 1.);
            for i in 0..32 {
                loom_quad(0., i as f32 * 4., 10., 4., 0., 0., 0., 0., color, 0., 0);
            }
            end()
        };
        let shown = frame(0xff0000ff);
        let mut next = frame(0xff0000ff);
        assert!(!Rc::ptr_eq(shown.frame.as_ref().unwrap(), next.frame.as_ref().unwrap()));
        assert!(next.looks_like(&shown));
        assert!(!next.cursor_differs(&shown));
        assert!(next == shown);
        next.cursor = shown.cursor.wrapping_add(1);
        assert!(next.looks_like(&shown));
        assert!(next.cursor_differs(&shown));
        assert!(next != shown);
        let mut changed = frame(0x0000ffff);
        changed.cursor = shown.cursor;
        assert!(!changed.looks_like(&shown));
        assert!(!changed.cursor_differs(&shown));
        assert!(changed != shown);
        reset();
    }

    #[test]
    fn reuses_paths_only_with_the_same_geometry_and_style() {
        let mut stage = Stage {
            steps: vec![Step::Move(0., 0.), Step::Line(4., 0.), Step::Line(4., 4.), Step::Close],
            ..Stage::default()
        };
        let mut drawn = Drawn::default();
        let fill = PathStyleKey::Fill(false);
        drawn.draw(&mut stage, fill);
        drawn.draw(&mut stage, fill);
        assert_eq!(drawn.0.len(), 1);
        drawn.draw(&mut stage, PathStyleKey::Fill(true));
        stage.steps[1] = Step::Line(5., 0.);
        drawn.draw(&mut stage, fill);
        assert_eq!(drawn.0.len(), 3);
    }

    #[test]
    fn two_way_path_cache_keeps_colliding_short_paths_without_rebuilding() {
        let fill = PathStyleKey::Fill(false);
        let first = vec![Step::Move(0., 0.), Step::Line(4., 0.), Step::Line(4., 4.), Step::Close];
        let target_set = path_key(fill, &[], &first) as usize & (PATH_CACHE_SETS - 1);
        let second = (1u32..10_000)
            .map(|n| vec![Step::Move(0., 0.), Step::Line(4. + n as f32 * 0.25, 0.), Step::Line(4., 4.), Step::Close])
            .find(|steps| (path_key(fill, &[], steps) as usize & (PATH_CACHE_SETS - 1)) == target_set)
            .unwrap();
        let mut stage = Stage::default();
        let mut drawn = Drawn::default();
        for _ in 0..8 {
            for steps in [&first, &second] {
                stage.steps.clone_from(steps);
                drawn.draw(&mut stage, fill);
            }
        }
        assert_eq!(drawn.0.len(), 2);
    }

    #[test]
    fn sweep_long_paths_preserves_map_capacity_across_frames() {
        let mut stage = Stage::default();
        let stroke = PathStyleKey::Stroke { width: 2_f32.to_bits(), cap: 1, join: 1, miter: 4_f32.to_bits() };
        let paths: Vec<Vec<Step>> = (0..16)
            .map(|k| {
                std::iter::once(Step::Move(k as f32, 0.))
                    .chain((1..32).map(|i| Step::Line((i + k) as f32, (i % 5) as f32)))
                    .collect()
            })
            .collect();
        let mut drawn = Drawn::default();
        for _ in 0..3 {
            for steps in &paths {
                stage.steps.clone_from(steps);
                drawn.draw(&mut stage, stroke);
            }
            stage.sweep_long_paths();
        }
        assert_eq!(drawn.0.len(), paths.len());
        assert!(stage.earlier_long_paths.capacity() >= paths.len());
        assert!(stage.long_paths.capacity() >= paths.len());
        stage.sweep_long_paths();
        assert!(stage.long_paths.is_empty() && stage.earlier_long_paths.is_empty());
    }

    #[test]
    fn a_text_zooms_only_while_its_scale_changes() {
        let frame = |scales: &[f32]| {
            begin(rect(0., 0., 100., 100.), 1.);
            for &scale in scales {
                loom_text_paint(1, 0, 0., 0., scale, 1., false, 0);
            }
            end().items().iter().map(|item| matches!(item.shape, Shape::Text(_, _, _, _, _, true, ..))).collect::<Vec<_>>()
        };
        reset();
        expect_single_frame();
        assert_eq!(frame(&[1., 0.9]), [false, false]);
        assert_eq!(frame(&[1., 0.9]), [false, false]);
        assert_eq!(frame(&[1., 0.8]), [false, true]);
        assert_eq!(frame(&[0.8, 0.8]), [false, true]);
        assert_eq!(frame(&[0.7, 0.8, 0.8]), [true, false, true]);
        assert_eq!(frame(&[0.6, 0.7, 0.8]), [true, true, false]);
        assert_eq!(frame(&[0.6, 0.7, 0.8]), [false, false, false]);
        assert_eq!(frame(&[1., 1., 0.8]), [false, false, true]);
        assert_eq!(frame(&[1., 1., 0.8]), [false, false, false]);
        expect_single_frame();
        assert_eq!(frame(&[0.5]), [false]);
        assert_eq!(frame(&[0.4]), [true]);
        reset();
    }

    #[test]
    fn a_long_path_is_kept_only_while_frames_draw_it() {
        let mut stage = Stage {
            steps: std::iter::once(Step::Move(0., 0.)).chain((1..64).map(|i| Step::Line(i as f32, (i % 7) as f32))).collect(),
            ..Stage::default()
        };
        let stroke = PathStyleKey::Stroke { width: 2_f32.to_bits(), cap: 1, join: 1, miter: 4_f32.to_bits() };
        let mut drawn = Drawn::default();
        drawn.draw(&mut stage, stroke);
        drawn.draw(&mut stage, stroke);
        for _ in 0..3 {
            stage.sweep_long_paths();
            drawn.draw(&mut stage, stroke);
        }
        stage.sweep_long_paths();
        stage.sweep_long_paths();
        assert!(stage.long_paths.is_empty() && stage.earlier_long_paths.is_empty());
        drawn.draw(&mut stage, stroke);
        assert_eq!(drawn.0.len(), 2);
    }

    #[test]
    fn a_long_path_that_stays_is_kept_apart_from_its_cut_copy() {
        let steps = |x: f32| std::iter::once(Step::Move(x, 0.)).chain((1..64).map(|i| Step::Line(x + i as f32, (i % 7) as f32))).collect();
        let stroke = PathStyleKey::Stroke { width: 2_f32.to_bits(), cap: 1, join: 1, miter: 4_f32.to_bits() };
        let mut stage = Stage { clips: vec![rect(-10., -10., 200., 200.)], ..Stage::default() };
        let mut drawn = Drawn::default();
        let mut frame = |x: f32, cuts: &[f32]| {
            stage.sweep_long_paths();
            stage.steps = steps(x);
            let before = drawn.0.len();
            for &width in cuts {
                stage.clips.push(rect(-10., -10., width, 200.));
                assert_eq!(drawn.draw(&mut stage, stroke).bounds, rect(x - 1., -1., 65., 8.));
                stage.clips.pop();
            }
            drawn.0.len() - before
        };
        assert_eq!(frame(0., &[200., 30.]), 1);
        assert_eq!(frame(0., &[200., 31.]), 1);
        assert_eq!(frame(0., &[200., 32.]), 0);
        assert_eq!(frame(0., &[200., 200.]), 0);
        assert_eq!(frame(1., &[200., 32.]), 1);
        assert_eq!(frame(2., &[200., 32.]), 1);
        assert_eq!(frame(3., &[32.]), 1);
        assert_eq!(frame(3., &[33.]), 0);
        assert_eq!(frame(3., &[34.]), 0);
    }

    #[test]
    fn a_drawing_sent_at_once_has_the_steps_of_its_calls() {
        let place = LoomPathPlace { a: 0.3881, b: 1.2067, c: -1.2067, d: 0.3881, tx: 17.13, ty: -4.9 };
        let verbs = [0u8, 1, 2, 3, 4, 2, 0, 3, 4, 1];
        let points: Vec<f32> = (0..28).map(|i| (i * i % 37) as f32 * 1.7 - 20.3).collect();
        let traced = |verbs: &[u8], points: &[f32]| {
            loom_path_begin();
            loom_path_trace(verbs.into(), points.into(), place);
            stage(|s| s.steps.clone())
        };
        let mut called = Vec::new();
        let (mut next, mut start, mut last) = (0, [0.; 2], [0.; 2]);
        for verb in verbs {
            let count = [1, 1, 2, 3, 0][verb as usize];
            let mut p: Vec<[f64; 2]> = points[next..].chunks(2).take(count).map(|p| [p[0] as f64, p[1] as f64]).collect();
            next += 2 * count;
            let from = last;
            last = *p.last().unwrap_or(&start);
            if verb == 0 {
                start = last;
            }
            if verb == 2 {
                let near = |end: [f64; 2]| [end[0] + (p[0][0] - end[0]) * 2. / 3., end[1] + (p[0][1] - end[1]) * 2. / 3.];
                p = vec![near(from), near(last), last];
            }
            let p: Vec<f32> = p.iter().flat_map(|&[x, y]| [
                (place.a * x + place.c * y + place.tx) as f32,
                (place.b * x + place.d * y + place.ty) as f32,
            ]).collect();
            loom_path_begin();
            match verb {
                0 => loom_path_move(p[0], p[1]),
                1 => loom_path_line(p[0], p[1]),
                4 => loom_path_close(),
                _ => loom_path_cubic(p[0], p[1], p[2], p[3], p[4], p[5]),
            }
            called.push(stage(|s| s.steps[0]));
        }
        assert_eq!(next, points.len());
        assert!(traced(&verbs, &points) == called);
        assert!(traced(&verbs, &points[..27]) == called[..9]);
        assert!(traced(&[0, 1, 9, 1], &points) == called[..2]);
        assert!(traced(&[], &[]).is_empty());
        reset();
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn trimmed_paths_apply_the_transform_and_keep_native_dash_fallback() {
        let place = LoomPathPlace { a: 2., b: 0., c: 0., d: 3., tx: 2., ty: -3. };
        let verbs = [0u8, 0, 1, 1];
        let points = [1f32, 2., 0., 1., 100., 1., 120., 2.];
        let cut = |pattern: &[f64], phase| {
            loom_path_begin();
            let complete = loom_path_cut(verbs.as_slice().into(), points.as_slice().into(), pattern.into(), 1, 2, 2, 0.25, 0.75, phase, 1., place);
            (complete, stage(|s| s.steps.clone()))
        };
        let (complete, steps) = cut(&[], 0.);
        assert!(complete && steps == [Step::Move(52., 0.), Step::Line(152., 0.)]);
        let (complete, steps) = cut(&[10., 10.], 10.);
        assert!(complete && steps == [Step::Move(72., 0.), Step::Line(92., 0.), Step::Move(112., 0.), Step::Line(132., 0.)]);
        let (complete, steps) = cut(&[0.0001, 0.0001], 0.00005);
        assert!(!complete && steps == [Step::Move(52., 0.), Step::Line(152., 0.)]);
        reset();
    }

    #[test]
    fn a_kept_path_is_drawn_again_without_its_steps() {
        let draw = |cut: Option<f32>, kept: u64| {
            if let Some(width) = cut {
                loom_clip_push(-10., -10., width, 200.);
            }
            let again = kept != 0 && loom_path_again(kept, 0xff0000ff);
            if !again {
                loom_path_begin();
                loom_path_move(0., 0.);
                (1..64).for_each(|i| loom_path_line(i as f32, (i % 7) as f32));
                loom_path_stroke(0xff0000ff, 2., 1, 1);
            }
            if cut.is_some() {
                loom_clip_pop();
            }
            (loom_path_kept(), again)
        };
        let frame = |draws: &dyn Fn() -> Vec<bool>| {
            begin(rect(-10., -10., 200., 200.), 1.);
            let again = draws();
            stage(|s| s.sweep_long_paths());
            (end(), again)
        };
        reset();
        let kept = std::cell::Cell::new(0);
        let both = |width: f32| {
            let (whole, first) = draw(None, kept.get());
            kept.set(whole);
            vec![first, draw(Some(width), kept.get()).1]
        };
        let (traced, again) = frame(&|| {
            let first = draw(None, 0);
            kept.set(first.0);
            vec![first.1, draw(Some(30.), 0).1]
        });
        assert_eq!(again, [false, false]);
        assert_ne!(kept.get(), 0);
        assert_eq!(frame(&|| both(30.)).1, [true, true]);
        let (repeated, again) = frame(&|| both(30.));
        assert_eq!(again, [true, true]);
        assert!(repeated.items() == traced.items());
        assert_eq!(frame(&|| vec![draw(None, kept.get() ^ 1).1]).1, [false]);
        frame(&Vec::new);
        frame(&Vec::new);
        assert_eq!(frame(&|| vec![draw(None, kept.get()).1]).1, [false]);
        reset();
    }

    #[test]
    fn a_path_without_a_start_is_not_drawn() {
        reset();
        begin(rect(0., 0., 100., 100.), 1.);
        loom_path_begin();
        (1..20).for_each(|i| loom_path_line(i as f32, (i % 3) as f32));
        loom_path_fill(0xff0000ff, false);
        loom_path_stroke(0xff0000ff, 2., 1, 1);
        assert_eq!(loom_path_kept(), 0);
        assert!(end().items().is_empty());
        reset();
    }

    #[test]
    fn a_named_path_is_found_by_its_name() {
        let draw = |name: u64, x: f32, corners: usize, even_odd: bool| {
            loom_gradient(90.);
            loom_gradient_stop(0., 0xff0000ff);
            loom_gradient_stop(1., 0x0000ffff);
            let again = loom_path_again(name, 0xff);
            if !again {
                loom_path_begin();
                loom_path_name(name);
                loom_path_move(x, 0.);
                (1..corners).for_each(|i| loom_path_line(x + i as f32, (i * i % 11) as f32));
                loom_path_close();
                loom_path_fill(0xff, even_odd);
            }
            again
        };
        let frame = |draws: &[(u64, f32, usize, bool)]| {
            begin(rect(0., 0., 200., 200.), 1.);
            let again: Vec<_> = draws.iter().map(|&(name, x, corners, even_odd)| draw(name, x, corners, even_odd)).collect();
            assert!(stage(|s| s.stops.is_empty()));
            stage(|s| s.sweep_long_paths());
            let scene = end();
            let bounds: Vec<_> = scene.items().iter().map(|item| if let Shape::Path(outline, _) = &item.shape { outline.bounds } else { panic!() }).collect();
            (again, bounds, scene)
        };
        reset();
        for corners in [4, 40] {
            let name = corners as u64;
            let (again, bounds, first) = frame(&[(name, 5., corners, false)]);
            assert_eq!(again, [false]);
            let (again, _, second) = frame(&[(name, 5., corners, false)]);
            assert_eq!(again, [true]);
            assert!(first.items() == second.items() && first.stops() == second.stops());
            let (again, moved, _) = frame(&[(name + 1, 5.25, corners, false), (name, 5., corners, false)]);
            assert_eq!(again, [false, true]);
            assert_eq!(moved[0], rect(5.25, 0., f32::from(bounds[0].size.width), f32::from(bounds[0].size.height)));
            frame(&[]);
            frame(&[]);
            assert_eq!(frame(&[(name, 5., corners, false)]).0, [false]);
            assert!(stage(|s| s.paths.is_empty()));
        }
        begin(rect(0., 0., 200., 200.), 1.);
        assert!(!draw(7, 0., 40, false));
        loom_clip_push(0., 0., 0., 0.);
        assert!(draw(7, 0., 40, false));
        loom_clip_pop();
        assert!(stage(|s| s.stops.is_empty() && s.frame.items.len() == 1));
        soft::loom_shade_begin();
        assert!(!draw(7, 0., 40, false));
        reset();
    }

    #[test]
    fn half_point_lines_cover_one_pixel() {
        for scale in SCALES {
            for step in 0..16_000 {
                let at = step as f32 * 0.25;
                let line = keep_thin(rect(at, at, 100., 0.5), scale);
                assert_eq!(snapped(line.bottom(), scale) - snapped(line.top(), scale), 1., "at {at}, scale {scale}");
                assert_eq!((line.left(), line.right()), (px(at), px(at + 100.)));
                assert!((f32::from(line.top()) - at).abs() * scale < 1.01, "moved from {at} at scale {scale}");
            }
        }
    }

    #[test]
    fn a_shape_moves_by_whole_pixels_with_its_list() {
        for scale in SCALES {
            for (step, height) in (0..400).flat_map(|step| [0.5, 1., 21., 24.5].map(|height| (step, height))) {
                let places = |scrolled: f32| {
                    let shape = settled(keep_thin(rect(8., step as f32 * 0.5 - scrolled / scale, 40., height), scale), scale);
                    [shape.top(), shape.bottom()].map(|edge| snapped(edge, scale) + scrolled)
                };
                let still = places(0.);
                for scrolled in [-1001., -333., -58., -7., -1., 1., 7., 58., 333., 1001.] {
                    // gpui rounds an edge at half a pixel toward zero, so above and left of the window it goes the other way
                    // than below and right of it: only what stays inside the window moves by whole pixels
                    if step as f32 * 0.5 - scrolled / scale < 0. {
                        continue;
                    }
                    assert_eq!(places(scrolled), still, "{height} high at step {step}, scrolled {scrolled}, scale {scale}");
                }
            }
        }
    }

    #[test]
    fn a_divider_stays_above_the_background_of_the_next_row() {
        for scale in SCALES {
            for row in 1..4_000 {
                let next = px(row as f32);
                let line = keep_thin(rect(0., row as f32 - 0.5, 100., 0.5), scale);
                assert!(snapped(line.top(), scale) < snapped(next, scale), "covered at {row}, scale {scale}");
            }
        }
    }

    #[test]
    fn an_angle_just_below_zero_splits_colors_like_zero() {
        let bounds = rect(10., 20., 100., 40.);
        for (from, to) in [(0., 0.5), (0.5, 1.)] {
            assert_eq!(
                strip(bounds, -4.2632564e-14, from, to),
                strip(bounds, 0., from, to)
            );
        }
    }

    #[test]
    fn other_rectangles_stay_where_they_are() {
        for (width, height) in [(100., 40.), (100., 0.), (100., 0.1), (0., 0.), (1., 1.)] {
            let bounds = rect(10.3, 20.7, width, height);
            assert_eq!(keep_thin(bounds, 1.25), bounds);
        }
    }

    #[test]
    fn every_stop_of_a_gradient_without_an_axis_aligned_split_is_painted() {
        let stops: Vec<Stop> = [0xff0000ff_u32, 0xffff00ff, 0x0000ffff]
            .into_iter()
            .zip([0., 0.5, 1.])
            .map(|(color, at)| (at, rgba(color).into()))
            .collect();
        for (quad, angle) in [
            (
                Some((rect(0., 0., 200., 200.), Corners::all(px(20.)))),
                135.,
            ),
            (None, 135.),
            (Some((rect(0., 0., 1000., 10.), Corners::default())), -0.49),
            (Some((rect(0., 0., 10., 1000.), Corners::default())), 89.51),
        ] {
            let painted = layers(quad, angle, &stops);
            let clear = Hsla { a: 0., ..stops[2].1 };
            assert_eq!(
                painted,
                [(None, stops[0], stops[1]), (None, (0.5, clear), stops[2])],
                "angle {angle}"
            );
        }
    }

    #[test]
    fn axis_aligned_rounded_and_translucent_gradients_keep_their_masks() {
        let bounds = rect(0., 0., 1000., 10.);
        let stops = [
            (0., rgba(0xff0000ff).into()),
            (0.5, rgba(0xffff00ff).into()),
            (1., rgba(0x0000ffff).into()),
        ];
        let mut translucent = stops;
        translucent[1].1 = rgba(0xffff0080).into();
        for (angle, radii, stops) in [
            (0., Corners::default(), stops),
            (-4.2632564e-14, Corners::default(), stops),
            (-0.49, Corners::default(), translucent),
            (-0.49, corners(5., 0., 0., 0.), stops),
        ] {
            assert_eq!(
                layers(Some((bounds, radii)), angle, &stops),
                [
                    (Some(rect(0., 5., 1000., 5.)), stops[0], stops[1]),
                    (Some(rect(0., 0., 1000., 5.)), stops[1], stops[2]),
                ],
                "angle {angle}, radii {radii:?}"
            );
        }
        assert_eq!(
            layers(Some((bounds, Corners::default())), -0.49, &stops[..2]),
            [(None, stops[0], stops[1])]
        );
    }

    #[test]
    fn the_strips_of_a_gradient_meet_on_a_device_pixel() {
        let stops = [0x3390ec00_u32, 0x3390ec80, 0x3390ec00].into_iter().zip([0., 0.5, 1.]);
        let stops: Vec<Stop> = stops.map(|(color, at)| (at, rgba(color).into())).collect();
        for scale in [1., 1.25, 2.] {
            for x in [0., 0.1, 0.3, 0.7] {
                let bounds = rect(x, 4., 33.3, 10.);
                let strips = layers(Some((bounds, Corners::default())), 90., &stops);
                let [left, right] = [0, 1].map(|i| strip_pixels(strips[i].0.unwrap(), scale));
                assert_eq!(left.right(), right.left());
                let edge = f32::from(left.right()) * scale;
                assert!((edge - edge.round()).abs() < 1e-3, "{edge}");
            }
        }
        let fade: Vec<Stop> = (0..=32).map(|i| (0.2 + 0.025 * i as f32, rgba(0xefeff400 + 8 * (32 - i)).into())).collect();
        for (scale, y) in [(1., 0.), (1., 20.), (1.5, 20.), (2., 0.)] {
            let strips = layers(Some((rect(0., y, 590., 90.), Corners::default())), 180., &fade);
            let strips: Vec<_> = strips.into_iter().map(|strip| strip_pixels(strip.0.unwrap(), scale)).collect();
            assert!(strips.windows(2).all(|pair| (pair[0].bottom() - pair[1].top()).abs() < px(1e-3)), "{scale} {y}");
        }
    }

    #[test]
    fn a_gradient_leaves_no_gap_beside_the_fills_around_it() {
        let stops: Vec<Stop> = (0..=32).map(|i| (i as f32 / 32., rgba(0xefeff400 + 7 * (32 - i)).into())).collect();
        for scale in SCALES {
            for step in 0..800 {
                let (start, end) = (step as f32 * 0.25, step as f32 * 0.25 + 40.);
                for (angle, bounds) in [(180., rect(0., start, 8., 40.)), (90., rect(start, 0., 40., 8.))] {
                    let strips = layers(Some((bounds, Corners::default())), angle, &stops);
                    let strips: Vec<_> = strips.into_iter().map(|strip| strip_pixels(strip.0.unwrap(), scale)).collect();
                    let sides = |strip: &Bounds<Pixels>| {
                        let sides = if angle == 180. { [strip.top(), strip.bottom()] } else { [strip.left(), strip.right()] };
                        sides.map(|side| (f32::from(side) * scale * 64.).round() / 64.)
                    };
                    let place = format!("angle {angle}, {start} to {end}, scale {scale}");
                    assert_eq!(sides(&strips[0])[0], snapped(px(start), scale), "{place}");
                    assert_eq!(sides(&strips[31])[1], snapped(px(end), scale), "{place}");
                    assert!(strips.windows(2).all(|pair| sides(&pair[0])[1] == sides(&pair[1])[0]), "{place}");
                }
            }
        }
    }

    fn at(cells: &[(Bounds<Pixels>, Stop, Stop)], x: f32, y: f32) -> Vec<(f32, f32)> {
        cells
            .iter()
            .filter(|(bounds, ..)| bounds.contains(&point(px(x), px(y))))
            .map(|(_, from, to)| (from.0, to.0))
            .collect()
    }

    #[test]
    fn a_diagonal_gradient_with_a_clear_stop_covers_every_pixel_once() {
        let stops: Vec<Stop> = [0xffffff20_u32, 0xffffff80, 0xff000040, 0xffffff10]
            .into_iter()
            .zip([0., 0.38, 0.47, 1.])
            .map(|(color, at)| (at, rgba(color).into()))
            .collect();
        let bounds = rect(10., 20., 60., 40.);
        for scale in [1., 1.25, 2.] {
            for angle in [30., 45., 70., 125., 200., 250., 300., 343.] {
                assert!(needs_cells(bounds, true, angle, &stops));
                let cells = cells(bounds, bounds, scale, angle, &stops, QUAD_CELLS);
                let (sin, cos) = f32::to_radians(angle).sin_cos();
                let length = 60. * sin.abs() + 40. * cos.abs();
                for row in 0..(39. * scale) as i32 {
                    for column in 0..(59. * scale) as i32 {
                        let (x, y) = (((10. * scale).ceil() + column as f32 + 0.5) / scale, ((20. * scale).ceil() + row as f32 + 0.5) / scale);
                        let found = at(&cells, x, y);
                        assert_eq!(found.len(), 1, "{x}, {y} at {angle} and scale {scale}");
                        let place = 0.5 + ((x - 40.) * sin - (y - 40.) * cos) / length;
                        let slack = 1.1 / (length * scale);
                        assert!(place >= found[0].0 - slack && place <= found[0].1 + slack, "{place} in {found:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_band_of_light_takes_only_its_own_cells() {
        let stops: Vec<Stop> = [0xffffff00_u32, 0xffffff00, 0xffffff1f, 0xffffff00, 0xffffff00]
            .into_iter()
            .zip([0., 0.38, 0.427, 0.473, 1.])
            .map(|(color, at)| (at, rgba(color).into()))
            .collect();
        let bounds = rect(-80., -80., 240., 240.);
        let seen = cells(bounds, rect(0., 0., 80., 80.), 2., 135., &stops, QUAD_CELLS);
        assert!(!seen.is_empty() && seen.len() <= 320);
        assert!(at(&seen, 20., 20.).len() == 1 && at(&seen, 70., 70.).is_empty());
        assert!(cells(bounds, rect(200., 0., 0., 10.), 2., 135., &stops, QUAD_CELLS).is_empty());
        assert!(!needs_cells(bounds, true, 90., &stops) && !needs_cells(bounds, true, 135., &stops[..2]));
        assert!(needs_cells(bounds, false, 90., &stops));
        assert_eq!(cells(bounds, bounds, 2., 90., &stops, PATH_CELLS).len(), 2);
        let large = rect(0., 0., 9000., 9000.);
        assert!(cells(large, large, 2., 135., &stops, QUAD_CELLS).len() <= 1024);
        assert!(cells(large, large, 2., 135., &stops, PATH_CELLS).len() <= 128);
    }

    #[test]
    fn the_extent_of_a_path_follows_its_curves() {
        let steps = [Step::Move(0., 0.), Step::Cubic([0., 40., 30., 40., 30., 0.]), Step::Line(10., -5.), Step::Close];
        assert_eq!(extent(&steps, 0.), rect(0., -5., 30., 35.));
        assert_eq!(extent(&steps, 2.), rect(-2., -7., 34., 39.));
        let shallow = [Step::Move(0., 53.3), Step::Cubic([0., 93.3, 40., 93.3, 40., 53.3])];
        let height = f32::from(extent(&shallow, 0.).size.height);
        assert!((height - 30.).abs() < 1e-3, "{height}");
    }

    #[test]
    fn the_area_of_a_stroke_holds_its_sharp_points() {
        let wedge = |degrees: f32| {
            let side = 100. * (degrees / 2.).to_radians().tan();
            [Step::Move(-side, 100.), Step::Line(0., 0.), Step::Line(side, 100.)]
        };
        let long = |degrees: f32| 1. / (degrees / 2.).to_radians().sin();
        let near = |steps: &[Step], limit: f32, expected: f32| {
            let reach = point_reach(steps, limit);
            assert!((reach - expected).abs() < 0.02, "{reach} is not {expected} for {} steps", steps.len());
        };
        for (degrees, expected) in [(60., 4.), (30., 4.), (28., long(28.)), (12., long(12.)), (11., 4.), (0., 4.)] {
            near(&wedge(degrees), 10., expected);
        }
        near(&wedge(12.), 4., 4.);
        near(&wedge(2.), 100., long(2.));
        let [left, tip, right] = wedge(20.);
        near(&[left, tip, tip, right], 10., long(20.));
        let Step::Move(x, y) = left else { panic!() };
        let Step::Line(to, _) = right else { panic!() };
        near(&[Step::Move(0., 0.), right, Step::Line(x, y), Step::Close], 10., long(20.));
        near(&[Step::Move(0., 0.), right, Step::Line(x, y), Step::Line(0., 0.), Step::Close], 10., long(20.));
        near(&[Step::Move(-25., 100.), tip, Step::Line(0., 0.0002), Step::Line(0., 0.0004), Step::Line(-25., 100.)], 10., long(14.036));
        near(&[Step::Move(0., 0.), right, Step::Move(0., 0.), Step::Line(x, y)], 10., 4.);
        near(&[Step::Move(0., 0.), right, Step::Line(x, y), Step::Close, Step::Line(0., 100.)], 10., long(20.));
        for cubic in [[x / 2., y / 2., 0., 0., 0., 0.], [x, y, x / 2., y / 2., 0., 0.], [x, y, 0., 0., 0., 0.], [x, y, x, y, 0., 0.]] {
            near(&[left, Step::Cubic(cubic), Step::Cubic([0., 0., 0., 0., to, 100.])], 10., long(20.));
            near(&[left, Step::Cubic(cubic), Step::Cubic([0., 0., to / 2., 50., to, 100.])], 10., long(20.));
        }
    }

    #[test]
    fn the_area_of_a_random_stroke_holds_all_of_it() {
        let mut seed = 1_u32;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 60) as f32
        };
        let mut pointed = 0;
        for round in 0..5000 {
            let mut stage = Stage { steps: vec![Step::Move(random(), random())], ..Stage::default() };
            for corner in 0..4 {
                stage.steps.push(Step::Line(random(), random()));
                if round % 5 == corner {
                    stage.steps.push(Step::Close);
                }
            }
            let (width, limit) = ([1_f32, 4., 9.][round % 3], [10_f32, 4., 40.][round / 3 % 3]);
            let style = PathStyleKey::Stroke { width: width.to_bits(), cap: 0, join: 0, miter: limit.to_bits() };
            let area = outline(&mut stage, style).unwrap().area;
            let drawn = soft::outline(&stage.steps).unwrap().stroke(&soft::stroke(width, limit, 0, 0, &[], 0.), 1.).unwrap().bounds();
            let drawn = rect(drawn.left(), drawn.top(), drawn.width(), drawn.height());
            assert!(drawn.is_contained_within(&area), "{drawn:?} leaves {area:?} in round {round}");
            pointed += usize::from(point_reach(&stage.steps, limit) > STROKE_REACH);
        }
        assert!(pointed > 1000, "{pointed}");
    }

    #[test]
    fn a_stroke_is_kept_with_its_own_miter_limit() {
        reset();
        begin(rect(0., 0., 100., 100.), 1.);
        let stroke = |limit: Option<f32>, join: u32| {
            loom_path_begin();
            loom_path_move(40., 90.);
            loom_path_line(50., 40.);
            loom_path_line(60., 90.);
            if let Some(limit) = limit {
                loom_path_miter(limit);
            }
            loom_path_stroke(0xff, 4., 0, join);
        };
        for (limit, join) in [(None, 0), (Some(4.), 0), (None, 0), (Some(10.), 0), (None, 1)] {
            stroke(limit, join);
        }
        let scene = end();
        let drawn: Vec<_> = scene.items().iter().map(|item| if let Shape::Path(outline, _) = &item.shape { (outline.key, f32::from(outline.area.top())) } else { panic!() }).collect();
        assert_eq!(drawn[0], drawn[2]);
        assert_eq!(drawn[0], drawn[3]);
        assert_ne!(drawn[0].0, drawn[1].0);
        assert!(drawn[0].1 < 29.7 && drawn[0].1 > 26., "{}", drawn[0].1);
        assert_eq!((drawn[1].1, drawn[4].1), (29., 29.));
        reset();
    }

    #[test]
    fn cells_reach_miters_and_flat_paths() {
        let stops: Vec<Stop> = [0xffffff00_u32, 0xffffffff, 0xffffff00].into_iter().zip([0., 0.5, 1.]).map(|(color, at)| (at, rgba(color).into())).collect();
        let (bounds, area) = (rect(0., 0., 40., 40.), rect(-20., -20., 80., 80.));
        let found = cells(bounds, area, 1., 135., &stops, PATH_CELLS);
        for corner in [(-19.5, -19.5), (59.5, 59.5), (20., 20.)] {
            assert_eq!(at(&found, corner.0, corner.1).len(), 1, "{corner:?}");
        }
        assert_eq!(cells(rect(0., 0., 0., 0.), area, 1., 135., &stops, PATH_CELLS).len(), 1);
    }

    #[test]
    fn a_stop_never_comes_before_the_last_one() {
        let stops: Vec<Stop> = [0xff000080_u32, 0x00ff0080, 0x0000ff80, 0xffffff80].into_iter().zip([0., 0.6, 0.4, 1.]).map(|(color, at)| (at, rgba(color).into())).collect();
        let bounds = rect(0., 0., 50., 50.);
        let found = cells(bounds, bounds, 1., 45., &stops, QUAD_CELLS);
        for i in 0..2500 {
            let (x, y) = ((i % 50) as f32 + 0.5, (i / 50) as f32 + 0.5);
            assert_eq!(at(&found, x, y).len(), 1, "{x}, {y}");
        }
    }

    #[test]
    fn a_frame_holds_a_limited_number_of_specks() {
        let speck = LoomSpeck { x: 10., y: 10., w: 1., h: 1., color: 0xffffffff };
        let specks = vec![speck; MAX_ITEMS - 10];
        reset();
        for _ in 0..2 {
            begin(rect(0., 0., 100., 100.), 1.);
            loom_specks(specks.as_slice().into());
            loom_specks(specks.as_slice().into());
            loom_specks(specks.as_slice().into());
            let scene = end();
            let counts: Vec<_> = scene.items().iter().map(|item| if let Shape::Specks(specks) = &item.shape { specks.len() } else { 0 }).collect();
            assert_eq!(counts, [MAX_ITEMS - 10, 10]);
        }
        reset();
    }

    #[test]
    fn a_reused_buffer_starts_without_specks() {
        let speck = LoomSpeck { x: 10., y: 10., w: 1., h: 1., color: 0xffffffff };
        let specks = vec![speck; MAX_ITEMS - 10];
        let draw = |quads: usize, has_specks: bool| {
            begin(rect(0., 0., 100., 100.), 1.);
            for _ in 0..quads {
                loom_quad(0., 0., 10., 10., 0., 0., 0., 0., 0xffffffff, 0., 0);
            }
            if has_specks {
                loom_specks(specks.as_slice().into());
            }
            end().items().iter().map(|item| if let Shape::Specks(specks) = &item.shape { specks.len() } else { 0 }).sum::<usize>()
        };
        reset();
        for quads in [0, 1, 40] {
            for _ in 0..4 {
                draw(quads, true);
                draw(0, false);
                draw(1, false);
                assert_eq!(draw(quads, true), MAX_ITEMS - 10);
                assert_eq!(draw(quads, true), MAX_ITEMS - 10);
            }
        }
        reset();
    }

    #[test]
    fn specks_outside_the_clip_are_left_out() {
        let speck = |x| LoomSpeck { x, y: 10., w: 1., h: 1., color: 0xffffffff };
        reset();
        begin(rect(0., 0., 100., 100.), 1.);
        loom_specks([speck(-5.), speck(50.), speck(120.)].as_slice().into());
        loom_specks([speck(-5.)].as_slice().into());
        let scene = end();
        let [item] = scene.items() else { panic!("{}", scene.len()) };
        let Shape::Specks(kept) = &item.shape else { panic!() };
        assert_eq!(kept.iter().map(|speck| speck.x).collect::<Vec<_>>(), [50.]);
    }

    fn stage_sample_frame(viewport: Bounds<Pixels>, quads: u32, gradients: u32) -> Scene {
        begin(viewport, 1.);
        for i in 0..quads {
            let y = (i % 600) as f32;
            loom_quad(4., y, 120., 18., 4., 4., 4., 4., 0x242f3dff, 0., 0);
        }
        for i in 0..gradients {
            let y = (i % 600) as f32;
            loom_gradient(135.);
            loom_gradient_stop(0., 0x3390ecff);
            loom_gradient_stop(1., 0x2b5278ff);
            loom_quad(140., y, 180., 24., 8., 8., 8., 8., 0, 1., 0x1e2c3aff);
        }
        end()
    }

    #[test]
    fn double_buffered_scenes_reuse_their_item_and_stop_buffers() {
        reset();
        let viewport = rect(0., 0., 800., 600.);
        let mut shown = Scene::default();
        let mut item_ptrs = Vec::new();
        let mut stop_ptrs = Vec::new();
        for _ in 0..8 {
            let next = stage_sample_frame(viewport, 240, 60);
            item_ptrs.push(next.items().as_ptr() as usize);
            stop_ptrs.push(next.stops().as_ptr() as usize);
            let active = next.clone();
            shown = next;
            drop(active);
        }
        assert_ne!(item_ptrs[0], item_ptrs[1]);
        assert_ne!(stop_ptrs[0], stop_ptrs[1]);
        for frame in 2..8 {
            assert_eq!(item_ptrs[frame], item_ptrs[frame % 2]);
            assert_eq!(stop_ptrs[frame], stop_ptrs[frame % 2]);
        }

        let extra_a = stage_sample_frame(viewport, 32, 4);
        let extra_b = stage_sample_frame(viewport, 32, 4);
        let extra_c = stage_sample_frame(viewport, 32, 4);
        drop(shown);
        drop(extra_a);
        drop(extra_b);
        drop(extra_c);
        STAGE.with_borrow(|s| {
            assert!(s.frame.items.capacity() >= 300);
            assert!(s.spares.len() <= SPARE_ITEM_BUFFERS);
        });

        reset();
        STAGE.with_borrow(|s| {
            assert_eq!(s.frame.items.capacity(), 0);
            assert_eq!(s.frame.stops.capacity(), 0);
            assert!(s.spares.is_empty());
            assert_eq!(s.stops.capacity(), 0);
            assert_eq!(s.low_frames, 0);
            assert_eq!(s.oversized_cap, 0);
        });
    }

    #[test]
    fn sustained_low_usage_shrinks_oversized_buffers_while_brief_dips_keep_capacity() {
        reset();
        let viewport = rect(0., 0., 800., 600.);
        let first = stage_sample_frame(viewport, 2_000, 200);
        let mut shown = stage_sample_frame(viewport, 2_000, 200);
        drop(first);
        let peak_cap = shown.frame.as_ref().unwrap().items.capacity();
        assert!(oversized_items(peak_cap));

        for _ in 0..usize::from(SHRINK_LOW_FRAMES - 1) {
            let next = stage_sample_frame(viewport, 8, 2);
            let active = next.clone();
            shown = next;
            drop(active);
        }
        assert_eq!(shown.frame.as_ref().unwrap().items.capacity(), peak_cap);

        let rebound = stage_sample_frame(viewport, 1_000, 100);
        shown = rebound;
        for _ in 0..usize::from(SHRINK_LOW_FRAMES - 1) {
            let next = stage_sample_frame(viewport, 8, 2);
            let active = next.clone();
            shown = next;
            drop(active);
        }
        assert_eq!(shown.frame.as_ref().unwrap().items.capacity(), peak_cap);

        for _ in 0..2 {
            let next = stage_sample_frame(viewport, 8, 2);
            let active = next.clone();
            shown = next;
            drop(active);
        }
        let shrunk_shown = shown.frame.as_ref().unwrap().items.capacity();
        assert!(shrunk_shown < peak_cap / 4, "shown capacity {shrunk_shown} vs peak {peak_cap}");
        assert!(!oversized_items(shrunk_shown));
        STAGE.with_borrow(|s| {
            assert!(!oversized_items(s.frame.items.capacity()));
            assert!(s.spares.iter().all(|spare| !oversized_items(spare.items.capacity())));
        });
        drop(shown);
        reset();
    }

    #[test]
    fn gradient_stop_scratch_reuses_small_capacity_and_shrinks_after_large_gradients() {
        reset();
        let viewport = rect(0., 0., 400., 300.);
        begin(viewport, 1.);
        loom_gradient(90.);
        loom_gradient_stop(0., 0xff0000ff);
        loom_gradient_stop(1., 0x0000ffff);
        loom_quad(0., 0., 100., 40., 0., 0., 0., 0., 0, 0., 0);
        let small_cap = STAGE.with_borrow(|s| s.stops.capacity());
        assert!((2..=MAX_RETAINED_STOPS).contains(&small_cap));

        loom_gradient(45.);
        for i in 0..120u32 {
            loom_gradient_stop(i as f32 / 119., 0xff0000ff);
        }
        loom_quad(0., 50., 100., 40., 0., 0., 0., 0., 0, 0., 0);
        assert!(STAGE.with_borrow(|s| s.stops.capacity() > MAX_RETAINED_STOPS));

        loom_gradient(90.);
        loom_gradient_stop(0., 0x00ff00ff);
        loom_gradient_stop(1., 0x0000ffff);
        loom_quad(0., 100., 100., 40., 0., 0., 0., 0., 0, 0., 0);
        let shrunk_cap = STAGE.with_borrow(|s| s.stops.capacity());
        assert!((2..=MAX_RETAINED_STOPS).contains(&shrunk_cap));
        let scene = end();
        assert_eq!(scene.len(), 3);
        assert_eq!(scene.stops().len(), 124);
        drop(scene);
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn two_stop_and_multi_stop_gradients_paint_expected_quad_layers() {
        use gpui::{AppContext, Context, IntoElement, Render, Styled, canvas};

        type PaintedLayer = (Bounds<Pixels>, Background, bool);

        let stops = [
            (0., rgba(0xff0000ff).into()),
            (0.5, rgba(0xffff00ff).into()),
            (1., rgba(0x0000ffff).into()),
        ];
        let pair_stops = [
            (0., rgba(0x3390ecff).into()),
            (1., rgba(0x2b5278ff).into()),
        ];
        let calls: Rc<RefCell<Vec<PaintedLayer>>> = Rc::default();
        let recorded = Rc::clone(&calls);

        struct Probe {
            scene: Scene,
            calls: Rc<RefCell<Vec<PaintedLayer>>>,
        }
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let scene = self.scene.clone();
                let calls = Rc::clone(&self.calls);
                canvas(|_, _, _| {}, move |_, _, window, cx| {
                    calls.borrow_mut().clear();
                    for item in scene.items() {
                        if let Shape::Quad(bounds, radii, fill, _, _) = &item.shape {
                            fill.paint(scene.stops(), window, *bounds, *bounds, Some(*radii), |w, bg, bordered| {
                                calls.borrow_mut().push((w.content_mask().bounds, bg, bordered));
                            });
                        }
                    }
                    scene.paint(window, cx);
                })
                .size_full()
            }
        }

        reset();
        let viewport = rect(0., 0., 400., 300.);
        begin(viewport, 1.);
        loom_gradient(135.);
        loom_gradient_stop(0., 0x3390ecff);
        loom_gradient_stop(1., 0x2b5278ff);
        loom_quad(10., 20., 100., 40., 6., 6., 6., 6., 0, 2., 0xffffffff);

        loom_gradient(135.);
        loom_gradient_stop(0., 0xff0000ff);
        loom_gradient_stop(0.5, 0xffff00ff);
        loom_gradient_stop(1., 0x0000ffff);
        loom_quad(10., 80., 100., 40., 0., 0., 0., 0., 0, 2., 0xffffffff);

        loom_gradient(0.);
        loom_gradient_stop(0., 0xff0000ff);
        loom_gradient_stop(0.5, 0xffff00ff);
        loom_gradient_stop(1., 0x0000ffff);
        loom_quad(10., 140., 100., 40., 6., 6., 6., 6., 0, 2., 0xffffffff);
        let scene = end();

        let mut cx = gpui::TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let probe = scene.clone();
        let handle = cx.open_window(size(px(400.), px(300.)), |_, _| Probe { scene: probe, calls: recorded });
        let painted = cx
            .update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                window.painted_quads()
            })
            .unwrap();
        assert!(!painted.is_empty());

        let emitted = calls.take();
        let clear_third = Hsla { a: 0., ..stops[2].1 };
        assert_eq!(
            emitted,
            [
                (viewport, two(135., pair_stops[0], pair_stops[1]), true),
                (viewport, two(135., stops[0], stops[1]), false),
                (viewport, two(135., (0.5, clear_third), stops[2]), true),
                (rect(10., 160., 100., 20.), two(0., stops[0], stops[1]), true),
                (rect(10., 140., 100., 20.), two(0., stops[1], stops[2]), true),
            ]
        );
        drop(cx);
        drop(scene);
        reset();
    }
}

#[cfg(all(test, feature = "capture"))]
mod speck_tests {
    use super::*;
    use gpui::{AppContext, Context, IntoElement, Render, Styled, TestAppContext, canvas};

    struct Shown(Scene);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let scene = self.0.clone();
            canvas(|_, _, _| {}, move |_, _, window: &mut Window, cx: &mut gpui::App| scene.paint(window, cx)).size_full()
        }
    }

    fn pixels(record: impl FnOnce()) -> Vec<u8> {
        reset();
        begin(rect(0., 0., 80., 60.), 1.);
        loom_quad(0., 0., 80., 60., 0., 0., 0., 0., 0x1c2733ff, 0., 0);
        record();
        loom_quad(30., 6., 20., 12., 0., 0., 0., 0., 0x3390ec80, 0., 0);
        shot(end)
    }

    fn shot(stage: impl FnOnce() -> Scene) -> Vec<u8> {
        let system = gpui_platform::current_text_system();
        let mut cx = TestAppContext::builder().with_text_system(system.clone()).with_renderer_factory(gpui_platform::current_headless_renderer).build();
        let window = cx
            .open_headless_window(size(px(80.), px(60.)), |window, cx| {
                text::install(window.text_system().clone());
                text::install_platform(system);
                let scene = stage();
                cx.new(|_| Shown(scene))
            })
            .unwrap();
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        cx.capture_screenshot(window.into()).unwrap().into_bytes()
    }

    #[test]
    fn an_edge_is_rounded_to_the_pixel_of_gpui() {
        let mut cx = TestAppContext::single();
        let window = cx.open_headless_window(size(px(80.), px(60.)), |_, cx| cx.new(|_| gpui::Empty)).unwrap();
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            cx.platform().window(window.into()).unwrap().simulate_scale_factor_change(scale);
            cx.update_window(window.into(), |_, window, _| {
                for (pixel, step) in [-700., -9., -1., 0., 3., 8., 1200.].into_iter().flat_map(|pixel| (-12..=12).map(move |step| (pixel, step))) {
                    let edge = px((pixel + 0.5 + step as f32 / 2048.) / scale);
                    let shown = f32::from(window.pixel_snap(settled_edge(edge, scale))) * scale;
                    assert_eq!(snapped(edge, scale), shown.round(), "{edge:?} at scale {scale}");
                }
            })
            .unwrap();
        }
    }

    #[test]
    fn clip_run_end_groups_adjacent_equal_clips() {
        let a = rect(0., 0., 100., 100.);
        let b = rect(10., 10., 40., 40.);
        let make = |clip| Item {
            clip,
            shape: Shape::Quad(clip, Corners::default(), Fill::Solid(rgba(0xffffffff).into()), Edges::default(), rgba(0).into()),
            curve: CornerCurve::Circular,
        };
        let items = vec![make(a), make(a), make(b), make(b), make(b), make(a)];
        let mut runs = Vec::new();
        let mut i = 0;
        while i < items.len() {
            let end = clip_run_end(&items, i);
            runs.push((i..end, items[i].clip));
            i = end;
        }
        assert_eq!(runs, vec![(0..2, a), (2..5, b), (5..6, a)]);
    }

    #[test]
    fn a_zoom_ends_with_a_frame_of_the_exact_size() {
        let last = |scales: &[f32], single: bool| {
            shot(|| {
                text::reset();
                reset();
                text::loom_text_begin();
                text::loom_text_span(c"Zoom".into(), c".SystemUIFont".into(), 20., 400., 0, 0xffffffff, 0., 0.);
                text::loom_text_line(0, u32::MAX, false, 0, 0);
                let id = text::loom_text_end();
                if single {
                    expect_single_frame();
                }
                let frames = scales.iter().map(|&scale| {
                    begin(rect(0., 0., 80., 60.), 1.);
                    loom_text_paint(id, 0, 4., 40., scale, 1., false, 0);
                    end()
                });
                frames.last().unwrap()
            })
        };
        let exact = last(&[0.9345], true);
        assert!(last(&[0.9, 0.9345], false) != exact);
        assert!(last(&[0.9, 0.9345, 0.9345], false) == exact);
        text::reset();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_zooming_text_looks_the_same_in_a_view_that_is_cut_or_fades() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum View {
            Open,
            Cut,
            Fading,
        }
        let last = |scales: &[f32], view: View| {
            shot(|| {
                text::reset();
                reset();
                crate::desktop::glass::set_window_effects(false);
                text::loom_text_begin();
                text::loom_text_span(c"Zo\u{1f44b}".into(), c".SystemUIFont".into(), 20., 400., 0, 0xffffffff, 0., 0.);
                text::loom_text_line(0, u32::MAX, false, 0, 0);
                let id = text::loom_text_end();
                let mut scene = Scene::default();
                for &scale in scales {
                    begin(rect(0., 0., 80., 60.), 2.);
                    loom_quad(0., 0., 80., 60., 0., 0., 0., 0., 0x1c2733ff, 0., 0);
                    loom_quad(0., 0., 36., 60., 0., 0., 0., 0., 0x203a50ff, 0., 0);
                    match view {
                        View::Open => {}
                        View::Cut => layer::loom_round_begin(),
                        View::Fading => assert!(layer::loom_fade_begin()),
                    }
                    loom_quad(20., 34., 40., 18., 0., 0., 0., 0., 0x3390ecff, 0., 0);
                    loom_text_paint(id, 0, 20., 40., scale, 1., false, 0);
                    match view {
                        View::Open => {}
                        View::Cut => layer::loom_round_end(0., 0., 80., 60., 28., 28., 28., 28., true),
                        View::Fading => assert!(layer::loom_fade_end(0.998)),
                    }
                    scene = end();
                }
                assert_eq!(scene.items().iter().any(|item| matches!(item.shape, Shape::Image(_))), view != View::Open);
                scene
            })
        };
        let gap = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        for scales in [&[0.8, 0.82][..], &[0.8, 0.9345], &[0.8, 0.9345, 0.9345], &[1., 1.11], &[1.2, 1.1723]] {
            let open = last(scales, View::Open);
            for view in [View::Cut, View::Fading] {
                let gap = gap(&last(scales, view), &open);
                assert!(gap <= 3, "{view:?} at {scales:?}: {gap}");
            }
        }
        assert!(gap(&last(&[0.8, 0.9345], View::Open), &last(&[0.8, 0.9345, 0.9345], View::Open)) > 3);
        text::reset();
    }

    #[test]
    fn only_a_path_the_window_draws_gets_its_contours() {
        let shape = |x: f32| {
            loom_path_begin();
            loom_path_move(x, 6.);
            loom_path_line(x + 24., 14.);
            loom_path_line(x + 8., 40.);
            loom_path_close();
            loom_path_fill(0x33cc66ff, false);
        };
        let traced = || stage(|s| s.paths.iter().flatten().flatten().map(|cached| cached.outline.contours.path.get().is_some()).collect::<Vec<_>>());
        pixels(|| {
            shape(4.);
            assert_eq!(traced(), [false]);
        });
        assert_eq!(traced(), [true]);
        pixels(|| {
            soft::loom_blur_begin();
            shape(4.);
            shape(20.);
            assert!(soft::loom_blur_end(2.));
        });
        assert_eq!(traced(), [false, false]);
    }

    #[test]
    fn specks_look_like_single_quads() {
        let specks: Vec<_> = (0..400u32).map(|i| {
            let at = |k: u32| (i * k % 977) as f32 / 977.;
            LoomSpeck { x: at(331) * 90. - 5., y: at(613) * 40., w: 0.4 + at(89), h: 0.4 + at(89), color: 0xffffff00 | (i * 7 % 256) }
        }).collect();
        let single = || for s in &specks {
            loom_quad(s.x, s.y, s.w, s.h, 0., 0., 0., 0., s.color, 0., 0);
        };
        let batch = || loom_specks(specks.as_slice().into());
        let faded = |record: &dyn Fn()| pixels(|| {
            let fades = layer::loom_fade_begin();
            record();
            assert!(!fades || layer::loom_fade_end(0.5));
        });
        let shown = pixels(single);
        assert_eq!(pixels(batch), shown);
        assert_ne!(pixels(|| {}), shown);
        assert_eq!(faded(&batch), faded(&single));
    }

    #[test]
    fn full_viewport_opaque_layer_skips_occluded_prefix_and_respects_blends() {
        use gpui::{BgraImage, ImageFrame, RenderImage};
        use std::{sync::Arc, time::Duration};
        let _guard = crate::desktop::media::tests::exclusive();
        let viewport = rect(0., 0., 100., 80.);
        let opaque = Arc::new(RenderImage::from_frames([ImageFrame {
            image: BgraImage::from_premultiplied_bgra(10, 10, vec![255u8; 10 * 10 * 4]).unwrap(),
            delay: Duration::ZERO,
        }]));

        reset();
        begin(viewport, 1.);
        loom_quad(0., 0., 100., 80., 0., 0., 0., 0., 0x112233ff, 0., 0);
        loom_quad(10., 10., 40., 30., 0., 0., 0., 0., 0x445566ff, 0., 0);
        image(media::Draw::whole(viewport, Arc::clone(&opaque)));
        loom_quad(20., 20., 20., 20., 0., 0., 0., 0., 0xffffffff, 0., 0);
        let scene = end();
        let tail = visible_tail(scene.items(), viewport, 1.);
        assert_eq!(tail.len(), 2);

        reset();
        begin(viewport, 1.);
        loom_quad(0., 0., 100., 80., 0., 0., 0., 0., 0x112233ff, 0., 0);
        image(media::Draw::whole(viewport, Arc::clone(&opaque)));
        loom_blend(1, false);
        loom_quad(20., 20., 20., 20., 0., 0., 0., 0., 0xffffffff, 0., 0);
        let blended = end();
        assert_eq!(visible_tail(blended.items(), viewport, 1.).len(), blended.items().len());

        let page = || image(media::Draw::whole(viewport, Arc::clone(&opaque)));
        let crossed = || {
            layer::loom_fade_begin();
            page();
            layer::loom_fade_begin();
            loom_quad(20., 20., 20., 20., 0., 0., 0., 0., 0xffffffff, 0., 0);
            assert!(layer::loom_cross_end(0.5));
        };
        let rounded = || {
            layer::loom_round_begin();
            page();
            layer::loom_round_end(0., 0., 100., 80., 12., 12., 12., 12., false);
        };
        for (name, draw) in [("crossed", &crossed as &dyn Fn()), ("rounded", &rounded)] {
            reset();
            begin(viewport, 1.);
            loom_quad(0., 0., 50., 80., 0., 0., 0., 0., 0x112233ff, 0., 0);
            draw();
            let scene = end();
            assert!(scene.items().len() > 5, "{name}");
            assert_eq!(visible_tail(scene.items(), viewport, 1.).len(), scene.items().len(), "{name}");
        }
        reset();
    }
}
