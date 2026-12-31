#[path = "glass_wave.rs"]
mod glass_wave;
#[path = "glass_tabs.rs"]
mod glass_tabs;
pub(super) use glass_tabs::segment_label;
#[path = "tab_marker.rs"]
mod tab_marker;
#[path = "group_glass.rs"]
mod group_glass;
#[path = "slider_fill.rs"]
mod slider_fill;
#[path = "document_fill.rs"]
mod document_fill;
#[path = "baked_glass.rs"]
mod baked_glass;
#[path = "segment_titles.rs"]
mod segment_titles;
#[path = "row_labels.rs"]
mod row_labels;
use super::super as host;
use super::swap_groups::Marks;
use super::{
    Batch, BoxShape, Command as Draw, DisplayList, Error, Frame, Gradient, GradientPicture, Layer, Path,
    PathStyle, Picture, Quad, RoundedRect, Shadow, TableRange, layer, placement, runtime_batch,
    stage,
};
use loom_render::{
    Kind,
    page_images::ImageAsset,
    drawing::{
        self, BackdropFilter, Cap, Cover, Effect, GlassStyle, GradientShape, Join, MaskBand, MaskKind, MaskOperand,
        Mixing, Replicas, Scene, Shell, Step, Stroke, effect_reach,
    },
};
use loom_render::{
    border::{Border, BorderDrawing},
    extent::path_bounds,
    geometry::{Affine, Edges},
    list::ColorStop,
    placement::{ImageDrawing, Placement},
    runtime::{Bindings, DisplayLayer, Op, PageLayout, Rgba, RuntimeFrame, packed},
    scene_content::FieldLabels,
    scroll_bend::ScrollBend,
    stroke::{Stroke as Outline, StrokeOutlines, Trim},
    turns::{Place, Projection, Tilt, even, turned_scale, uniform},
};

const BLACK: Rgba = [0., 0., 0., 1.];
const SOFT_LIGHT: u32 = 8;

pub(super) struct Sweep {
    pub record: std::rc::Rc<host::Frame>,
    pub clips: Vec<gpui::Bounds<gpui::Pixels>>,
    pub first: Option<std::mem::Discriminant<host::Shape>>,
    operand: MaskOperand,
    width: f64,
    area: Frame,
    is_wide: bool,
    by: f64,
    from: f64,
}

impl Sweep {
    pub(super) fn band(&self, time: f64) -> Option<MaskBand> {
        self.operand.at(self.width, time)
    }

    pub(super) fn strips(&self, band: Option<MaskBand>, size: f64, [x, y]: [f64; 2]) -> Vec<(Frame, f64)> {
        let Some(band) = band else { return Vec::new() };
        let (scale, whole) = stage(|s| (f64::from(s.scale).max(1.), s.clips.first().map_or(0., |c| f64::from(c.right()))));
        let Frame { x: left, y: top, width, height } = self.area;
        let mut area = Edges::frame(Frame { x: left * size + x, y: top * size + y, width: width * size, height: height * size });
        if self.is_wide {
            area.left = area.left.min(0.);
            area.right = area.right.max(whole);
        }
        loom_render::mask_strips::cut(band, area, scale, [self.by * size, self.from * size + x])
    }
}

use loom_render::glass::FADE_LEVELS;

const FIRST_PROGRAM: u32 = 1 << 16;

#[derive(Clone, Copy)]
struct Canvas {
    t: Affine,
    alpha: f64,
    flat: bool,
    mixing: bool,
    shifted: bool,
    transformed: Option<u32>,
    refused: Option<u32>,
}

#[derive(Default)]
struct Look {
    own: u32,
    origin: [f64; 2],
    mix: Option<Mixing>,
    picture: Option<(usize, Canvas)>,
    blur: f64,
    fades: bool,
    deep: Option<Tilt>,
}

#[path = "desktop_lens.rs"]
mod desktop_lens;
pub(in super::super) use desktop_lens::Press;
#[path = "kept_walk.rs"]
mod kept_walk;
pub(super) use kept_walk::{KeptWalk, Rows, note};
#[path = "scroll_edge.rs"]
mod scroll_edge;
pub(super) use scroll_edge::Bending;

pub(in super::super) struct ParticleStep {
    playing: drawing::Playing,
    start: f64,
    canvas: Canvas,
    asset: Option<ImageAsset>,
    between: bool,
    clips: Box<[RoundedRect]>,
}

impl ParticleStep {
    pub(in super::super) fn bounds(&self) -> gpui::Bounds<gpui::Pixels> {
        let image = self.asset.as_ref().map(|asset| [asset.size.width, asset.size.height]);
        let area = match &self.playing {
            drawing::Playing::Particles(particles) => particles.bounds(image),
            drawing::Playing::Shimmer(shimmer) => shimmer.shell().frame,
            drawing::Playing::Leaf(leaf) => leaf.reach(),
        };
        let [x, y, w, h] = placement(self.canvas.t.bounds(area));
        host::rect(x, y, w, h)
    }

    pub(in super::super) fn fixed_image(&self) -> bool {
        self.asset.is_some() && matches!(&self.playing, drawing::Playing::Particles(particles) if particles.constant_tint())
    }

    #[cfg(target_os = "android")]
    pub(in super::super) fn rests_with_particles(&self) -> bool {
        matches!(self.playing, drawing::Playing::Particles(_))
    }

    pub(in super::super) fn paint(&self, time: f64, by: gpui::Point<gpui::Pixels>, image: &crate::desktop::media::Draw, window: &mut gpui::Window) {
        let (Some(asset), drawing::Playing::Particles(particles)) = (&self.asset, &self.playing) else { return };
        let mut t = self.canvas.t;
        t.tx += f64::from(by.x);
        t.ty += f64::from(by.y);
        let mut count = 0;
        particles.sample(time - self.start, |[x, y], scale, _, _, color| {
            let (width, height) = (asset.size.width * scale, asset.size.height * scale);
            let frame = Frame { x: x - width / 2., y: y - height / 2., width, height };
            let [x, y, w, h] = placement(t.bounds(frame));
            let bounds = host::rect(x, y, w, h);
            crate::desktop::media::Draw { bounds, image: bounds, opacity: color[3] as f32, ..image.clone() }.paint(window);
            count += 1;
            true
        });
        host::PAINTED.set(host::PAINTED.get() + count);
    }

    pub(in super::super) fn play(&self, time: f64, by: gpui::Point<gpui::Pixels>) -> f64 {
        let mut canvas = self.canvas;
        canvas.t.tx += f64::from(by.x);
        canvas.t.ty += f64::from(by.y);
        let mut batch = Batch::new(DisplayList::default(), false);
        let particles = match &self.playing {
            drawing::Playing::Particles(particles) => particles,
            drawing::Playing::Shimmer(shimmer) if self.clips.is_empty() => return self.shine(shimmer, &mut batch, canvas, time).unwrap_or(-1.),
            drawing::Playing::Leaf(leaf) if self.clips.is_empty() => return self.leaf(leaf, &mut batch, canvas, time).unwrap_or(-1.),
            cut => {
                batch.depth = self.clips.len();
                batch.clips[..batch.depth].copy_from_slice(&self.clips);
                return host::part::carried(by, || match cut {
                    drawing::Playing::Shimmer(shimmer) => self.shine(shimmer, &mut batch, self.canvas, time),
                    drawing::Playing::Leaf(leaf) => self.leaf(leaf, &mut batch, self.canvas, time),
                    drawing::Playing::Particles(_) => Err(Error::Geometry),
                }.unwrap_or(-1.));
            }
        };
        let picture = self.asset.as_ref().map(|asset| (asset, asset.size));
        particles.sample(time - self.start, |spot, scale, side, tint, color| {
            Painter::spark(&mut batch, canvas, picture, spot, scale, side, tint, color).is_ok()
        }).unwrap_or(-1.)
    }

    fn leaf(&self, leaf: &drawing::LeafLoop, batch: &mut Batch<'_>, canvas: Canvas, time: f64) -> Result<f64, Error> {
        let drawing::Leaf { offset: [x, y], opacity, step, path, wait } = leaf.sample(time - self.start).ok_or(Error::Geometry)?;
        let canvas = Canvas { t: moved(x, y).then(canvas.t), alpha: canvas.alpha * opacity, ..canvas };
        if canvas.alpha <= 0.001 { return Ok(wait); }
        match (step, path) {
            (Step::Fill { shell, color }, _) => {
                let between = self.between && loom_render::clip::off_grid(canvas.t.bounds(shell.frame), stage(|s| f64::from(s.scale)));
                solid(batch, canvas, shell, color, between)?;
            }
            (Step::Path { frame, fill, even_odd, stroke, .. }, Some(text)) => {
                with_path(drawing::Outline::Text(&text), [0.; 2], frame, false, |place, verbs, points| {
                    let (t, scale) = (place.then(canvas.t), canvas.t.magnitude());
                    let ink = |color: Option<Rgba>| color.map(|color| packed(color, canvas.alpha)).filter(|color| color & 255 != 0);
                    if let Some(color) = ink(fill) {
                        batch.path_direct(verbs, points, &[], t, PathStyle::Fill { even_odd }, color, 1., scale as f32);
                    }
                    if let Some(line) = stroke.filter(|line| line.width > 0.) && let Some(color) = ink(Some(line.color)) {
                        let width = (f64::from(line.width as f32) * scale) as f32;
                        let style = PathStyle::Stroke { width, miter: 10., cap: cap(line.cap), join: join(line.join), dash: TableRange::default() };
                        let first = stage(|s| s.frame.items.len());
                        batch.path_direct(verbs, points, &[], t, style, color, 1., scale as f32);
                        if batch.keeps_wholes {
                            super::exit_groups::keep_line(batch, first, (verbs, points, &[]), (place.magnitude(), scale as f32), t);
                        }
                    }
                });
            }
            _ => return Err(Error::Geometry),
        }
        Ok(wait)
    }

    fn shine(&self, shimmer: &drawing::ShimmerLoop, batch: &mut Batch<'_>, canvas: Canvas, time: f64) -> Result<f64, Error> {
        #[cfg(test)]
        super::LIGHT_DRAWS.set(super::LIGHT_DRAWS.get() + 1);
        let mut drawn = Ok(());
        let wait = shimmer.sample(time - self.start, |clip, angle, colors| {
            let stops: Vec<_> = colors.iter().map(|&(at, color)| ColorStop { at: at as f32, color: packed(color, canvas.alpha) }).collect();
            let shade = |batch: &mut Batch<'_>| linear(batch, canvas, shape(shimmer.shell()), angle, &stops, self.between);
            let shown = match clip {
                Some(frame) => clipped(batch, canvas, BoxShape { frame, ..Default::default() }, shade),
                None => shade(batch),
            };
            drawn = drawn.and(shown);
        });
        drawn.map(|()| wait)
    }
}

struct Painter<'a> {
    page_cuts: std::collections::VecDeque<(usize, u16)>,
    hosted_part: Option<loom_render::planes::Part<'a>>,
    joined: Vec<usize>,
    scene: &'a Scene,
    frame: RuntimeFrame<'a>,
    layout: Option<&'a PageLayout>,
    fields: FieldLabels,
    particle_turns: loom_render::page_images::ParticleTurns,
    last_picture: Option<usize>,
    border: BorderDrawing,
    outlines: StrokeOutlines,
    anchors: loom_render::scene_strokes::AnchoredPaths,
    swap: usize,
    fades: Option<Vec<(usize, usize)>>,
    departing: Vec<bool>,
    image_blur: Option<(u32, f64)>,
    blurs: usize,
    slides: bool,
    is_settling: bool,
    text: Option<u32>,
    masked_by_keyframes: Option<u32>,
    tab_pass: Option<tab_marker::Pass>,
    mixed_fill: Option<(u32, host::Blend)>,
}

struct MovingMask {
    region: Shell,
    origin: [f64; 2],
    inverted: bool,
}

pub(super) struct Trace {
    pub(super) verbs: Vec<u8>,
    pub(super) points: Vec<f32>,
    bounds: Frame,
}

pub(super) fn page(
    batch: &mut Batch<'_>,
    frame: RuntimeFrame<'_>,
    scene: &Scene,
    t: Affine,
    alpha: f64,
) -> Result<(), Error> {
    page_part(batch, frame, scene, t, alpha, None)
}

pub(super) fn page_part(
    batch: &mut Batch<'_>,
    frame: RuntimeFrame<'_>,
    scene: &Scene,
    t: Affine,
    alpha: f64,
    part: Option<loom_render::planes::Part<'_>>,
) -> Result<(), Error> {
    if !scene.is_complete() || scene.commands.len() > super::MAX_COMMANDS {
        return Err(Error::Limit);
    }
    let (mut painter, mut canvas) = Painter::new(frame, scene, t, alpha)?;
    painter.hosted_part = part;
    if batch.hosted_depth == 0 {
        painter.page_cuts = host::navigation::boundaries(frame.resources.layout(), scene.commands[..scene.body()].iter().map(|c| c.element));
    }
    let shown = if batch.hosted_depth == 0 { batch.part } else { part };
    batch.window_tracks = batch.window_tracks.map(|n| n + match shown {
        None => scene.picture_turn_commands().len() + scene.fade_commands().len(),
        Some(part) => scene.picture_turn_commands().chain(scene.fade_commands()).filter(|&at| part.passes(at, scene.commands[at].step).is_none()).count(),
    });
    canvas.flat = batch.pose.flat;
    if !batch.draws_content() {
        painter.departing.clear();
    }
    super::exit_groups::walk(batch, scene, 0..scene.body() - scene.airborne, canvas.alpha, |batch, range| painter.walk(batch, range, canvas))?;
    if batch.hosted_depth == 0 {
        for (drawn, &(_, picture)) in painter.departing.iter().zip(frame.resources.departing_before()) {
            if !*drawn {
                batch.departing(picture)?;
            }
        }
    }
    Ok(())
}

pub(super) fn airborne(batch: &mut Batch<'_>, frame: RuntimeFrame<'_>, t: Affine) -> Result<(), Error> {
    if let Some(scene) = frame.display.drawing().filter(|s| s.airborne > 0) {
        posed(batch, [0.; 2], t, batch.pose.alpha, |batch, place, alpha| {
            let (mut painter, mut canvas) = Painter::new(frame, scene, place, alpha)?;
            canvas.flat = batch.pose.flat;
            let outer = std::mem::replace(&mut batch.exit_space, place);
            let result = super::exit_groups::walk(batch, scene, scene.body() - scene.airborne..scene.body(), canvas.alpha, |batch, range| painter.walk(batch, range, canvas));
            batch.exit_space = outer;
            result
        })?;
    }
    if batch.hosted_depth == 0 && !batch.airborne.is_empty() {
        for (path, origin) in std::mem::take(&mut batch.airborne) {
            let child = path.into_iter().try_fold(frame, |page, instance| page.hosted(instance).ok_or(Error::Index))?;
            batch.hosted_depth += 1;
            let result = airborne(batch, child, origin);
            batch.hosted_depth -= 1;
            result?;
        }
    }
    Ok(())
}

pub(super) fn front(
    batch: &mut Batch<'_>,
    frame: RuntimeFrame<'_>,
    scene: &Scene,
    t: Affine,
    alpha: f64,
) -> Result<(), Error> {
    if scene.front == 0 {
        return Ok(());
    }
    let (mut painter, mut canvas) = Painter::new(frame, scene, t, alpha)?;
    canvas.flat = batch.pose.flat;
    painter.walk(batch, scene.body()..scene.commands.len(), canvas)
}

fn scaled(size: f64) -> Affine {
    Affine {
        a: size,
        d: size,
        ..Affine::IDENTITY
    }
}

fn moved(x: f64, y: f64) -> Affine {
    Affine {
        tx: x,
        ty: y,
        ..Affine::IDENTITY
    }
}

fn placed(t: drawing::Affine) -> Affine {
    Affine {
        a: t.a,
        b: t.b,
        c: t.c,
        d: t.d,
        tx: t.tx,
        ty: t.ty,
    }
}

fn shape(shell: Shell) -> BoxShape {
    BoxShape {
        frame: shell.frame,
        radii: shell.radii.map(|r| r.max(0.) as f32),
        smooth: shell.smooth,
    }
}

fn cap(cap: Cap) -> u32 {
    match cap {
        Cap::Butt => 0,
        Cap::Round => 1,
        Cap::Square => 2,
    }
}

fn join(join: Join) -> u32 {
    match join {
        Join::Miter => 0,
        Join::Round => 1,
        Join::Bevel => 2,
    }
}

const MAX_PARSED_PATHS: usize = 256;
const MAX_PARSED_BYTES: usize = 5 * 1024;

struct ParsedEntry {
    text: Box<str>,
    offset: [u64; 2],
    trace: Option<std::rc::Rc<Trace>>,
}

#[derive(Default)]
struct ParsedCache {
    map: std::collections::HashMap<u64, ParsedEntry>,
    order: std::collections::VecDeque<u64>,
}

thread_local! {
    static PARSED: std::cell::RefCell<ParsedCache> = std::cell::RefCell::default();
}

fn parsed_key(text: &str, offset: [u64; 2]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    offset.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
thread_local! {
    pub(super) static BLEND_CAPTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    pub(super) static MEDIA_DRAWS: std::cell::RefCell<Option<Vec<(bool, f64, f64)>>> = const { std::cell::RefCell::new(None) };
    static MEASURED_PATHS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn media_fade(opacity: f64) {
    MEDIA_DRAWS.with_borrow_mut(|draws| {
        if let Some(draws) = draws {
            for (_, _, fade) in draws {
                *fade *= opacity;
            }
        }
    });
}

pub(super) fn build_trace(data: drawing::Outline<'_>, offset: [f64; 2]) -> Option<std::rc::Rc<Trace>> {
    let path = loom_render::scene_strokes::path_prefix(data)?;
    let points = loom_render::scene_strokes::placed_points(&path.points, offset);
    #[cfg(test)]
    MEASURED_PATHS.set(MEASURED_PATHS.get() + 1);
    let bounds = path_bounds(&path.verbs, &points, Affine::IDENTITY, true).ok()??;
    Some(std::rc::Rc::new(Trace {
        verbs: path.verbs,
        points,
        bounds,
    }))
}

fn parsed(data: drawing::Outline<'_>, offset: [f64; 2]) -> Option<std::rc::Rc<Trace>> {
    if let drawing::Outline::Text(text) = data
        && text.len() <= MAX_PARSED_BYTES
    {
        let offset_bits = [
            if offset[0] == 0. { 0 } else { offset[0].to_bits() },
            if offset[1] == 0. { 0 } else { offset[1].to_bits() },
        ];
        let key = parsed_key(text, offset_bits);
        let hit = PARSED.with_borrow(|cache| {
            cache
                .map
                .get(&key)
                .filter(|entry| entry.text.as_ref() == text && entry.offset == offset_bits)
                .map(|entry| entry.trace.clone())
        });
        if let Some(found) = hit {
            return found;
        }
        let built = build_trace(data, offset);
        PARSED.with_borrow_mut(|cache| {
            if !cache.map.contains_key(&key) {
                while cache.order.len() >= MAX_PARSED_PATHS {
                    if let Some(old) = cache.order.pop_front() {
                        cache.map.remove(&old);
                    }
                }
                cache.order.push_back(key);
            }
            cache.map.insert(
                key,
                ParsedEntry {
                    text: text.into(),
                    offset: offset_bits,
                    trace: built.clone(),
                },
            );
        });
        return built;
    }
    build_trace(data, offset)
}

pub(super) fn trimmed(verbs: &[u8], points: &[f32], [start, end]: [f64; 2], (dash, phase): (&[f64], f64), inner: f64) -> Result<Outline, Error> {
    let mut traced = Outline::default();
    let trim = Trim { start, end, dash: &dash[..dash.len().min(32)], phase, scale: if inner > 0. { 1. / inner } else { 1. } };
    StrokeOutlines::with_cached(|outlines| outlines.trace(verbs, points, trim, &mut traced))?;
    for dash in &mut traced.dashes {
        *dash = (f64::from(*dash) * inner) as f32;
    }
    Ok(traced)
}

fn with_path<R>(
    data: drawing::Outline<'_>,
    offset: [f64; 2],
    frame: Frame,
    fits: bool,
    draw: impl FnOnce(Affine, &[u8], &[f32]) -> R,
) -> Option<R> {
    if !fits && let drawing::Outline::Drawn { verbs, points, .. } = data {
        let placed = loom_render::scene_strokes::original_points(verbs, points, offset)?;
        return Some(draw(moved(frame.x, frame.y), verbs, &placed));
    }
    let trace = parsed(data, offset)?;
    let place = if fits { fitted(trace.bounds, frame) } else { moved(frame.x, frame.y) };
    Some(draw(place, &trace.verbs, &trace.points))
}

#[test]
fn original_paths_borrow_their_commands_and_only_fitted_paths_measure_bounds() {
    let verbs = [0, 3];
    let points = [[0., 0.], [0., 12.], [12., 12.], [12., 0.]];
    let data = drawing::Outline::Drawn { verbs: &verbs, points: &points, whole: true };
    let frame = Frame { x: 2., y: 3., width: 24., height: 18. };
    for fits in [false, true] {
        MEASURED_PATHS.set(0);
        with_path(data, [0.; 2], frame, fits, |place, commands, coordinates| {
            assert_eq!(commands, verbs);
            assert_eq!(place.apply(12., 9.), if fits { (26., 21.) } else { (14., 12.) });
            assert_eq!(coordinates, [0., 0., 0., 12., 12., 12., 12., 0.]);
        }).unwrap();
        assert_eq!(MEASURED_PATHS.get(), usize::from(fits));
    }
}

#[test]
fn long_unchanged_paths_are_measured_only_once() {
    let text = format!("M0 0 L0 0 {}M240 14", "L4.2 9.6 ".repeat(461));
    let measure = || parsed(drawing::Outline::Text(&text), [0.; 2]).unwrap();
    let first = measure();
    let rebuilt = (0..120).filter(|_| !std::rc::Rc::ptr_eq(&first, &measure())).count();
    assert_eq!(rebuilt, 0);
}

fn fitted(bounds: Frame, frame: Frame) -> Affine {
    let [w, h] = [bounds.width, bounds.height];
    if !(w > 0. || h > 0.) || !(frame.width > 0. && frame.height > 0.) {
        return moved(frame.x, frame.y);
    }
    let along = |size: f64, whole: f64| {
        if size > 0. {
            whole / size
        } else {
            f64::INFINITY
        }
    };
    let k = along(w, frame.width).min(along(h, frame.height));
    moved(-bounds.x, -bounds.y)
        .then(scaled(k))
        .then(moved(
            (frame.width - w * k) / 2.,
            (frame.height - h * k) / 2.,
        ))
        .then(moved(frame.x, frame.y))
}

fn list(
    batch: &mut Batch<'_>,
    canvas: Canvas,
    list: DisplayList<'_>,
    opacity: f64,
) -> Result<(), Error> {
    let exact = (canvas.t != Affine::IDENTITY || list.quads.iter().any(|q| q.shape.needs_contour()))
        .then_some(canvas.t);
    runtime_batch::drawing(batch, list, opacity, exact)
}

fn linear(batch: &mut Batch<'_>, canvas: Canvas, shape: BoxShape, angle: f64, stops: &[ColorStop], between: bool) -> Result<(), Error> {
    let range = TableRange { start: 0, count: stops.len() as u32 };
    let quad = Quad { shape, gradient: Some(Gradient { angle: angle as f32, stops: range }), ..Default::default() };
    if between {
        super::transform::contour(quad, 0., canvas.t);
        host::loom_gradient(angle as f32);
        for stop in stops {
            host::loom_gradient_stop(stop.at, stop.color);
        }
        host::loom_path_fill(0, false);
        return Ok(());
    }
    list(batch, canvas, DisplayList { commands: &[Draw::Quad(0)], quads: &[quad], stops, ..Default::default() }, 1.)
}

fn fill(batch: &mut Batch<'_>, canvas: Canvas, shape: BoxShape, color: Rgba) -> Result<(), Error> {
    let color = packed(color, canvas.alpha);
    if shape.frame.width <= 0. || shape.frame.height <= 0. || color & 255 == 0 {
        return Ok(());
    }
    if !shape.valid() {
        return Err(Error::Geometry);
    }
    batch.spend(1)?;
    let quad = Quad {
        shape,
        color,
        ..Default::default()
    };
    if canvas.t != Affine::IDENTITY || quad.shape.needs_contour() {
        batch.exact_quad(quad, canvas.t, 1.)
    } else {
        stage(|s| batch.quad(s, quad, 1.))
    }
}

fn solid(batch: &mut Batch<'_>, canvas: Canvas, shell: Shell, color: Rgba, between: bool) -> Result<(), Error> {
    if !between {
        return fill(batch, canvas, shape(shell), color);
    }
    let color = packed(color, canvas.alpha);
    if color & 255 != 0 && shell.frame.width > 0. && shell.frame.height > 0. {
        let quad = Quad { shape: shape(shell), color, ..Default::default() };
        super::transform::contour(quad, 0., canvas.t);
        host::loom_path_fill(color, false);
    }
    Ok(())
}

fn visible(batch: &Batch<'_>) -> Edges {
    let (window, scale) = stage(|s| (s.clips.last().copied(), f64::from(s.scale)));
    let window = window.map_or(Edges { left: 0., top: 0., right: 0., bottom: 0. }, |clip| {
        let [x, y, width, height] = [clip.origin.x, clip.origin.y, clip.size.width, clip.size.height].map(|v| f64::from(f32::from(v)));
        Edges::frame(Frame { x, y, width, height })
    });
    batch.clips[..batch.depth].iter().fold(window, |seen, clip| seen.intersect(Edges::frame(clip.points(scale).frame)))
}

fn unclipped<T>(batch: &mut Batch<'_>, body: impl FnOnce(&mut Batch<'_>) -> T) -> T {
    let depth = std::mem::take(&mut batch.depth);
    if depth == 0 {
        let result = body(batch);
        batch.depth = 0;
        return result;
    }
    let clips = batch.clips;
    let result = body(batch);
    (batch.clips, batch.depth) = (clips, depth);
    result
}

fn grouped(batch: &mut Batch<'_>, area: Frame, clears: bool) -> Option<()> {
    super::exit_groups::open(batch, Affine::IDENTITY, Shell { frame: area, radii: [0.; 4], smooth: false }, true);
    let scale = stage(|s| f64::from(s.scale));
    let area = Edges::frame(area).device(scale, false);
    host::loom_group_begin(
        ((area.left - 1.) / scale) as f32,
        ((area.top - 1.) / scale) as f32,
        ((area.right - area.left + 2.) / scale) as f32,
        ((area.bottom - area.top + 2.) / scale) as f32,
        clears,
    )
    .then_some(())
}

fn seen(batch: &Batch<'_>, canvas: Canvas, shell: Shell) -> BoxShape {
    let mut own = shape(shell);
    let magnitude = canvas.t.magnitude();
    own.frame = canvas.t.bounds(own.frame);
    own.radii = own.radii.map(|r| (f64::from(r) * magnitude) as f32);
    if batch.depth != 0 {
        let scale = stage(|s| f64::from(s.scale));
        own = own.clipped(&batch.clips[..batch.depth], scale);
    }
    own
}

fn clipped(
    batch: &mut Batch<'_>,
    canvas: Canvas,
    mut shape: BoxShape,
    body: impl FnOnce(&mut Batch<'_>) -> Result<(), Error>,
) -> Result<(), Error> {
    shape.frame = canvas.t.bounds(shape.frame);
    if shape.radii == [0.; 4] {
        let [x, y, w, h] = placement(shape.frame);
        host::loom_clip_push(x, y, w, h);
        if !batch.keeps_wholes {
            let result = body(batch);
            host::loom_clip_pop();
            return result;
        }
        let (level, outer) = (stage(|s| s.clips.len()), batch.opened.take());
        batch.opened = Some(std::rc::Rc::new(super::exit_groups::Opened { level, area: host::rect(x, y, w, h), outer: outer.clone() }));
        let result = body(batch);
        batch.opened = outer;
        host::loom_clip_pop();
        return result;
    }
    let magnitude = canvas.t.magnitude();
    shape.radii = shape.radii.map(|r| (f64::from(r) * magnitude) as f32);
    let scale = stage(|s| f64::from(s.scale));
    let round = RoundedRect::pixels(shape, scale);
    if !round.rect.positive() {
        return Ok(());
    }
    let points = round.points(scale);
    let [x, y, w, h] = placement(points.frame);
    let layer = batch.marks.here();
    if canvas.mixing && grouped(batch, shape.frame, false).is_some() {
        host::loom_clip_push(x, y, w, h);
        let before = batch.sources.len();
        let result = body(batch);
        super::exit_groups::preserve(&mut batch.sources[before..]);
        host::loom_clip_pop();
        host::loom_group_next();
        let quad = Quad {
            shape: points,
            color: 255,
            ..Default::default()
        };
        unclipped(batch, |batch| stage(|s| batch.quad(s, quad, 1.)))?;
        Marks::close_group(batch, layer, || host::loom_group_end(0, 1.));
        batch.marks.round = None;
        return result;
    }
    let [a, b, c, d] = points.radii;
    let depth = batch.depth;
    let saved = if depth == 0 {
        batch.clips[0] = round;
        batch.depth = 1;
        None
    } else {
        let clips = batch.clips;
        let mut kept = 0;
        for index in 0..depth {
            if clips[index].reaches(round.rect) {
                batch.clips[kept] = clips[index];
                kept += 1;
            }
        }
        *batch.clips.get_mut(kept).ok_or(Error::Limit)? = round;
        batch.depth = kept + 1;
        Some(clips)
    };
    host::loom_clip_push(x, y, w, h);
    layer::loom_round_begin();
    let before = batch.sources.len();
    let arrivals = batch.arrivals.len();
    let result = body(batch);
    super::exit_groups::preserve(&mut batch.sources[before..]);
    let open = (batch.marks.depth > 0).then(|| super::exit_groups::Closing::open(layer.1));
    let uncut = Marks::close_layer(batch, layer, |_| layer::finish_round(host::rect(x, y, w, h), host::corners(a, b, c, d), shape.smooth));
    batch.marks.round = open.map(|open| (points, open(uncut.is_some())));
    if let Some(round) = uncut {
        for (_, _, child) in &mut batch.arrivals[arrivals..] {
            std::rc::Rc::make_mut(child).rounds.push(round);
        }
    }
    host::loom_clip_pop();
    if let Some(clips) = saved {
        batch.clips = clips;
    }
    batch.depth = depth;
    result
}

fn blurred_pictures(
    batch: &mut Batch<'_>,
    resources: &dyn Bindings,
    canvas: Canvas,
    list: DisplayList<'_>,
    commands: &[Draw],
    (instance, radius): (u32, f64),
) -> Result<(), Error> {
    if let [Draw::Group { layer, .. }, faces @ ..] = commands
        && let Layer::CrossFade { before, progress } = list.layers[*layer as usize]
    {
        let (old, new) = faces.split_at(before as usize);
        return super::swap_groups::dissolved(batch, progress, canvas.alpha, |batch, leaving, alpha| {
            let face = if leaving { old } else { new };
            blurred_pictures(batch, resources, Canvas { alpha, ..canvas }, list, face, (instance, radius))
        });
    }
    let [Draw::Picture(at)] = *commands else { return Ok(()) };
    let picture = list.pictures[at as usize];
    let mut is_drawn = false;
    if resources.blurs_itself(picture.handle) {
        batch.spend(1)?;
        if picture.shape.radii != [0.; 4] && resources.cuts_blur(instance) {
            clipped(batch, canvas, picture.shape, |batch| {
                is_drawn = blurred_bitmap(batch, canvas, picture, radius);
                Ok(())
            })?;
        } else {
            is_drawn = blurred_bitmap(batch, canvas, picture, radius);
        }
    }
    if is_drawn {
        return Ok(());
    }
    let exact = (canvas.t != Affine::IDENTITY).then_some(canvas.t);
    runtime_batch::drawing(batch, DisplayList { commands, ..list }, canvas.alpha, exact)
}

fn blurred_bitmap(batch: &Batch<'_>, canvas: Canvas, picture: Picture, radius: f64) -> bool {
    if picture.tint.is_some_and(|tint| tint & 255 == 0) {
        return false;
    }
    let frame = picture.shape.frame;
    let reach = 3. * radius;
    let mut seen = BoxShape {
        frame: canvas.t.bounds(Frame {
            x: frame.x - reach,
            y: frame.y - reach,
            width: frame.width + 2. * reach,
            height: frame.height + 2. * reach,
        }),
        ..Default::default()
    };
    if batch.depth != 0 {
        let scale = stage(|s| f64::from(s.scale));
        seen = seen.clipped(&batch.clips[..batch.depth], scale);
    }
    if seen.frame.width <= 0. || seen.frame.height <= 0. {
        return true;
    }
    let [x, y, w, h] = placement(canvas.t.bounds(frame));
    let [ix, iy, iw, ih] = placement(canvas.t.bounds(picture.image));
    let [vx, vy, vw, vh] = placement(seen.frame);
    let [a, b, c, d] = seen.radii;
    host::media::runtime_samples::loom_image_blur(
        picture.handle, picture.time, x, y, w, h, ix, iy, iw, ih, vx, vy, vw, vh,
        a, b, c, d, (radius * canvas.t.magnitude()) as f32, picture.tint.unwrap_or(0),
        (canvas.alpha * f64::from(picture.opacity)) as f32,
    )
}

fn can_wait(step: Step) -> bool {
    matches!(
        step,
        Step::Shadow { .. } | Step::Fill { .. } | Step::Shade { .. } | Step::Border { .. } | Step::Path { .. }
            | Step::Pixels { .. } | Step::Content(_) | Step::Letters { .. }
            | Step::Group { effect: Effect::Transform(_) | Effect::Opacity(_) | Effect::Blur(_) | Effect::Clip(_) | Effect::Viewport(_) | Effect::Mask { .. } | Effect::TextReveal { .. }, .. }
    )
}

fn captured<T>(batch: &mut Batch<'_>, turn: Affine, body: impl FnOnce(&mut Batch<'_>) -> T) -> T {
    let viewport = batch.viewport;
    batch.viewport = viewport.zip(turn.inverse()).map(|(t, back)| t.then(back));
    let first = batch.airborne.len();
    let result = unclipped(batch, body);
    for (_, origin) in &mut batch.airborne[first..] {
        *origin = origin.then(turn);
    }
    batch.viewport = viewport;
    result
}

fn turned(
    [x, y]: [f64; 2],
    clip: Option<BoxShape>,
    batch: &mut Batch<'_>,
    canvas: Canvas,
    body: &mut dyn FnMut(&mut Batch<'_>, Canvas) -> Result<(), Error>,
) -> Result<bool, Error> {
    turn_picture([x, y], clip, batch, canvas, body, None)
}

fn turn_picture(
    [x, y]: [f64; 2],
    clip: Option<BoxShape>,
    batch: &mut Batch<'_>,
    canvas: Canvas,
    body: &mut dyn FnMut(&mut Batch<'_>, Canvas) -> Result<(), Error>,
    picture: Option<(drawing::PictureTurn, Affine)>,
) -> Result<bool, Error> {
    let t = canvas.t;
    let Some(back) = t.inverse() else {
        return Ok(false);
    };
    let size = turned_scale(t);
    let local = scaled(1. / size).then(moved(x, y));
    let turn = local.then(t);
    let picture = picture.filter(|_| stage(|s| s.can_play() && s.groups.is_empty()));
    if !turn.is_finite() || !host::soft::loom_turn_begin() {
        return Ok(false);
    }
    let inner = Canvas {
        t: moved(-x, -y).then(scaled(size)),
        alpha: 1.,
        flat: canvas.flat || !t.straight(),
        shifted: false,
        refused: None,
        ..canvas
    };
    let clips = batch.clips;
    let depth = batch.depth;
    let (space, sources, marks) = (batch.exit_space, batch.sources.len(), batch.marks.count());
    if !even(space) {
        let (tx, ty) = back.then(inner.t).apply(space.tx, space.ty);
        batch.exit_space = Affine { tx, ty, ..inner.t };
    }
    let result = captured(batch, turn, |batch| body(batch, inner));
    batch.marks.drop_layer(marks);
    if !even(space) {
        batch.exit_space = space;
        batch.sources.truncate(sources);
    }
    let scale = stage(|s| f64::from(s.scale));
    for clip in &clips[..depth] {
        let shape = clip.points(scale);
        let [x, y, w, h] = placement(shape.frame);
        let [a, b, c, d] = shape.radii;
        host::soft::loom_turn_clip(x, y, w, h, a, b, c, d);
    }
    if let Some(clip) = clip {
        let [x, y, w, h] = placement(t.bounds(clip.frame));
        let [a, b, c, d] = clip.radii.map(|r| (f64::from(r) * t.magnitude()) as f32);
        host::soft::loom_turn_clip(x, y, w, h, a, b, c, d);
    }
    let spin = picture.and_then(|(clock, under)| stage(|s| {
        host::soft::Spin::capture(s, clock, under, local, size, canvas.alpha as f32)
    }));
    let done = host::soft::loom_turn_end(
        turn.a as f32,
        turn.b as f32,
        turn.c as f32,
        turn.d as f32,
        turn.tx as f32,
        turn.ty as f32,
        canvas.alpha as f32,
    );
    result?;
    if done && let Some((at, spin)) = spin {
        stage(|s| s.put_spin(at, spin));
    }
    Ok(done)
}

pub(super) fn letter(
    batch: &mut Batch<'_>,
    origin: [f64; 2],
    letter: loom_render::page_text::TurnedLine,
    outer: Affine,
    alpha: f64,
    line: super::TextLine,
) -> Result<(), Error> {
    let placed = |t: Affine| {
        let [x, y] = letter.origin;
        let mut line = line.transformed(t)?;
        line.x = (t.a * x + t.c * y + t.tx) as f32;
        line.baseline = (t.b * x + t.d * y + t.ty) as f32;
        Ok::<_, Error>(line)
    };
    let t = letter.turn.then(outer);
    if t.straight() {
        return batch.text(placed(t)?, alpha);
    }
    let canvas = Canvas { t, alpha, flat: false, mixing: false, shifted: false, transformed: None, refused: None };
    let mut draw = |batch: &mut Batch<'_>, inner: Canvas| batch.text(placed(inner.t)?, inner.alpha);
    if turned(origin, None, batch, canvas, &mut draw)? {
        return Ok(());
    }
    batch.text(placed(outer)?, alpha)
}

pub(super) fn posed(
    batch: &mut Batch<'_>,
    origin: [f64; 2],
    t: Affine,
    alpha: f64,
    mut draw: impl FnMut(&mut Batch<'_>, Affine, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let canvas = Canvas { t, alpha, flat: false, mixing: false, shifted: false, transformed: None, refused: None };
    if !even(t) && turned(origin, None, batch, canvas, &mut |batch, inner| draw(batch, inner.t, inner.alpha))? {
        return Ok(());
    }
    draw(batch, t, alpha)
}

impl<'a> Painter<'a> {
    fn new(frame: RuntimeFrame<'a>, scene: &'a Scene, t: Affine, alpha: f64) -> Result<(Self, Canvas), Error> {
        let painter = Self {
            page_cuts: Default::default(),
            hosted_part: None,
            joined: Vec::new(),
            scene,
            frame,
            layout: frame.resources.layout(),
            fields: FieldLabels::read(scene, frame.display)?,
            particle_turns: Default::default(),
            last_picture: None,
            border: BorderDrawing::default(),
            outlines: StrokeOutlines::default(),
            anchors: loom_render::scene_strokes::AnchoredPaths::new(scene, frame),
            swap: 0,
            fades: None,
            image_blur: None,
            is_settling: false,
            text: None,
            masked_by_keyframes: None,
            tab_pass: None,
            mixed_fill: None,
            departing: vec![false; frame.resources.departing_before().len()],
            blurs: 0,
            slides: !scene.exits.slides.is_empty() || !scene.exits.fades.is_empty(),
        };
        let canvas = Canvas {
            t,
            alpha,
            flat: false,
            mixing: false,
            shifted: false,
            transformed: None,
            refused: None,
        };
        Ok((painter, canvas))
    }
}

fn flat_glass_requested() -> bool {
    static FLAT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let mut args = std::env::args_os();
        let requested = args.find(|arg| arg == "--glass").and_then(|_| args.next());
        requested.or_else(|| std::env::var_os("LOOM_GLASS")).is_some_and(|v| v == "flat")
    });
    *FLAT
}

impl Painter<'_> {
    fn flat_glass(&self) -> bool {
        self.layout.is_some_and(|layout| layout.flat_glass) || flat_glass_requested()
    }

    fn walk(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
    ) -> Result<(), Error> {
        if self.scene.swap_parts().is_empty() && !self.slides {
            return self.walk_steps(batch, range, canvas);
        }
        batch.marks.depth += 1;
        let follows_layers = std::mem::replace(&mut batch.marks.follows_layers, self.swap == 0);
        let end = range.end;
        let result = self.walk_steps(batch, range, canvas);
        batch.marks.follows_layers = follows_layers;
        batch.marks.note_end(end);
        batch.marks.depth -= 1;
        result
    }

    fn walk_steps(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
    ) -> Result<(), Error> {
        let mut at = range.start;
        let result = self.draw_range(batch, range.clone(), canvas, &mut at);
        if let Err(error @ (Error::Effect | Error::Resource | Error::Index | Error::Geometry | Error::SegmentsGlass)) = result
            && batch.hosted_depth == 0
            && let Some(recovery) = &mut batch.recovery
            && let Some(command) = self.scene.commands.get(at)
        {
            let limit = match command.step {
                Step::Group { effect, end } => {
                    if recovery.failed.is_some() && !matches!(effect, Effect::Mask { .. } | Effect::Capture(_) | Effect::AlphaFilter(_)) { return result; }
                    end as usize
                }
                _ if recovery.failed.is_none() => at + 1,
                _ => return result,
            };
            if at < limit && limit <= range.end {
                use loom_render::recovery::Scope;
                let scope = if matches!(command.step, Step::Group { .. }) { Scope::Group } else { Scope::Item };
                recovery.failed = Some(super::Omission { at, end: limit, element: command.element, scope, error });
            }
        }
        result
    }

    fn draw_range(&mut self, batch: &mut Batch<'_>, range: std::ops::Range<usize>, canvas: Canvas, current: &mut usize) -> Result<(), Error> {
        let mut at = range.start;
        let range_end = range.end;
        while at < range.end {
            if let Some((_, mask)) = self.page_cuts.pop_front_if(|(index, _)| *index == at) {
                host::navigation::mark(mask);
            }
            *current = at;
            batch.spend(1)?;
            if batch.hosted_depth == 0
                && let Some(recovery) = &batch.recovery
                && let Some(item) = recovery.omitted.iter().find(|item| item.at == at)
            {
                if item.end > range_end { return Err(Error::Group); }
                at = item.end;
                continue;
            }
            let scene = self.scene;
            if batch.marks.depth > 0 {
                batch.marks.note(at);
            }
            let command = scene.commands.get(at).ok_or(Error::Index)?;
            let part = if batch.hosted_depth == 0 { batch.part } else { self.hosted_part };
            if let Some(next) = part.and_then(|part| part.passes(at, command.step)) {
                at = next.min(range_end);
                continue;
            }
            if at >= batch.next_row && let Some(end) = self.kept_row(batch, canvas, at, range_end)? {
                at = end;
                continue;
            }
            if batch.hosted_depth == 0 && !self.departing.is_empty() {
                for (drawn, &(before, picture)) in self
                    .departing
                    .iter_mut()
                    .zip(self.frame.resources.departing_before())
                {
                    if !*drawn && before == command.instance {
                        *drawn = true;
                        batch.departing(picture)?;
                    }
                }
            }
            let step = command.step;
            if matches!(step, Step::Spark { .. } | Step::Fill { .. } | Step::Shade { .. } | Step::Path { .. }
                    | Step::Group { effect: Effect::Clip(_) | Effect::Transform(_) | Effect::Opacity(_), .. })
                && let Some((end, start, playing)) = scene.playing_at(at)
            {
                let uncut = |area: Frame| {
                    let shape = BoxShape { frame: canvas.t.bounds(area), ..Default::default() };
                    let area = RoundedRect::pixels(shape, stage(|s| f64::from(s.scale))).rect;
                    batch.clips[..batch.depth].iter().all(|clip| !clip.reaches(area) || clip.holds(area))
                };
                let between = match playing {
                    drawing::Playing::Particles(_) => false,
                    drawing::Playing::Shimmer(shimmer) => self.between(command.element, shimmer.shell().frame, canvas),
                    drawing::Playing::Leaf(_) => self.is_between(command.element, canvas),
                };
                let separate = end <= range_end && canvas.alpha == 1. && !canvas.mixing && canvas.t.straight()
                    && match playing {
                        drawing::Playing::Particles(_) => batch.depth == 0 || !batch.keeps_wholes,
                        drawing::Playing::Shimmer(_) => true,
                        drawing::Playing::Leaf(leaf) => canvas.refused.is_none()
                            && (!between && matches!(leaf.step, Step::Fill { .. }) || uncut(leaf.reach())),
                    } && batch.blend.is_none()
                    && self.mixed_fill.as_ref().is_none_or(|(own, _)| *own != command.element);
                if let Some((first, clip)) = stage(|s| {
                    #[cfg(test)]
                    if host::cycle::REFUSES.get() { return None; }
                    (separate && s.can_play()).then_some((s.frame.items.len(), *s.clips.last()?))
                }) {
                    batch.spend(end - at - 1)?;
                    let asset = match step {
                        Step::Spark { art: Some(id), .. } => self.frame.resources.particle_art(id).cloned(),
                        _ => None,
                    };
                    let clips = if matches!(playing, drawing::Playing::Particles(_)) { Box::default() } else { batch.clips[..batch.depth].into() };
                    let mut draw = ParticleStep { playing: playing.clone(), start, canvas, asset, between, clips };
                    let wait = match playing {
                        drawing::Playing::Particles(particles) => {
                            for i in at..end {
                                self.step(batch, i, scene.commands[i].step, canvas)?;
                            }
                            particles.wait
                        }
                        drawing::Playing::Shimmer(shimmer) => draw.shine(shimmer, batch, canvas, start)?,
                        drawing::Playing::Leaf(leaf) => {
                            draw.canvas = self.under_leaf(leaf.step, at..end, canvas);
                            draw.leaf(leaf, batch, draw.canvas, start.max(crate::desktop::window::staged_at()))?
                        }
                    };
                    stage(|s| {
                        let draw = host::part::Draw::Particles(std::rc::Rc::new(draw), Default::default());
                        if s.frame.items.len() == first { s.frame.items.push(host::Item::blank()); }
                        s.add_part(draw, clip, first..s.frame.items.len(), wait);
                    });
                    at = end;
                    continue;
                }
                batch.is_refused.set(true);
            }
            if (self.tab_pass.is_some() || scene.tab_parts.whole)
                && let Some(end) = self.tab_part(batch, at..range_end, canvas)?
            {
                at = end;
                continue;
            }
            if canvas.refused.is_some()
                && let Some(end) = self.child_apart(batch, at..range_end, canvas)?
            {
                at = end;
                continue;
            }
            if let Some(end) = self.swapped(batch, canvas, at, range_end)? {
                at = end;
                continue;
            }
            if let Some(end) = self.changing_text(batch, canvas, at, range_end)? {
                at = end;
                continue;
            }
            if let Some(end) = self.group_glass(batch, canvas, at, range_end)? {
                at = end;
                continue;
            }
            if let Ok(found) = scene
                .glass
                .binary_search_by_key(&(at as u32), |(range, _)| range.start)
            {
                let (range, style) = scene.glass[found];
                let end = at + range.count as usize;
                if range.count > 0 && end <= range_end {
                    if end < range_end && scene.commands[end].element == scene.commands[at].element && self.glass_tabs(batch, canvas, end, style) {
                        batch.spend(1)?;
                        at = end + 1;
                        continue;
                    }
                    at = if self.joined.binary_search(&at).is_ok() {
                        end
                    } else {
                        self.glass(batch, canvas, at..end, style, range_end)?
                    };
                    continue;
                }
            }
            if let Step::Path { path, .. } = step
                && (!batch.effects || !scene.allows_lenses() || self.flat_glass())
                && let Some(coat) = self.flat_path_coat(at, range_end, path)
            {
                batch.spend(1)?;
                self.step(batch, at + 1, coat, canvas)?;
                if batch.marks.depth > 0 {
                    batch.marks.note(at + 1);
                }
                self.step(batch, at, step, canvas)?;
                at += 2;
                continue;
            }
            if matches!(step, Step::Fill { .. } | Step::Shade { .. }) && self.slider_fill(batch, canvas, at, range_end)? {
                at += 2;
                continue;
            }
            if matches!(step, Step::Fill { .. })
                && let Some(end) = self.tab_scene(batch, canvas, at..range_end)?
            {
                if end > range_end {
                    batch.row = at + 1..end;
                }
                at = end;
                continue;
            }
            if matches!(step, Step::Shadow { .. }) && at + 1 < range_end
                && let Some(thumb) = self.raised_switch(batch, canvas, at)
            {
                batch.spend(1)?;
                if batch.marks.depth > 0 {
                    batch.marks.note(at + 1);
                }
                let faded = Canvas { alpha: canvas.alpha * thumb, ..canvas };
                self.step(batch, at, step, faded)?;
                self.step(batch, at + 1, scene.commands[at + 1].step, faded)?;
                at += 2;
                continue;
            }
            at = if let Step::Group { end, .. } = step {
                let end = end as usize;
                if end <= at || end > range.end {
                    return Err(Error::Group);
                }
                if let Step::Group { effect: Effect::Transform(shift), .. } = step
                    && let Some((pin, y)) = scene.pin_motion(at)
                    && let Some(first) = stage(|s| s.begin_pin())
                {
                    let result = self.element(batch, at, end, canvas);
                    stage(|s| s.end_pin(first, pin, y + shift.ty));
                    result?;
                } else {
                    self.element(batch, at, end, canvas)?;
                }
                end
            } else {
                self.step(batch, at, step, canvas)?;
                at + 1
            };
        }
        Ok(())
    }

    fn flat_path_coat(&self, outline: usize, end: usize, path: u32) -> Option<Step> {
        let next = outline + 1;
        if next >= end || self.joined.binary_search(&next).is_ok() {
            return None;
        }
        let scene = self.scene;
        let found = scene.glass.binary_search_by_key(&(next as u32), |(range, _)| range.start).ok()?;
        let (range, style) = scene.glass[found];
        let (outline, coat) = (scene.commands[outline], scene.commands[next]);
        (style.lens && range.count == 1 && outline.element == coat.element && outline.instance == coat.instance
            && matches!(coat.step, Step::Path { path: coat_path, .. } if coat_path == path))
            .then_some(coat.step)
    }

    fn child_apart(&mut self, batch: &mut Batch<'_>, range: std::ops::Range<usize>, canvas: Canvas) -> Result<Option<usize>, Error> {
        let (Some(own), Some(layout)) = (canvas.refused, self.layout) else { return Ok(None) };
        let child_of = |element: u32| {
            let (mut child, mut e) = (element, element);
            while e != own {
                let Some(node) = layout.layout.tree.nodes.get(e as usize) else { return element };
                if !node.kind.transparent() {
                    child = e;
                }
                e = node.parent;
            }
            child
        };
        let commands = &self.scene.commands;
        let child = child_of(commands[range.start].element);
        let is_posed = matches!(commands[range.start].step, Step::Group {
            effect: Effect::Transform(_) | Effect::Project { .. } | Effect::Mix(_) | Effect::Opacity(_) | Effect::Blur(_),
            ..
        });
        if child == own || is_posed && commands[range.start].element == child {
            return Ok(None);
        }
        let mut end = range.start;
        while end < range.end && child_of(commands[end].element) == child {
            end = match commands[end].step {
                Step::Group { end: last, .. } if last as usize > end => last as usize,
                Step::Group { .. } => return Err(Error::Group),
                _ => end + 1,
            };
        }
        if end > range.end {
            return Err(Error::Group);
        }
        let look = Look { own: child, origin: layout.element_origin(child), ..Look::default() };
        self.posed(batch, range.start..end, canvas, &look)?;
        Ok(Some(end))
    }

    fn changing_text(&mut self, batch: &mut Batch<'_>, canvas: Canvas, at: usize, limit: usize) -> Result<Option<usize>, Error> {
        let commands = &self.scene.commands;
        let element = commands[at].element;
        let Some(layout) = self.layout.filter(|layout| {
            batch.hosted_depth == 0 && self.text != Some(element) && layout.morphs_text(element)
        }) else {
            return Ok(None);
        };
        let mut end = at;
        while end < limit && commands[end].element == element {
            end = match commands[end].step {
                Step::Group { end: last, .. } if last as usize > end => last as usize,
                Step::Group { .. } => return Err(Error::Group),
                _ => end + 1,
            };
        }
        if end > limit {
            return Err(Error::Group);
        }
        let (mut own, mut progress) = (1., None);
        for command in &commands[at..end] {
            match command.step {
                Step::Group { effect: Effect::Opacity(by), end: last } if last as usize == end => own *= by,
                Step::Content(Op::Text { frame, .. }) if layout.text_morph(element).is_some() => {
                    let layer = self.layer(element, command.instance, frame);
                    progress = self.frame.resources.text_parts(&layer).ok().and_then(|parts| parts.dissolved);
                }
                _ => {}
            }
        }
        let text = super::swap_groups::ShownText { layout, element, t: canvas.t, alpha: canvas.alpha, own };
        let former = progress.zip(text.former(batch));
        let start = super::stage(|s| s.frame.items.len());
        let outer = self.text.replace(element);
        let result = match former {
            Some((progress, former)) => text.dissolve(batch, former, progress, |batch, strength| {
                let leaves = std::mem::replace(&mut batch.old_text_is_drawn, true);
                let result = self.walk(batch, at..end, Canvas { alpha: canvas.alpha * strength, ..canvas });
                batch.old_text_is_drawn = leaves;
                result
            }),
            None => self.walk(batch, at..end, canvas).and_then(|()| {
                text.keep(batch, start, |batch, strength| self.walk(batch, at..end, Canvas { alpha: canvas.alpha * strength, ..canvas }))
            }),
        };
        self.text = outer;
        result.map(|()| Some(end))
    }

    fn swapped(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        at: usize,
        limit: usize,
    ) -> Result<Option<usize>, Error> {
        let swaps = self.scene.swaps();
        if swaps.is_empty() {
            return Ok(None);
        }
        let first = swaps.partition_point(|swap| (swap.range.start as usize) < at);
        let index = first.max(self.swap);
        let Some(swap) = swaps
            .get(index)
            .filter(|swap| swap.range.start as usize == at && swap.range.count > 0)
        else {
            return Ok(None);
        };
        let end = at + swap.range.count as usize;
        if end > limit {
            return Ok(None);
        }
        let outer = std::mem::replace(&mut self.swap, index + 1);
        let place = moved(swap.base[0], swap.base[1]).then(canvas.t);
        let turn = |[x, y]: [f64; 2]| {
            let t = canvas.t;
            [x * t.a + y * t.c, x * t.b + y * t.d]
        };
        let card = || {
            let own = self.scene.commands[at].element;
            let container = self.layout.is_none_or(|layout| layout.identity(own).0 == swap.id);
            let (mut place, mut alpha) = (canvas.t, canvas.alpha);
            for command in self.scene.commands[at..end].iter().take_while(|c| container && c.element == own) {
                match command.step {
                    Step::Group { effect: Effect::Transform(t), end: last } if last as usize == end => place = placed(t).then(place),
                    Step::Group { effect: Effect::Opacity(by), end: last } if last as usize == end => alpha *= by,
                    Step::Group { end: last, .. } if last as usize == end => {}
                    _ => break,
                }
            }
            let mut card = shape(swap.shell);
            card.frame = place.bounds(card.frame);
            let scale = place.magnitude();
            card.radii = card.radii.map(|r| r * scale as f32);
            super::swap_groups::Card { shape: card, scale, alpha, time: self.scene.frame_time() }
        };
        let card = swap
            .motion
            .filter(|m| m.movement == loom_render::drawing::SwapMove::Flip)
            .map(|_| card());
        let bounds = swap.snapshot.map(|(frame, _)| canvas.t.bounds(frame)).unwrap_or_default();
        let local = super::swap_groups::local_fade(swap) && (swap.motion.is_none()
            || batch.former.is_some_and(|groups| groups.fits(batch.swap_page, swap, batch.bending.is_some(), bounds)));
        let turned = std::mem::replace(&mut batch.turned_swap, !canvas.t.straight() || canvas.flat && !local);
        let stretched = std::mem::replace(&mut batch.stretched_swap, super::swap_groups::stretched(canvas.t, canvas.mixing));
        let result = super::swap_groups::draw(
            batch,
            swap,
            self.scene.swap_parts_of(index),
            [place.tx, place.ty],
            bounds,
            canvas.alpha,
            turn,
            card,
            |batch, offset, alpha, size| {
                self.swap = index + 1;
                let joined = self.joined.clone();
                let canvas = Canvas {
                    t: if size == 1. {
                        moved(offset[0], offset[1]).then(canvas.t)
                    } else {
                        canvas
                            .t
                            .then(moved(offset[0], offset[1]))
                            .then(scaled(size))
                    },
                    alpha: canvas.alpha * alpha,
                    ..canvas
                };
                let drawn = self.walk(batch, at..end, canvas);
                self.joined = joined;
                drawn
            },
        );
        batch.stretched_swap = stretched;
        batch.turned_swap = turned;
        self.swap = outer;
        result.map(|()| Some(end))
    }

    fn element(
        &mut self,
        batch: &mut Batch<'_>,
        first: usize,
        end: usize,
        outer: Canvas,
    ) -> Result<(), Error> {
        let scene = self.scene;
        let own = scene.commands[first].element;
        let mut canvas = outer;
        let mut look = Look { own, ..Look::default() };
        if outer.refused.is_some() && let Some(layout) = self.layout {
            look.origin = layout.element_origin(own);
        }
        let mut has_turn = false;
        let mut turns = moved(0., 0.);
        let mut blurred = [0.; 2];
        let mut at = first;
        let mut stage = 0;
        while at < end {
            let command = scene.commands[at];
            let Step::Group { effect, end: last } = command.step else {
                break;
            };
            if command.element != own || last as usize != end {
                break;
            }
            let order = match effect {
                Effect::Transform(_) => 1,
                Effect::Project { .. } => 2,
                Effect::Mix(_) => 3,
                Effect::Opacity(_) => 4,
                Effect::Blur(_) => 5,
                _ => break,
            };
            if order <= stage && order != 2 || order < stage {
                break;
            }
            stage = order;
            match effect {
                Effect::Transform(t) => {
                    if at + 2 == end && matches!(scene.commands[at + 1].step, Step::Spark { .. })
                        && !self.particle_turns.allows(self.frame.resources, &scene.commands[at + 1], outer.t.magnitude(), super::stage(|s| f64::from(s.scale)))
                    {
                        return self.inner(batch, at + 1, end, canvas);
                    }
                    has_turn = true;
                    look.origin = scene.turn_origin(at);
                    let under = self.under(own, look.origin, outer);
                    if scene.picture_turn_commands().len() != 0 && scene.faded_leaf(at + 1..end).is_some() {
                        if self.last_picture.replace(at).is_some_and(|last| last >= at) {
                            batch.window_tracks = None;
                        }
                        look.picture = Some((at, under));
                    }
                    turns = placed(t);
                    canvas = Canvas { t: turns.then(under.t), transformed: Some(own), ..under };
                }
                Effect::Project { matrix, anchor } => {
                    let Some(&matrix) = scene.matrices.get(matrix as usize) else { return Err(Error::Index) };
                    if !has_turn {
                        look.origin = scene.turn_origin(at);
                    }
                    has_turn = true;
                    let own_turn = Projection::around(matrix.0, anchor);
                    match own_turn.affine().filter(|_| look.deep.is_none()) {
                        Some(flat) => {
                            turns = flat.then(turns);
                            canvas = self.placed(own, look.origin, outer, turns);
                        }
                        None => {
                            look.deep = Some(match look.deep {
                                Some(tilt) => tilt.leaned(matrix.0, anchor),
                                None => {
                                    let place = self.layout.and_then(|layout| Place::of(layout, own, look.origin))
                                        .unwrap_or_else(|| Place { frame: self.bounds(at..end), parent: [0.; 2] });
                                    Tilt::new(matrix.0, anchor, place, turns, self.under(own, look.origin, outer).t)
                                }
                            });
                        }
                    }
                }
                Effect::Mix(mix) => look.mix = Some(mix),
                Effect::Opacity(by) => canvas.alpha *= by,
                Effect::Blur(by) => {
                    look.blur = by;
                    blurred = scene.turn_origin(at);
                }
                _ => {}
            }
            at += 1;
        }
        if stage == 0 {
            return self.inner(batch, first, end, canvas);
        }
        if batch.hosted_depth == 0 && !self.is_settling && outer.alpha > 0.001
            && look.mix.is_none() && look.deep.is_none() && even(outer.t)
            && let Some((opacity, blur, turn)) = self.layout.and_then(|layout| layout.entering(own, look.origin))
            && look.blur == blur && placed(turn) == turns
            && scene.commands[at..end].iter().all(|command| can_wait(command.step))
        {
            let settled = Canvas { alpha: canvas.alpha / opacity, ..outer };
            let look = Look { fades: settled.alpha < outer.alpha * 0.999 && !self.is_plain(at, end, own), blur: 0., ..look };
            let (departing, joined) = (self.departing.clone(), self.joined.clone());
            self.is_settling = true;
            let kept = super::exit_groups::keep_settled(batch, scene, first..end, outer.alpha, |batch| self.dimmed(batch, at..end, settled, look));
            self.is_settling = false;
            (self.departing, self.joined) = (departing, joined);
            kept?;
        }
        if canvas.alpha <= 0.001 {
            if batch.hosted_depth == 0 && outer.alpha > 0.001 && !has_turn && look.mix.is_none() && stage == 4
                && let Some(motion) = self.layout.and_then(|layout| layout.nested_entrance(own))
                && scene.exits.sources.iter().any(|source| source.start <= first && end <= source.end)
                && at < end
                && scene.commands[at..end].iter().all(|command| {
                    matches!(command.step, Step::Content(Op::Vector { .. }) | Step::Fill { .. } | Step::Path { .. })
                })
            {
                let (start, marks) = (super::stage(|s| s.frame.items.len()), batch.marks.count());
                let opaque = Canvas { alpha: 1., ..canvas };
                look.fades = true;
                self.posed(batch, at..end, opaque, &look)?;
                let last = super::stage(|s| s.frame.items.len());
                if start < last && let Some(record) = super::swap_groups::copied(start..last) {
                    let child = super::exit_groups::Arrival { motion: motion.clone(), record, alpha: outer.alpha, rounds: Vec::new(), sheets: 0 };
                    batch.arrivals.push((first, start, std::rc::Rc::new(child)));
                }
                super::swap_groups::rewind(start);
                batch.marks.truncate(marks);
            }
            return Ok(());
        }
        if !even(canvas.t) {
            canvas.shifted = false;
        } else if (self.has_fractional(own)
            || canvas.shifted && self.layout.is_some_and(|l| l.element_needs_layer(own)))
            && scene.commands[at..end].iter().any(|c| c.element != own)
            && let Some(node) = self.layout.and_then(|l| l.layout.tree.nodes.get(own as usize))
        {
            let scale = super::stage(|s| f64::from(s.scale));
            let origin = if has_turn {
                look.origin
            } else {
                self.layout.map_or([0.; 2], |l| l.element_origin(own))
            };
            let own_frame = Frame {
                x: origin[0],
                y: origin[1],
                width: node.frame.width,
                height: node.frame.height,
            };
            let own_origin = Frame {
                x: origin[0],
                y: origin[1],
                width: 0.,
                height: 0.,
            };
            canvas.shifted = loom_render::clip::off_grid(canvas.t.bounds(own_frame), scale)
                && loom_render::clip::off_grid(canvas.t.bounds(own_origin), scale);
        }
        let still = Affine { tx: outer.t.tx, ty: outer.t.ty, ..canvas.t };
        if stage == 1 && still == outer.t && (canvas.t.tx, canvas.t.ty) != (outer.t.tx, outer.t.ty) {
            return super::exit_groups::walk(batch, scene, at..end, canvas.alpha, |batch, range| self.walk(batch, range, canvas));
        }
        let fades_later = || {
            let fades = &scene.exits.fades;
            let next = fades.partition_point(|(span, _)| span.start < at);
            next != 0 && first <= fades[next - 1].0.start
                && fades.get(next).is_none_or(|(span, _)| *span != (at..end))
        };
        look.fades = (canvas.alpha < outer.alpha * 0.999 || batch.keeps_wholes && look.mix.is_none() && fades_later())
            && !self.is_plain(at, end, own);
        if look.blur > 0. && look.deep.is_none()
            && let Some(blur) = self.own_blur(at..end, own, scene.commands[first].instance, look.blur)?
        {
            let previous = self.image_blur.replace((scene.commands[first].instance, look.blur));
            look.blur = blur;
            let result = self.dimmed(batch, at..end, canvas, look);
            self.image_blur = previous;
            return result;
        }
        if look.blur > 0. && !self.is_picture(at..end, own)
            && let Some(layout) = self.layout
        {
            let [x, y] = blurred;
            let Frame { width, height, .. } = layout.layout.tree.n(own).frame;
            if self.stops_bend(batch, canvas.t.bounds(Frame { x, y, width, height }), 3. * look.blur * canvas.t.magnitude()) {
                return Ok(());
            }
        }
        if has_turn && let Some(layout) = self.layout && let Some(&pull) = layout.glass_pull(own)
            && pull.moves(crate::desktop::window::staged_at())
        {
            let first = super::stage(|s| s.frame.items.len());
            let [x, y] = look.origin;
            let frame = canvas.t.bounds(Frame { x, y, ..layout.layout.tree.n(own).frame });
            let anchor = layout.pivot(own, frame);
            self.dimmed(batch, at..end, canvas, look)?;
            super::stage(|s| {
                if s.parts.any_after(first) { return; }
                if let Some([item]) = s.frame.items.get(first..)
                    && let Some(at) = scene.frame_time()
                    && let Some(spin) = host::soft::Spin::icon(item, pull, at, anchor)
                {
                    s.put_spin(first, spin);
                }
            });
            return Ok(());
        }
        self.dimmed(batch, at..end, canvas, look)
    }

    fn dimmed(&mut self, batch: &mut Batch<'_>, body: std::ops::Range<usize>, canvas: Canvas, look: Look) -> Result<(), Error> {
        let (own, layer) = (look.own, batch.marks.here());
        let arrival = if !self.is_settling && crate::desktop::window::contact::moving() {
            self.layout.and_then(|layout| layout.entering_fade(own))
                .map(|clock| (super::stage(|s| s.frame.items.len()), clock))
        } else { None };
        self.mixed(batch, body.clone(), canvas, look)?;
        if let Some((start, (fade, time, end))) = arrival {
            super::stage(|s| s.put_arrival(start, fade, time, end));
        }
        super::exit_groups::note_fade(batch, self.scene, (own, body), layer, false);
        Ok(())
    }

    fn is_plain(&self, at: usize, end: usize, own: u32) -> bool {
        let Some(command) = self.scene.commands.get(at) else { return false };
        end == at + 1
            && command.element == own
            && !self.layout.is_some_and(|layout| layout.moves(own))
            && matches!(
                command.step,
                Step::Content(Op::Text { .. } | Op::Picture { .. } | Op::Vector { .. })
                    | Step::Control {
                        kind: Kind::Media,
                        ..
                    }
            )
    }

    fn is_picture(&self, range: std::ops::Range<usize>, own: u32) -> bool {
        self.layout.is_some_and(|layout| layout.layout.tree.n(own).kind == Kind::Image)
            && self.scene.commands[range].iter().any(|command| matches!(command.step, Step::Content(Op::Picture { .. })))
    }

    fn turns_exactly(&mut self, range: std::ops::Range<usize>) -> bool {
        let mut at = range.start;
        while at < range.end {
            let command = &self.scene.commands[at];
            at = match command.step {
                Step::Path { .. } if self.layout.is_none_or(|layout| layout.has_path(command.element)) => at + 1,
                Step::Group { effect: Effect::Transform(_) | Effect::Composite(_), .. } => at + 1,
                Step::Group { effect: Effect::Mix(Mixing::Copy | Mixing::SourceOut | Mixing::DestinationOut), end } => end as usize,
                _ => return false,
            };
        }
        let swaps = self.scene.swaps();
        if swaps.len() <= 1 {
            return !swaps.get(self.swap).is_some_and(|s| range.contains(&(s.range.start as usize)) && super::swap_groups::local_fade(s));
        }
        let fades = self.fades.get_or_insert_with(|| {
            let mut starts: Vec<_> = swaps.iter().enumerate()
                .filter(|(_, swap)| super::swap_groups::local_fade(swap))
                .map(|(index, swap)| (swap.range.start as usize, index))
                .collect();
            starts.sort_unstable();
            starts
        });
        let first = fades.partition_point(|&(start, _)| start < range.start);
        !fades[first..].iter().take_while(|&&(start, _)| start < range.end).any(|&(_, index)| index >= self.swap)
    }

    fn mixed(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
        look: Look,
    ) -> Result<(), Error> {
        match look.mix {
            None => self.softened(batch, range, canvas, &look),
            Some(Mixing::Mode { index, linear }) => {
                let holds = self.scene.exits.leaves_from(look.own);
                let mixes_fill = |step| match step {
                    Step::Fill { .. } => true,
                    Step::Shade { gradient, .. } => {
                        self.scene.gradients.get(gradient as usize).is_some_and(|g| {
                            matches!(g.shape, GradientShape::Linear { .. }) && g.stops.count <= 16
                        })
                    }
                    _ => false,
                };
                let commands = &self.scene.commands[range.clone()];
                let parts = match commands {
                    [mask, rest @ ..]
                        if matches!(mask.step, Step::Group { effect: Effect::Mask { kind: MaskKind::Circle | MaskKind::Capsule, .. }, end }
                            if end as usize == range.end) => rest,
                    _ => commands,
                };
                let decorated = || {
                    let Some(node) = self.layout.and_then(|p| p.layout.tree.nodes.get(look.own as usize)) else { return false };
                    if commands.len() > 4 || node.kids.count != 0 || !matches!(node.kind, Kind::Rect | Kind::Circle)
                        || !commands.iter().all(|c| c.element == look.own)
                    {
                        return false;
                    }
                    let mut fills = parts.iter().filter(|c| !matches!(c.step, Step::Shadow { .. } | Step::Border { .. }));
                    match fills.next() {
                        None => !parts.is_empty(),
                        Some(fill) => parts.len() > 1 && mixes_fill(fill.step) && fills.next().is_none(),
                    }
                };
                let filled_sides = || {
                    if !self.layout.is_some_and(|layout| layout.has_leaf_border_sides(look.own))
                        || !commands.iter().all(|command| command.element == look.own)
                    {
                        return false;
                    }
                    let mut draws = parts.iter();
                    let Some(fill) = draws.find(|command| !matches!(command.step, Step::Shadow { .. })) else { return false };
                    let sides = match draws.as_slice() {
                        [clip, sides @ ..] if matches!(clip.step, Step::Group { effect: Effect::Clip(_), end } if end as usize == range.end) => sides,
                        sides => sides,
                    };
                    mixes_fill(fill.step) && (1..=4).contains(&sides.len())
                        && sides.iter().all(|side| matches!(side.step, Step::Fill { shell, .. } if shell.radii == [0.; 4]))
                };
                let direct = match commands {
                    [command] if mixes_fill(command.step) => !self.has_fractional(command.element),
                    _ => (decorated() || filled_sides()) && !self.has_fractional(look.own),
                };
                if direct
                    && !holds
                    && !look.fades
                    && look.blur == 0.
                    && look.deep.is_none()
                    && canvas.t.straight()
                    && !canvas.shifted
                {
                    let previous = std::mem::replace(&mut batch.blend, host::Blend::new(index, linear));
                    let result = self.softened(batch, range, canvas, &look);
                    batch.blend = previous;
                    return result;
                }
                let unmixed = |painter: &mut Self, batch: &mut Batch<'_>, range| {
                    let fill = host::Blend::new(index, linear).map(|blend| (look.own, blend));
                    let outer = std::mem::replace(&mut painter.mixed_fill, fill);
                    let result = painter.softened(batch, range, canvas, &look);
                    painter.mixed_fill = outer;
                    result
                };
                #[cfg(test)]
                if !BLEND_CAPTURE.get() {
                    return unmixed(self, batch, range);
                }
                if !layer::loom_fade_begin() {
                    return unmixed(self, batch, range);
                }
                let inner = Canvas {
                    alpha: 1.,
                    mixing: true,
                    ..canvas
                };
                let plain = Look {
                    fades: false,
                    ..look
                };
                let (before, layer) = (batch.sources.len(), batch.marks.here());
                let (departing, joined) = (self.departing.clone(), self.joined.clone());
                let (batch_joined, lenses) = (batch.joined.len(), batch.lenses.len());
                self.softened(batch, range.clone(), inner, &plain)?;
                super::exit_groups::preserve(&mut batch.sources[before..]);
                if Marks::close_layer(batch, layer, |_| layer::loom_mix_end(index, linear, canvas.alpha as f32)) {
                    #[cfg(test)]
                    media_fade(canvas.alpha);
                    super::exit_groups::note_fade(batch, self.scene, (look.own, range), layer, true);
                    return Ok(());
                }
                (self.departing, self.joined) = (departing, joined);
                batch.joined.truncate(batch_joined);
                batch.lenses.truncate(lenses);
                batch.sources.truncate(before);
                unmixed(self, batch, range)
            }
            Some(mix) => {
                let (bounds, layer) = (self.bounds(range.clone()), batch.marks.here());
                let solid = Canvas {
                    alpha: 1.,
                    ..canvas
                };
                if grouped(batch, canvas.t.bounds(bounds), true).is_some() {
                    let ink = if mix == Mixing::DestinationOut {
                        canvas
                    } else {
                        solid
                    };
                    let before = batch.sources.len();
                    self.softened(batch, range.clone(), ink, &look)?;
                    super::exit_groups::preserve(&mut batch.sources[before..]);
                    let kind = if mix == Mixing::SourceOut { 3 } else { 2 };
                    if !Marks::close_group(batch, layer, || host::loom_group_end(kind, 1.)) {
                        return Err(Error::Effect);
                    }
                    if mix == Mixing::Copy {
                        self.softened(batch, range, canvas, &look)?;
                    }
                }
                Ok(())
            }
        }
    }

    fn bounds(&self, range: std::ops::Range<usize>) -> Frame {
        let mut found: Option<Edges> = None;
        for command in &self.scene.commands[range] {
            let frame = match command.step {
                Step::Fill { shell, .. }
                | Step::Shade { shell, .. }
                | Step::Border { shell, .. }
                | Step::Shadow { shell, .. }
                | Step::Backdrop { shell, .. }
                | Step::Shader { shell, .. }
                | Step::Pixels { shell, .. }
                | Step::Pattern { shell, .. } => shell.frame,
                Step::Path { frame, .. } | Step::Control { frame, .. } => frame,
                Step::Content(
                    Op::Fill { frame, .. }
                    | Op::Corners { frame, .. }
                    | Op::Stroke { frame, .. }
                    | Op::Text { frame, .. }
                    | Op::Picture { frame, .. }
                    | Op::Vector { frame, .. },
                ) => frame,
                Step::Dust { frame, .. } | Step::Letters { frame, .. } | Step::RowLabel { frame, .. } => frame,
                Step::Spark { spot: [x, y], scale, side, .. } => {
                    let size = scale * side;
                    Frame { x: x - size / 2., y: y - size / 2., width: size, height: size }
                }
                Step::Group { .. } => continue,
            };
            let area = Edges::frame(frame);
            found = Some(found.map_or(area, |whole| Edges {
                left: whole.left.min(area.left),
                top: whole.top.min(area.top),
                right: whole.right.max(area.right),
                bottom: whole.bottom.max(area.bottom),
            }));
        }
        found.unwrap_or_default().points(1.)
    }

    fn own_blur(&self, range: std::ops::Range<usize>, own: u32, instance: u32, blur: f64) -> Result<Option<f64>, Error> {
        let frame = self.scene.commands[range].iter().find_map(|command| match command.step {
            Step::Content(Op::Picture { frame, .. }) if (command.element, command.instance) == (own, instance) => Some(frame),
            _ => None,
        });
        let Some(frame) = frame else { return Ok(None) };
        let Some(list) = self.frame.resources.placed_picture(&self.layer(own, instance, frame))? else { return Ok(None) };
        list.validate()?;
        let (old, new) = match *list.commands {
            [Draw::Group { layer, .. }, ref faces @ ..] => match list.layers[layer as usize] {
                Layer::CrossFade { before, .. } => faces.split_at(before as usize),
                _ => return Ok(None),
            },
            ref faces => (&faces[..0], faces),
        };
        if [old, new].iter().any(|face| !matches!(face, [] | [Draw::Picture(_)])) {
            return Ok(None);
        }
        let is_own = matches!(new, [Draw::Picture(at)] if self.frame.resources.blurs_itself(list.pictures[*at as usize].handle));
        Ok(Some(if is_own { 0. } else { blur }))
    }

    fn softened(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
        look: &Look,
    ) -> Result<(), Error> {
        if look.blur > 0. {
            self.blurs += 1;
            host::soft::loom_blur_begin();
        }
        let (before, layer) = (batch.sources.len(), batch.marks.here());
        let command = batch.marks.found.last().filter(|_| batch.marks.depth > 0 && batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty()).map(|mark| mark.0);
        let result = self.posed(batch, range, canvas, look);
        if look.blur > 0. {
            super::exit_groups::preserve(&mut batch.sources[before..]);
            let transform = look.deep.map_or(canvas.t, |tilt| tilt.flat);
            let sigma = (look.blur * transform.magnitude()) as f32;
            let moves = self.layout.is_some_and(|layout| layout.moves_blur(look.own));
            Marks::close_picture(batch, layer, |batch| match command {
                Some(command) => super::exit_groups::end_held_blur(batch, sigma, (command, layer.0), moves, self.scene),
                None => super::exit_groups::end_blur(batch, sigma),
            });
            self.blurs -= 1;
        }
        result
    }

    fn needs_pattern_window(&self, range: std::ops::Range<usize>) -> bool {
        if self.scene.patterns.is_empty() {
            return false;
        }
        let mut turns = Vec::new();
        let mut t = Affine::IDENTITY;
        for at in range {
            while let Some(&(end, outer)) = turns.last() {
                if at < end { break }
                t = outer;
                turns.pop();
            }
            match self.scene.commands[at].step {
                Step::Group { effect, end } => {
                    if let Some(turn) = self.scene.flat_turn(effect) {
                        turns.push((end as usize, t));
                        t = placed(turn).then(t);
                    }
                }
                Step::Pattern { pattern, .. } if t.straight() && self.scene.patterns.get(pattern as usize).is_some_and(|p| p.blends) => return true,
                _ => {}
            }
        }
        false
    }

    fn posed(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        mut canvas: Canvas,
        look: &Look,
    ) -> Result<(), Error> {
        let mut needs_window = false;
        if let Some(tilt) = look.deep {
            let Frame { x, y, .. } = tilt.place.frame;
            canvas.t = moved(-x, -y).then(tilt.flat);
            needs_window = !canvas.flat && canvas.t.straight() && self.needs_pattern_window(range.clone());
            if !needs_window && self.projected(batch, range.clone(), canvas, look, tilt)? {
                return Ok(());
            }
        }
        canvas.refused = None;
        let t = canvas.t;
        if !needs_window && !even(t) && !(uniform(t) && self.turns_exactly(range.clone()))
            && !self.raises_thumb(range.clone()) && !self.holds_bar(batch, look.own, &range, t)
        {
            let picture = look.picture.and_then(|(at, under)| self.scene.picture_turn(at).map(|key| (key, under.t)));
            let before = batch.sources.len();
            let mut body = |batch: &mut Batch<'_>, inner: Canvas| {
                self.dressed(batch, look.own, range.clone(), inner)?;
                super::exit_groups::preserve(&mut batch.sources[before..]);
                Ok(())
            };
            if (look.mix.is_none() || !t.straight()) && turn_picture(look.origin, None, batch, canvas, &mut body, picture)? {
                return Ok(());
            }
            let mixes = !self.scene.exits.samples.is_empty() || self.layout.is_some_and(|layout| layout.contains_blend(look.own));
            canvas.refused = mixes.then_some(look.own);
        }
        let stretch = look.picture.and_then(|(at, under)| self.stretch(batch, at, range.end, under));
        if stretch.is_none() && look.fades && layer::loom_fade_begin() {
            let inner = Canvas {
                alpha: 1.,
                ..canvas
            };
            let (before, arrivals) = (batch.sources.len(), batch.arrivals.len());
            let joined = self.joined.clone();
            let (batch_joined, lenses, layer) = (batch.joined.len(), batch.lenses.len(), batch.marks.here());
            self.dressed(batch, look.own, range.clone(), inner)?;
            super::exit_groups::preserve(&mut batch.sources[before..]);
            let hosted = !self.frame.resources.hosted_pages().is_empty()
                && self.scene.commands[range.clone()].iter().any(|cmd| self.frame.hosted(cmd.instance).is_some());
            let clock = range.start.checked_sub(1).filter(|_| hosted).and_then(|at| self.scene.fade_turn(at));
            if Marks::close_layer(batch, layer, |batch| layer::fade_end(canvas.alpha as f32, batch.keeps_wholes || clock.is_some(), hosted)) {
                #[cfg(test)]
                media_fade(canvas.alpha);
                if let Some(clock) = clock {
                    super::stage(|s| s.put_group_fade(layer.1, clock));
                }
                super::exit_groups::note_fade(batch, self.scene, (look.own, range), layer, true);
                if super::stage(|s| s.frame.items.last().is_some_and(|item| super::exit_groups::sheet(item).is_some())) {
                    for (_, _, child) in batch.arrivals[arrivals..].iter_mut().filter(|(_, slot, _)| *slot == layer.1) {
                        std::rc::Rc::make_mut(child).sheets += 1;
                    }
                }
                return Ok(());
            }
            self.joined = joined;
            batch.joined.truncate(batch_joined);
            batch.lenses.truncate(lenses);
            batch.sources.truncate(before);
            #[cfg(feature = "capture")]
            {
                let previous = std::mem::replace(&mut batch.retrying, true);
                let result = self.dressed(batch, look.own, range, canvas);
                batch.retrying = previous;
                return result;
            }
        }
        let start = stage(|s| s.frame.items.len());
        self.dressed(batch, look.own, range, canvas)?;
        if let Some(stretch) = stretch {
            stage(|s| s.put_spin(start, stretch));
        }
        Ok(())
    }

    fn stretch(&self, batch: &Batch<'_>, at: usize, end: usize, under: Canvas) -> Option<host::soft::Spin> {
        let Step::Fill { shell, color } = self.scene.commands[end - 1].step else { return None };
        let clips = &batch.clips[..batch.depth];
        let (shape, is_round) = (shape(shell), shell.radii != [0.; 4]);
        if shape.needs_contour() || !under.t.straight() {
            return None;
        }
        host::soft::Spin::stretched(self.scene.picture_turn(at)?, under.t, shape, !clips.is_empty(), (color, under.alpha))
            .filter(|spin| spin.ends(stage(|s| s.scale)).is_some_and(|area| {
                clips.iter().all(|clip| area.intersect(clip.rect) == area && if is_round { !clip.reaches(area) } else { clip.holds(area) })
            }))
    }

    fn dressed(&mut self, batch: &mut Batch<'_>, own: u32, range: std::ops::Range<usize>, canvas: Canvas) -> Result<(), Error> {
        let scene = self.scene;
        let outer = (batch.exit_space, batch.scroll_snap);
        if let Some([x, y]) = scene.exits.turned(own) {
            (batch.exit_space, batch.scroll_snap) = (moved(-x, -y).then(canvas.t), [0.; 2]);
        }
        let result = self.held(batch, own, range, canvas);
        (batch.exit_space, batch.scroll_snap) = outer;
        result
    }

    fn held(&mut self, batch: &mut Batch<'_>, own: u32, range: std::ops::Range<usize>, canvas: Canvas) -> Result<(), Error> {
        let exits = &self.scene.exits;
        if !exits.is_open(own) || !exits.opens(range.start) {
            return self.inner(batch, range.start, range.end, canvas);
        }
        let before = batch.sources.len();
        let result = self.opened(batch, own, range, canvas);
        super::exit_groups::preserve(&mut batch.sources[before..]);
        result
    }

    fn moving_mask(&self, element: u32, effect: Effect) -> Option<MovingMask> {
        let bounds = match effect {
            Effect::Clip(shell) if shell.radii != [0.; 4] => shell.frame,
            Effect::Mask { kind: MaskKind::Path, bounds, .. } => bounds,
            _ => return None,
        };
        let mask = self.layout.filter(|_| self.masked_by_keyframes != Some(element))?.moving_mask(element)?;
        if mask.is_inverted == matches!(effect, Effect::Clip(_)) || !mask.is_inverted && mask.radius <= 0. {
            return None;
        }
        let origin = if mask.is_inverted { [bounds.x, bounds.y] } else { [bounds.x - mask.frame.x, bounds.y - mask.frame.y] };
        let frame = Frame { x: origin[0] + mask.frame.x, y: origin[1] + mask.frame.y, ..mask.frame };
        let region = Shell { frame, radii: [mask.radius; 4], smooth: mask.smooth == Some(true) };
        Some(MovingMask { region, origin, inverted: mask.is_inverted })
    }

    fn revealed(&mut self, batch: &mut Batch<'_>, owner: u32, body: std::ops::Range<usize>, canvas: Canvas, mask: MovingMask) -> Result<(), Error> {
        let canvas = if canvas.shifted { canvas } else { self.anchored(owner, mask.origin, canvas) };
        let canvas = Canvas { shifted: false, ..canvas };
        let Shell { frame, radii: [radius, ..], smooth } = mask.region;
        if frame.width <= 0. || frame.height <= 0. {
            return if mask.inverted { self.opened(batch, owner, body, canvas) } else { Ok(()) };
        }
        let t = canvas.t;
        let (x, y) = t.apply(frame.x, frame.y);
        let (sources, wholes, marks) = (batch.sources.len(), batch.wholes.len(), batch.marks.count());
        host::soft::reveal_begin();
        let drawn = self.opened(batch, owner, body, canvas);
        super::exit_groups::preserve(&mut batch.sources[sources..]);
        batch.wholes.truncate(wholes);
        let matrix = [t.a, t.b, t.c, t.d, x, y].map(|v| v as f32);
        host::soft::reveal_end([frame.width as f32, frame.height as f32], radius as f32, smooth, mask.inverted, matrix);
        batch.marks.drop_layer(marks);
        drawn
    }

    fn opened(&mut self, batch: &mut Batch<'_>, own: u32, range: std::ops::Range<usize>, canvas: Canvas) -> Result<(), Error> {
        super::exit_groups::clipped(batch, self.scene, own, range, canvas.alpha, |batch, range| self.walk(batch, range, canvas))
    }

    fn projected(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
        look: &Look,
        tilt: Tilt,
    ) -> Result<bool, Error> {
        let scene = self.scene;
        let live = batch.effects && !canvas.flat && canvas.t.straight();
        let panels = if live && !scene.glass.is_empty() && scene.allows_lenses() && !self.flat_glass() {
            let begin = scene.glass.partition_point(|(r, _)| (r.start as usize) < range.start);
            let end = scene.glass.partition_point(|(r, _)| (r.start as usize) < range.end);
            &scene.glass[begin..end]
        } else { &[] };
        let backdrops = &scene.projected_backdrops;
        let backdrop = live && backdrops.get(backdrops.partition_point(|&pos| (pos as usize) < range.start))
            .is_some_and(|&pos| (pos as usize) < range.end);
        if !backdrop && !panels.iter().any(|(_, style)| !style.baked) {
            return self.projected_part(batch, range, canvas, look, tilt, &[], None);
        }
        let draw = |painter: &mut Self, batch: &mut Batch<'_>, part: std::ops::Range<usize>, clips: &[(usize, Shell)]| -> Result<(), Error> {
            if !part.is_empty() && !painter.projected_part(batch, part.clone(), canvas, look, tilt, clips, None)? {
                painter.projected_body(batch, part, canvas, look, clips, None)?;
            }
            Ok(())
        };
        let mut clips = Vec::new();
        let mut first = range.start;
        let mut at = first;
        while at < range.end || !clips.is_empty() {
            if clips.last().is_some_and(|&(end, _)| end == at) {
                draw(self, batch, first..at, &clips)?;
                clips.pop();
                first = at;
                continue;
            }
            let (shell, filter) = match scene.commands[at].step {
                Step::Group { effect, end } => {
                    let end = end as usize;
                    if end <= at || end > clips.last().map_or(range.end, |&(last, _)| last) { return Err(Error::Group); }
                    if let Effect::Clip(shell) = effect {
                        if clips.len() == super::MAX_GROUP_DEPTH { return Err(Error::Limit); }
                        draw(self, batch, first..at, &clips)?;
                        clips.push((end, shell));
                        at += 1;
                        first = at;
                    } else {
                        at = end;
                    }
                    continue;
                }
                Step::Backdrop { shell, filter } if filter.blurs() => (shell, filter),
                Step::Fill { shell, .. } if !panels.is_empty() => {
                    let index = panels.partition_point(|(range, _)| range.start as usize <= at);
                    let Some(&(_, style)) = panels[..index].last().filter(|(panel, style)|
                        !style.baked && at < (panel.start + panel.count) as usize
                    ) else { at += 1; continue };
                    (shell, self.frost(style))
                }
                _ => { at += 1; continue; }
            };
            let Frame { x, y, .. } = tilt.place.frame;
            let [a, b, p, c, d, q, tx, ty, r] = Projection::flat(moved(-x, -y)).then(tilt.whole()).0.map(|v| v as f32);
            let place = crate::desktop::turn::Placement {
                flat: tiny_skia::Transform::from_row(a, b, c, d, tx, ty), depth: [p, q, r],
            };
            let end = at + 1;
            let [x, y, w, h] = placement(shell.frame);
            let Some(bounds) = place.area([x, y, x + w, y + h]) else { at = end; continue };
            let area = Frame {
                x: f64::from(f32::from(bounds.left())), y: f64::from(f32::from(bounds.top())),
                width: f64::from(f32::from(bounds.size.width)), height: f64::from(f32::from(bounds.size.height)),
            };
            draw(self, batch, first..at, &clips)?;
            let layer = batch.marks.here();
            let drawn = if let Some(back) = canvas.t.inverse() && grouped(batch, area, false).is_some() {
                let sample = Shell { frame: back.bounds(area), radii: [0.; 4], smooth: false };
                let blurred = self.frosted(batch, Canvas { alpha: 1., ..canvas }, sample, filter);
                host::loom_group_next();
                let mask = self.projected_part(batch, at..end, canvas, look, tilt, &clips, Some(shell));
                let done = Marks::close_group(batch, layer, || host::loom_group_end(0, 1.));
                mask? && blurred && done
            } else { false };
            if !drawn { draw(self, batch, at..end, &clips)?; }
            first = end;
            at = end;
        }
        if first == range.start {
            return self.projected_part(batch, range, canvas, look, tilt, &[], None);
        }
        draw(self, batch, first..range.end, &clips)?;
        Ok(true)
    }

    fn projected_body(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
        look: &Look,
        clips: &[(usize, Shell)],
        mask: Option<Shell>,
    ) -> Result<(), Error> {
        if let Some(((_, clip), inner)) = clips.split_first() {
            return clipped(batch, canvas, shape(*clip), |batch| self.projected_body(batch, range, canvas, look, inner, mask));
        }
        match mask {
            Some(shell) => fill(batch, canvas, shape(shell), [1.; 4]),
            None => self.dressed(batch, look.own, range, canvas),
        }
    }

    fn projected_part(
        &mut self,
        batch: &mut Batch<'_>,
        range: std::ops::Range<usize>,
        canvas: Canvas,
        look: &Look,
        tilt: Tilt,
        inner_clips: &[(usize, Shell)],
        mask: Option<Shell>,
    ) -> Result<bool, Error> {
        let Frame { x, y, .. } = tilt.place.frame;
        let scale = super::stage(|s| f64::from(s.scale));
        let (size, _) = tilt.raster(visible(batch), scale);
        let turn = Projection::flat(scaled(1. / size)).then(tilt.whole());
        if !turn.is_finite() || !(size > 0. && size.is_finite()) || !host::soft::loom_turn_begin() {
            return Ok(false);
        }
        let inner = Canvas {
            t: moved(-x, -y).then(scaled(size)),
            alpha: 1.,
            flat: true,
            shifted: false,
            refused: None,
            ..canvas
        };
        let (clips, depth, marks) = (batch.clips, batch.depth, batch.marks.count());
        let place = scaled(1. / size).then(moved(x, y)).then(canvas.t);
        let result = captured(batch, place, |batch| self.projected_body(batch, range, inner, look, inner_clips, mask));
        batch.marks.drop_layer(marks);
        for clip in &clips[..depth] {
            let shape = clip.points(scale);
            let [x, y, w, h] = placement(shape.frame);
            let [a, b, c, d] = shape.radii;
            host::soft::loom_turn_clip(x, y, w, h, a, b, c, d);
        }
        let [a, b, p, c, d, q, tx, ty, r] = turn.0.map(|v| v as f32);
        host::soft::loom_turn_depth(p, q, r);
        let alpha = if result.is_ok() { canvas.alpha as f32 } else { f32::NAN };
        let done = host::soft::loom_turn_end(a, b, c, d, tx, ty, alpha);
        result?;
        Ok(done)
    }

    fn placed(&self, own: u32, origin: [f64; 2], outer: Canvas, turns: Affine) -> Canvas {
        let mut canvas = self.under(own, origin, outer);
        canvas.t = turns.then(canvas.t);
        canvas.transformed = Some(own);
        canvas
    }

    fn under(&self, own: u32, origin: [f64; 2], outer: Canvas) -> Canvas {
        if outer.shifted { outer } else { self.anchored(own, origin, outer) }
    }

    fn leaving_wave(
        &self,
        batch: &Batch<'_>,
        at: usize,
        item: usize,
        offset: [f64; 2],
        t: Affine,
    ) -> Option<(usize, super::exit_groups::Wave)> {
        if batch.hosted_depth != 0 || self.scene.exits.sources.is_empty() {
            return None;
        }
        let key = stage(|s| s.frame.items.get(item).and_then(|item| super::exit_groups::outline_key(&item.shape)))?;
        let element = self.scene.commands.get(at)?.element;
        let before = self.scene.commands[..at].iter().rev();
        let layer = before.take_while(|c| c.element == element && matches!(c.step, Step::Path { .. })).count();
        let id = self.layout?.identity(element).0;
        Some((item, super::exit_groups::Wave { id, layer, offset, t, key }))
    }

    fn anchored(&self, element: u32, origin: [f64; 2], mut canvas: Canvas) -> Canvas {
        if canvas.transformed != Some(element)
            && even(canvas.t)
            && let Some([x, y]) = self.layout.and_then(|p| p.fractional_origin(element, origin))
        {
            let scale = super::stage(|s| f64::from(s.scale));
            let (left, top) = canvas.t.apply(x, y);
            let anchor = Edges { left, top, right: left, bottom: top }.device(scale, false);
            canvas.t.tx += anchor.left / scale - left;
            canvas.t.ty += anchor.top / scale - top;
        }
        canvas
    }

    fn has_fractional(&self, element: u32) -> bool {
        self.layout.is_some_and(|layout| loom_render::clip::is_fractional(layout, element))
    }

    fn between(&self, element: u32, frame: Frame, canvas: Canvas) -> bool {
        self.is_between(element, canvas)
            && loom_render::clip::off_grid(canvas.t.bounds(frame), stage(|s| f64::from(s.scale)))
    }

    fn is_between(&self, element: u32, canvas: Canvas) -> bool {
        even(canvas.t) && self.layout.is_some_and(|layout| {
            loom_render::clip::is_fractional(layout, element) || canvas.shifted && layout.element_needs_layer(element)
        })
    }

    fn under_leaf(&self, step: Step, range: std::ops::Range<usize>, outer: Canvas) -> Canvas {
        let first = self.scene.commands[range.start];
        let mut canvas = match first.step {
            Step::Group { effect: Effect::Transform(_), .. } => Canvas {
                transformed: Some(first.element),
                ..self.under(first.element, self.scene.turn_origin(range.start), outer)
            },
            _ => outer,
        };
        if let Step::Path { frame, .. } = step {
            let placed = self.anchors.frame(range.end - 1, frame);
            if !canvas.shifted { canvas = self.anchored(first.element, [placed.x, placed.y], canvas); }
            canvas.t = moved(placed.x - frame.x, placed.y - frame.y).then(canvas.t);
        }
        canvas
    }

    fn inner(
        &mut self,
        batch: &mut Batch<'_>,
        first: usize,
        end: usize,
        canvas: Canvas,
    ) -> Result<(), Error> {
        if first >= end {
            return Ok(());
        }
        let command = self.scene.commands[first];
        if canvas.refused.is_some_and(|own| own != command.element) {
            return self.walk(batch, first..end, canvas);
        }
        if let Some(last) = self.group_glass(batch, canvas, first, end)? {
            return self.walk(batch, last..end, canvas);
        }
        let Step::Group { effect, end: last } = command.step else {
            return self.walk(batch, first..end, canvas);
        };
        let last = last as usize;
        let body = first + 1..last;
        if let Some(mask) = self.moving_mask(command.element, effect) {
            let outer = self.masked_by_keyframes.replace(command.element);
            let drawn = self.revealed(batch, command.element, body, canvas, mask);
            self.masked_by_keyframes = outer;
            drawn?;
            return self.walk(batch, last..end, canvas);
        }
        match effect {
            Effect::Capture(_) => return Err(Error::Effect),
            Effect::Composite(frame) => {
                let (area, layer) = (canvas.t.bounds(frame), batch.marks.here());
                let is_radial = self.layout.is_some_and(|layout| layout.layout.tree.n(command.element).kind == Kind::RadialProgress);
                let (inner, opacity) = if is_radial { (Canvas { alpha: 1., ..canvas }, canvas.alpha) } else { (canvas, 1.) };
                if area.width > 0. && area.height > 0. && grouped(batch, area, true).is_some() {
                    let before = batch.sources.len();
                    super::exit_groups::walk(batch, self.scene, body, inner.alpha, |batch, range| self.walk(batch, range, inner))?;
                    super::exit_groups::preserve(&mut batch.sources[before..]);
                    if !Marks::close_group(batch, layer, || host::loom_group_end(1, opacity as f32)) {
                        return Err(Error::Effect);
                    }
                }
            }
            Effect::Clip(shell) | Effect::Viewport(shell) => {
                let frame = shell.frame;
                let canvas = if !canvas.shifted {
                    self.anchored(command.element, [frame.x, frame.y], canvas)
                } else {
                    canvas
                };
                let mixes = canvas.mixing || self.layout.is_some_and(|layout| layout.contains_blend(command.element));
                #[cfg(test)]
                let mixes = mixes && BLEND_CAPTURE.get();
                if !mixes && self.between(command.element, frame, canvas)
                    && !self.layout.is_some_and(|layout| matches!(layout.layout.tree.n(command.element).kind, Kind::Scroll | Kind::HScroll))
                {
                    let mut draw = |batch: &mut Batch<'_>, inner: Canvas| self.walk(batch, body.clone(), inner);
                    if turned([frame.x, frame.y], Some(shape(shell)), batch, canvas, &mut draw)? {
                        return Ok(());
                    }
                }
                let bend = self.layout
                    .filter(|layout| self.blurs == 0 && layout.bends_bottom(command.element))
                    .and_then(|_| ScrollBend::new(canvas.t, shape(shell), &batch.clips[..batch.depth], stage(|s| f64::from(s.scale))));
                let mut descend = |batch: &mut Batch<'_>| {
                    let (outer, viewport) = (batch.scroll_snap, batch.viewport);
                    let mut strip = None;
                    let mut canvas = Canvas { shifted: false, ..canvas };
                    if let Some(layout) = self.layout
                        && layout.layout.tree.nodes.get(command.element as usize)
                            .is_some_and(|node| matches!(node.kind, Kind::Scroll | Kind::HScroll))
                    {
                        if let Some(covered) = self.scene.scroll_coverage(&body)
                            && bend.is_none() && even(canvas.t) && canvas.alpha == 1. && !canvas.mixing
                            && batch.depth == 0 && batch.blend.is_none() && layout.layout.tree.n(command.element).kind == Kind::Scroll
                        {
                            let covered = canvas.t.bounds(covered);
                            strip = stage(|s| s.begin_strip(covered.y, covered.y + covered.height));
                        }
                        let offset = layout.layout.tree.offset(command.element);
                        let scale = stage(|s| f64::from(s.scale));
                        let [x, y] = loom_render::clip::scroll_shift(canvas.t, [offset.x, offset.y], scale);
                        batch.scroll_snap = [outer[0] + x, outer[1] + y];
                        batch.viewport = Some(moved(frame.x, frame.y).then(canvas.t));
                        canvas.t = moved(x, y).then(canvas.t);
                    }
                    let draw = |painter: &mut Self, batch: &mut Batch<'_>| {
                        super::exit_groups::clipped(batch, painter.scene, command.element, body.clone(), canvas.alpha, |batch, range| painter.walk(batch, range, canvas))
                    };
                    let result = match bend {
                        Some(bend) => self.bent(batch, bend, draw),
                        None => draw(self, batch),
                    };
                    if let Some(strip) = strip { stage(|s| s.end_strip(strip)); }
                    (batch.scroll_snap, batch.viewport) = (outer, viewport);
                    result
                };
                if matches!(effect, Effect::Viewport(_)) {
                    descend(batch)?;
                } else {
                    let cut = super::exit_groups::open(batch, canvas.t, shell, false);
                    batch.marks.round = None;
                    clipped(batch, Canvas { mixing: mixes, ..canvas }, shape(shell), descend)?;
                    super::exit_groups::close(batch, cut);
                }
            }
            Effect::Shadow {
                offset: [dx, dy],
                radius,
                color,
            } => {
                let (t, layer) = (canvas.t, batch.marks.here());
                host::soft::loom_shade_begin();
                let result = self.held(batch, command.element, body, canvas);
                Marks::close_shadow(batch, layer, || host::soft::loom_shade_end(
                    (dx * t.a + dy * t.c) as f32,
                    (dx * t.b + dy * t.d) as f32,
                    (radius * t.magnitude()) as f32,
                    packed(color, 1.),
                ));
                result?;
            }
            Effect::Replicate { copies, frame } => {
                self.repeated(batch, body, canvas, copies, frame)?;
            }
            Effect::TextReveal { frame, .. } => {
                let Some(bands) = self.frame.resources.reveal_bands(command.instance)? else {
                    self.walk(batch, body, canvas)?;
                    return Ok(());
                };
                for &band in bands {
                    if band.width <= 0. || band.height <= 0. {
                        continue;
                    }
                    let region = Frame { x: frame.x + band.x, y: frame.y + band.y, ..band };
                    let shell = Shell { frame: region, radii: [0.; 4], smooth: false };
                    clipped(batch, canvas, shape(shell), |batch| self.walk(batch, body.clone(), canvas))?;
                }
            }
            Effect::Replica { transform, opacity } => {
                let inner = Canvas {
                    t: placed(transform).then(canvas.t),
                    alpha: canvas.alpha * opacity,
                    ..canvas
                };
                self.walk(batch, body, inner)?;
            }
            Effect::Mask {
                kind,
                bounds,
                stencil,
                operand,
            } => {
                let split = if kind == MaskKind::Content {
                    (stencil as usize).clamp(body.start, body.end)
                } else {
                    body.end
                };
                let index = operand;
                let operand = self.scene.masks.get(index as usize).ok_or(Error::Index)?;
                self.masked(
                    batch,
                    command.element,
                    body.start..split,
                    split..body.end,
                    canvas,
                    kind,
                    bounds,
                    operand,
                    index,
                )?;
            }
            Effect::AlphaFilter(filter) => {
                self.alpha_filter(batch, command.element, body, canvas, filter)?;
            }
            Effect::Shader { shell, shader } => {
                self.shader_effect(batch, command.element, body, canvas, shell, shader)?;
            }
            Effect::Transform(_)
            | Effect::Project { .. }
            | Effect::Mix(_)
            | Effect::Opacity(_)
            | Effect::Blur(_) => {
                self.element(batch, first, last, canvas)?;
            }
        }
        self.walk(batch, last..end, canvas)
    }

    fn alpha_filter(
        &mut self,
        batch: &mut Batch<'_>,
        owner: u32,
        body: std::ops::Range<usize>,
        canvas: Canvas,
        index: u32,
    ) -> Result<(), Error> {
        let Some(&filter) = self.scene.filters.get(index as usize) else {
            return Err(Error::Index);
        };
        let bounds = filter.frame;
        if !canvas.t.straight() || bounds.width <= 0. || bounds.height <= 0. {
            return self.held(batch, owner, body, canvas);
        }
        let area = canvas.t.bounds(bounds);
        let reach = (filter.radius.abs() + 3. * filter.blur) * canvas.t.a.max(canvas.t.d);
        if self.stops_bend(batch, area, 0.) {
            return Ok(());
        }
        host::soft::effect_begin(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
            reach as f32,
        );
        let layer = batch.marks.here();
        let result = self.held(batch, owner, body, canvas);
        let [gain, bias] = filter.threshold.unwrap_or([1., 0.]);
        let [r, g, b, a] = filter.tint;
        let arguments = [
            [filter.radius as f32, filter.blur as f32, gain as f32, bias as f32],
            [r as f32, g as f32, b as f32, a as f32],
            [if filter.invert { 1. } else { 0. }, 0., 0., 0.],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
            [0.; 4],
        ];
        for v in arguments {
            crate::desktop::shader::loom_shader_argument(v[0], v[1], v[2], v[3]);
        }
        let _ = Marks::close_picture(batch, layer, |_| host::soft::effect_end(
            9,
            0.,
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
            bounds.width as f32,
            bounds.height as f32,
            &[],
            0,
            [],
        ));
        result
    }

    fn shader_effect(
        &mut self,
        batch: &mut Batch<'_>,
        owner: u32,
        body: std::ops::Range<usize>,
        canvas: Canvas,
        shell: Shell,
        index: u32,
    ) -> Result<(), Error> {
        let shader = self.scene.shaders.get(index as usize).ok_or(Error::Index)?;
        let effect = self.frame.resources.effect(&shader.name);
        let Some(code) = (match &*shader.name {
            _ if effect.is_some() => effect.map(|effect| FIRST_PROGRAM + effect.program),
            "grayscale" => Some(0u32),
            "tint" => Some(1),
            "shimmer" => Some(2),
            "noise" => Some(3),
            "wave" => Some(4),
            "ripple" => Some(5),
            "pixellate" => Some(6),
            "mosaic" => Some(7),
            "glow" => Some(8),
            "identity" => Some(10),
            "scatter" => Some(11),
            _ => None,
        }) else {
            return self.held(batch, owner, body, canvas);
        };
        let bounds = shell.frame;
        if !canvas.t.straight() || bounds.width <= 0. || bounds.height <= 0. {
            return self.held(batch, owner, body, canvas);
        }
        let passes = &shader.blurs;
        if code == 0 && passes.is_empty() && shader.arguments[0][0] <= 0. {
            return self.held(batch, owner, body, canvas);
        }
        if code == 10 && passes.is_empty() {
            return self.held(batch, owner, body, canvas);
        }
        let read = match effect {
            Some(effect) if effect.reaches => "",
            Some(_) => "identity",
            None => &*shader.name,
        };
        let spread = effect_reach(read, &shader.arguments, &shader.blurs, [bounds.width, bounds.height]);
        let area = canvas.t.bounds(bounds);
        let reach = spread * canvas.t.a.max(canvas.t.d);
        if self.stops_bend(batch, area, 0.) {
            return Ok(());
        }
        let arguments = shader.arguments;
        let inputs = effect.and_then(|effect| effect.inputs.get(&index));
        let seconds = shader.seconds;
        let columns = shader.columns;
        host::soft::effect_begin(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
            reach as f32,
        );
        let layer = batch.marks.here();
        let result = self.held(batch, owner, body, canvas);
        for v in arguments {
            crate::desktop::shader::loom_shader_argument(v[0], v[1], v[2], v[3]);
        }
        let passes = passes.iter().map(|pass| {
            let [x, y, w, h] = pass.within;
            [pass.radius[0], pass.radius[1], pass.flags as f32, x, y, w, h]
        });
        let shown = Marks::close_picture(batch, layer, |_| {
            if let Some(inputs) = inputs {
                crate::desktop::shader_texture::bind(inputs);
            }
            host::soft::effect_end(
                code,
                seconds,
                area.x as f32,
                area.y as f32,
                area.width as f32,
                area.height as f32,
                bounds.width as f32,
                bounds.height as f32,
                shader.starts.as_slice(),
                columns,
                passes,
            )
        });
        if shown && result.is_ok() && let Some(frames) = self.layout.and_then(|page| self.scene.effect_frames(page, owner)) {
            batch.effect_frames.push(frames.clone());
        }
        result
    }

    fn repeated(
        &mut self,
        batch: &mut Batch<'_>,
        body: std::ops::Range<usize>,
        canvas: Canvas,
        copies: Replicas,
        frame: Frame,
    ) -> Result<(), Error> {
        let (x, y) = (frame.x + frame.width / 2., frame.y + frame.height / 2.);
        let (sin, cos) = copies.rotation.sin_cos();
        let step = scaled(copies.scale)
            .then(Affine {
                a: cos,
                b: sin,
                c: -sin,
                d: cos,
                ..Affine::IDENTITY
            })
            .then(moved(copies.offset[0], copies.offset[1]));
        let mut place = Affine::IDENTITY;
        for copy in 0..copies.count {
            let opacity = copies.opacity(copy);
            if opacity <= 0. {
                break;
            }
            let t = moved(-x, -y).then(place).then(moved(x, y)).then(canvas.t);
            let inner = Canvas {
                t,
                alpha: canvas.alpha * opacity,
                ..canvas
            };
            self.walk(batch, body.clone(), inner)?;
            place = place.then(step);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn masked(
        &mut self,
        batch: &mut Batch<'_>,
        owner: u32,
        body: std::ops::Range<usize>,
        stencil: std::ops::Range<usize>,
        canvas: Canvas,
        kind: MaskKind,
        bounds: Frame,
        operand: &MaskOperand,
        index: u32,
    ) -> Result<(), Error> {
        let holds = self.scene.exits.leaves_from(owner);
        let bare = |element: u32| {
            element == owner
                && !holds
                && self
                    .layout
                    .is_none_or(|p| p.layout.tree.nodes.get(owner as usize).is_some_and(|n| n.kids.count == 0))
        };
        let mut trace = None;
        let mut image = None;
        let mut kind = kind;
        if let MaskOperand::Image { slice, asset_scale, fallback, .. } = operand {
            if let Some(asset) = self.frame.resources.mask_image(index) {
                let mut drawing = ImageDrawing::default();
                let size = if let Some(scale) = asset_scale.filter(|v| v.is_finite() && *v > 0.) {
                    loom_render::runtime::Size {
                        width: f64::from(host::media::loom_image_width(asset.handle)) / scale,
                        height: f64::from(host::media::loom_image_height(asset.handle)) / scale,
                    }
                } else { asset.size };
                let ink = if batch.depth == 0
                    && !holds
                    && let [command] = self.scene.commands[body.clone()]
                    && command.element == owner
                    && self.layout.is_none_or(|p| p.is_bare_fill(owner))
                    && let Step::Fill { shell, color } = command.step
                    && shell.radii == [0.; 4]
                    && shell.frame == bounds
                {
                    Some(packed(color, 1.))
                } else {
                    None
                };
                if ink.is_some_and(|ink| ink & 0xff == 0) {
                    return Ok(());
                }
                let picture = Picture {
                    handle: asset.handle, time: asset.time,
                    shape: BoxShape { frame: bounds, ..Default::default() },
                    image: bounds, tint: Some(ink.unwrap_or(0xffffffff)), opacity: 1., grows: asset.grows,
                };
                drawing.prepare(picture, Placement::parse(slice.as_deref().unwrap_or("fit")).unwrap_or_default(),
                    size, canvas.t, stage(|s| f64::from(s.scale)), asset.viewport)?;
                if ink.is_some() {
                    return list(batch, canvas, drawing.list(), canvas.alpha);
                }
                image = Some(drawing);
            } else if let Some(fallback) = fallback {
                kind = *fallback;
            } else {
                return self.opened(batch, owner, body, canvas);
            }
        }
        let still = !self.layout.is_some_and(|p| p.moves(owner));
        let extent = match (kind, operand) {
            (MaskKind::Sweep | MaskKind::Shimmer, _) => {
                return self.swept(batch, owner, body, canvas, kind, bounds, operand);
            }
            (MaskKind::Content, _) => {
                if stencil.is_empty() {
                    return Ok(());
                }
                let mask = self.layout.and_then(|layout| layout.mask_frame(owner));
                let inner = Edges::frame(mask.map_or(bounds, |mask| moved(bounds.x, bounds.y).bounds(mask)));
                let whole = Edges::frame(bounds);
                canvas.t.bounds(
                    Edges {
                        left: whole.left.min(inner.left),
                        top: whole.top.min(inner.top),
                        right: whole.right.max(inner.right),
                        bottom: whole.bottom.max(inner.bottom),
                    }
                    .points(1.),
                )
            }
            (
                _,
                MaskOperand::Path {
                    data,
                    outline,
                    stroke,
                    trim,
                    join,
                    ..
                },
            ) => {
                let Some(mut found) = parsed(drawing::Outline::Text(data), [0.; 2]) else {
                    return Ok(());
                };
                if let Some([start, end]) = *trim {
                    if *stroke <= 0. {
                        return Ok(());
                    }
                    let mut part = Outline::default();
                    self.outlines.trace(&found.verbs, &found.points, Trim { start, end, ..Default::default() }, &mut part)?;
                    if part.verbs.is_empty() {
                        return Ok(());
                    }
                    found = std::rc::Rc::new(Trace { verbs: part.verbs, points: part.points, bounds: found.bounds });
                }
                if still
                    && batch.depth == 0
                    && *stroke == 0.
                    && outline.is_empty()
                    && let [command] = self.scene.commands[body.clone()]
                    && bare(command.element)
                    && let Step::Fill { shell, color } = command.step
                    && shell.radii == [0.; 4]
                    && shell.frame == bounds
                    && loom_render::clip::path_fits_fill(bounds, found.bounds)
                {
                    return Self::path_mask(
                        batch,
                        canvas,
                        bounds,
                        operand,
                        &found,
                        packed(color, canvas.alpha),
                        None,
                    );
                }
                if trim.is_none()
                    && batch.depth == 0
                    && canvas.alpha == 1.
                    && even(canvas.t)
                    && let [command] = self.scene.commands[body.clone()]
                    && bare(command.element)
                {
                    let single_stroke = match outline.as_slice() {
                        [] => *stroke > 0.,
                        [width] => *width > 0.,
                        _ => false,
                    };
                    let direct = match command.step {
                        Step::Fill { shell, color }
                            if single_stroke
                                && shell.radii == [0.; 4]
                                && shell.frame == bounds
                                && color[3] == 1.
                                && self.layout.is_none_or(|p| p.is_bare_stroke_fill(owner)) =>
                        {
                            Some((packed(color, 1.), None))
                        }
                        Step::Shade { .. } => loom_render::scene_strokes::mask_gradient(
                            self.scene,
                            command.step,
                            operand,
                            bounds,
                            found.bounds,
                            &found.verbs,
                            &found.points,
                        ).map(|brush| (brush.1[0].color, Some(brush))),
                        _ => None,
                    };
                    if let Some((color, brush)) = direct {
                        let scale = stage(|s| f64::from(s.scale));
                        let clip = BoxShape {
                            frame: Edges::frame(canvas.t.bounds(bounds)).device(scale, false).points(scale),
                            ..Default::default()
                        };
                        return clipped(batch, Canvas { t: Affine::IDENTITY, ..canvas }, clip, |batch| {
                            Self::path_mask(batch, canvas, bounds, operand, &found, color, brush)
                        });
                    }
                }
                let reach = outline.iter().copied().fold(*stroke, f64::max);
                let reach = if *join == Join::Miter {
                    5. * reach
                } else {
                    reach
                };
                let reach = reach * canvas.t.magnitude();
                let mut area = canvas
                    .t
                    .bounds(moved(bounds.x, bounds.y).bounds(found.bounds));
                area.x -= reach;
                area.y -= reach;
                area.width += 2. * reach;
                area.height += 2. * reach;
                trace = Some(found);
                area
            }
            (MaskKind::Image, _) => canvas.t.bounds(bounds),
            _ => {
                let Some(shell) = kind.shell(bounds) else {
                    return self.opened(batch, owner, body, canvas);
                };
                if still
                    && batch.depth == 0
                    && let [command] = self.scene.commands[body.clone()]
                    && bare(command.element)
                    && let Step::Fill { shell: own, color } = command.step
                    && loom_render::clip::can_fill_mask(
                        self.layout.and_then(|p| p.layout.tree.nodes.get(command.element as usize)).map(|n| n.kind),
                        own.radii, shell.radii,
                    )
                {
                    return fill(batch, canvas, shape(shell), color);
                }
                canvas.t.bounds(shell.frame)
            }
        };
        if extent.width <= 0. || extent.height <= 0. {
            return Ok(());
        }
        let layer = batch.marks.here();
        if grouped(batch, extent, false).is_none() {
            return Ok(());
        }
        let before = batch.sources.len();
        let drawn = self.opened(batch, owner, body, canvas);
        super::exit_groups::preserve(&mut batch.sources[before..]);
        host::loom_group_next();
        let ink = Canvas {
            alpha: 1.,
            ..canvas
        };
        let blend = batch.blend.take();
        let cut = unclipped(batch, |batch| match (kind, operand, &trace) {
            (MaskKind::Content, ..) => self.walk(batch, stencil, ink),
            (MaskKind::Image, ..) => list(batch, ink, image.as_ref().ok_or(Error::Resource)?.list(), 1.),
            (_, MaskOperand::Path { .. }, Some(trace)) => {
                Self::path_mask(batch, ink, bounds, operand, trace, 255, None)
            }
            _ => match kind.shell(bounds) {
                Some(shell) => fill(batch, ink, shape(shell), BLACK),
                None => Ok(()),
            },
        });
        batch.blend = blend;
        let done = Marks::close_group(batch, layer, || host::loom_group_end(0, 1.));
        drawn?;
        cut?;
        done.then_some(()).ok_or(Error::Effect)
    }

    fn path_mask(
        batch: &mut Batch<'_>,
        canvas: Canvas,
        bounds: Frame,
        operand: &MaskOperand,
        trace: &Trace,
        color: u32,
        brush: Option<(Gradient, [ColorStop; 2])>,
    ) -> Result<(), Error> {
        let MaskOperand::Path {
            outline,
            stroke,
            cap: ends,
            join: turns,
            even_odd,
            ..
        } = operand
        else {
            return Ok(());
        };
        let place = moved(bounds.x, bounds.y);
        let mut widths = if outline.is_empty() && *stroke > 0. {
            vec![*stroke]
        } else {
            outline.clone()
        };
        let stops: &[ColorStop] = brush.as_ref().map_or(&[], |(_, stops)| stops);
        let mut paint = |style: PathStyle| {
            let path = Path {
                verbs: TableRange {
                    start: 0,
                    count: trace.verbs.len() as u32,
                },
                coordinates: TableRange {
                    start: 0,
                    count: trace.points.len() as u32,
                },
                transform: place,
                style,
                color,
                gradient: brush.as_ref().map(|(gradient, _)| *gradient),
            };
            list(
                batch,
                canvas,
                DisplayList {
                    commands: &[Draw::Path(0)],
                    paths: &[path],
                    verbs: &trace.verbs,
                    coordinates: &trace.points,
                    stops,
                    ..Default::default()
                },
                1.,
            )
        };
        if widths.is_empty() {
            return paint(PathStyle::Fill {
                even_odd: *even_odd,
            });
        }
        let line = |width: f64| PathStyle::Stroke {
            width: width as f32,
            miter: 10.,
            cap: cap(*ends),
            join: join(*turns),
            dash: TableRange::default(),
        };
        if !*even_odd {
            for width in widths {
                paint(line(width))?;
            }
            return Ok(());
        }
        widths.sort_by(|a, b| b.total_cmp(a));
        let mut rings: Vec<f64> = Vec::with_capacity(widths.len());
        for width in widths {
            if rings.last() == Some(&width) {
                rings.pop();
            } else {
                rings.push(width);
            }
        }
        for (index, &width) in rings.iter().enumerate() {
            if index % 2 == 0 {
                paint(line(width))?;
            } else {
                host::loom_group_next();
                paint(line(width))?;
                host::loom_group_end(2, 1.);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn swept(
        &mut self,
        batch: &mut Batch<'_>,
        owner: u32,
        body: std::ops::Range<usize>,
        canvas: Canvas,
        kind: MaskKind,
        bounds: Frame,
        operand: &MaskOperand,
    ) -> Result<(), Error> {
        let band = self
            .scene
            .mask_bands
            .iter()
            .find(|(group, _)| *group as usize + 1 == body.start)
            .map(|(_, band)| *band)
            .or_else(|| operand.at(bounds.width, 0.));
        let (Some(band), true) = (band, canvas.t.straight()) else {
            return self.opened(batch, owner, body, canvas);
        };
        let mut sweep = Sweep {
            operand: operand.clone(),
            width: bounds.width,
            area: canvas.t.bounds(bounds),
            is_wide: kind == MaskKind::Sweep,
            by: canvas.t.a,
            from: canvas.t.tx + bounds.x * canvas.t.a,
            record: Default::default(),
            clips: Vec::new(),
            first: None,
        };
        let strips = sweep.strips(Some(band), 1., [0.; 2]);
        if strips.is_empty() {
            return Ok(());
        }
        let count = || stage(|s| s.frame.items.len());
        let scene = self.scene;
        let sources = &scene.exits.sources;
        let leaves = batch.hosted_depth == 0 && sources.iter().any(|source| source.start < body.start && body.end <= source.end);
        let mut record = None;
        if leaves || sources.iter().any(|source| body.contains(&source.start)) {
            let (departing, joined) = (self.departing.clone(), self.joined.clone());
            super::exit_groups::keep(batch, |batch| {
                let start = count();
                self.opened(batch, owner, body.clone(), canvas)?;
                let repeats = |item: &host::Item| !matches!(item.shape, host::Shape::Glass(_) | host::Shape::Backdrop(_) | host::Shape::Group(..));
                record = super::swap_groups::copied(start..count()).filter(|record| leaves && record.items.iter().all(repeats));
                Ok(())
            })?;
            (self.departing, self.joined) = (departing, joined);
        }
        let (start, swept) = (count(), batch.sweeps.len());
        let (kept, had_edge) = (batch.sources.len(), std::mem::replace(&mut batch.has_edge, true));
        for (strip, share) in strips {
            let [x, y, w, h] = placement(strip);
            host::loom_clip_push(x, y, w, h);
            let inner = Canvas {
                alpha: canvas.alpha * share,
                ..canvas
            };
            let result = self.opened(batch, owner, body.clone(), inner);
            batch.sources.truncate(kept);
            host::loom_clip_pop();
            result?;
        }
        batch.has_edge = had_edge;
        batch.sweeps.truncate(swept);
        if let Some(record) = record && start < count() {
            (sweep.clips, sweep.first) = stage(|s| {
                let shown = &s.frame.items[start..];
                (shown.iter().map(|item| item.clip).collect(), Some(std::mem::discriminant(&shown[0].shape)))
            });
            sweep.record = record;
            batch.sweeps.push((start, std::rc::Rc::new(sweep)));
        }
        Ok(())
    }

    fn step(
        &mut self,
        batch: &mut Batch<'_>,
        at: usize,
        step: Step,
        canvas: Canvas,
    ) -> Result<(), Error> {
        let scene = self.scene;
        let command = scene.commands[at];
        if matches!(step, Step::Fill { .. } | Step::Shade { .. })
            && let Some(mixed) = self.mixed_fill.take_if(|(own, _)| *own == command.element)
        {
            let outer = batch.blend.replace(mixed.1);
            let result = self.step(batch, at, step, canvas);
            (batch.blend, self.mixed_fill) = (outer, Some(mixed));
            return result;
        }
        match step {
            Step::Group { .. } => Err(Error::Group),
            Step::Fill { shell, color } => {
                let alpha = color[3] * canvas.alpha;
                let record = batch.keeps_wholes && alpha != 1. && (alpha * 255.).fract() != 0.;
                let turning = batch.keeps_wholes && !scene.exits.slides.is_empty() && !canvas.t.straight();
                let fade = scene.scroller_at(at);
                let start = (record || turning || fade.is_some()).then(|| stage(|s| s.frame.items.len()));
                solid(batch, canvas, shell, color, self.between(command.element, shell.frame, canvas))?;
                if let (Some(start), Some(clock)) = (start, fade) {
                    let separate = canvas.alpha == 1. && !canvas.mixing && canvas.t.straight()
                        && (batch.depth == 0 || !batch.keeps_wholes) && batch.blend.is_none();
                    if !separate || !stage(|s| s.put_fade(start, clock)) {
                        batch.ask(clock.sample(crate::desktop::window::staged_at()).1);
                    }
                }
                if let Some(start) = start && turning {
                    super::exit_groups::turned_fill(batch, start, shape(shell), canvas.t);
                }
                if let Some(start) = start && record {
                    let end = stage(|s| s.frame.items.len());
                    for at in start..end {
                        batch.exit_alphas.insert(at, super::exit_groups::Alpha::Fill(alpha));
                    }
                }
                Ok(())
            }
            Step::Shadow {
                shell,
                offset,
                radius,
                color,
            } => {
                let alpha = color[3] * canvas.alpha;
                let color = packed(color, canvas.alpha);
                if color & 255 == 0 || shell.frame.width <= 0. || shell.frame.height <= 0. {
                    return Ok(());
                }
                let shadow = Shadow {
                    shape: shape(shell),
                    offset: offset.map(|v| v as f32),
                    blur: radius as f32,
                    spread: 0.,
                    inset: false,
                    color,
                };
                let capture = batch.hosted_depth == 0 && !scene.exits.sources.is_empty() && canvas.t.straight();
                let start = capture.then(|| stage(|s| s.frame.items.len()));
                list(
                    batch,
                    canvas,
                    DisplayList {
                        commands: &[Draw::Shadow(0)],
                        shadows: &[shadow],
                        ..Default::default()
                    },
                    1.,
                )?;
                if let Some(at) = start && stage(|s| s.frame.items.len()) > at {
                    batch.exit_alphas.insert(at, super::exit_groups::Alpha::Shadow(alpha));
                }
                Ok(())
            }
            Step::Shade { shell, gradient } => {
                let between = self.between(command.element, shell.frame, canvas);
                self.shade(batch, canvas, shell, between, gradient)
            }
            Step::Border { shell, stroke } => {
                let between = self.between(command.element, shell.frame, canvas);
                let blend = batch.blend.take();
                let result = self.edge(batch, canvas, shell, between, stroke);
                batch.blend = blend;
                result
            }
            Step::Path {
                path,
                frame,
                fits,
                fill,
                even_odd,
                stroke,
            } => {
                let data = scene.outline(path).ok_or(Error::Index)?;
                let mut frame = self.anchors.frame(at, frame);
                let mut canvas = if !canvas.shifted {
                    self.anchored(command.element, [frame.x, frame.y], canvas)
                } else {
                    canvas
                };
                let kind = self.layout.and_then(|layout| layout.layout.tree.nodes.get(command.element as usize))
                    .map(|node| node.kind);
                let offset = loom_render::scene_strokes::path_offset(kind, data, fits, &mut frame, &mut canvas.t);
                let item = stage(|s| s.frame.items.len());
                batch.turn.set(scene.fin_at(at).map(|fin| super::Turn {
                    ahead: fin.ahead,
                    every: fin.every,
                    colors: fin.colors.map(|color| packed(color, canvas.alpha)),
                }));
                batch.arc.set(scene.arc_at(at).map(|arc| (arc, offset)));
                let result = with_path(data, offset, frame, fits, |place, verbs, points| {
                    self.path(batch, canvas, place, fill, even_odd, stroke, verbs, points)
                });
                batch.turn.take();
                if batch.arc.take().is_some() {
                    batch.is_refused.set(true);
                }
                let Some(result) = result else {
                    return Ok(());
                };
                result?;
                if batch.keeps_wholes && canvas.alpha != 1. && !scene.exits.fades.is_empty() {
                    stage(|s| {
                        for (offset, drawn) in s.frame.items[item..].iter().enumerate() {
                            let host::Shape::Path(path, _) = &drawn.shape else { continue };
                            let color = match path.contours.style {
                                host::PathStyleKey::Fill(_) => fill,
                                host::PathStyleKey::Stroke { .. } => stroke.map(|line| line.color),
                            };
                            if let Some(alpha) = color.map(|c| c[3] * canvas.alpha).filter(|a| (a * 255.).fract() != 0.) {
                                batch.exit_alphas.insert(item + offset, super::exit_groups::Alpha::Fill(alpha));
                            }
                        }
                    });
                }
                if kind == Some(Kind::VoiceBlob) {
                    batch.waves.extend(self.leaving_wave(batch, at, item, offset, canvas.t));
                }
                Ok(())
            }
            Step::Content(op) => {
                if matches!(op, Op::Fill { color, .. } if color[3] * canvas.alpha <= 0.) {
                    return Ok(());
                }
                self.content(batch, command.element, command.instance, &[op], canvas)
            }
            Step::Control { kind, frame } => {
                if self.between(command.element, frame, canvas) {
                    let mut draw = |batch: &mut Batch<'_>, inner: Canvas| {
                        self.control(batch, command.element, command.instance, kind, frame, inner)
                    };
                    if turned([frame.x, frame.y], None, batch, canvas, &mut draw)? {
                        return if kind == Kind::StepSlider { self.raised_thumb(batch, command, frame, canvas) } else { Ok(()) };
                    }
                }
                self.control(batch, command.element, command.instance, kind, frame, canvas)?;
                if kind == Kind::StepSlider { self.raised_thumb(batch, command, frame, canvas) } else { Ok(()) }
            }
            Step::Backdrop { shell, filter } => self.backdrop(batch, canvas, at, shell, filter),
            Step::Pixels {
                shell,
                picture,
                frame,
            } => {
                let picture = scene.pixels.get(picture as usize).ok_or(Error::Index)?;
                if canvas.alpha <= 0. || !canvas.t.straight() {
                    return Ok(());
                }
                let own = seen(batch, canvas, shell);
                let [x, y, w, h] = placement(own.frame);
                let [ix, iy, iw, ih] = placement(canvas.t.bounds(frame));
                let [a, b, c, d] = own.radii;
                if w > 0. && h > 0. {
                    super::media::loom_pixels_paint(
                        picture.bgra.as_slice().into(),
                        picture.width,
                        x,
                        y,
                        w,
                        h,
                        ix,
                        iy,
                        iw,
                        ih,
                        a,
                        b,
                        c,
                        d,
                        canvas.alpha as f32,
                    );
                }
                Ok(())
            }
            Step::Shader { shell, shader } => self.document_fill(batch, canvas, command.instance, shell, shader),
            Step::Pattern { shell, pattern, frame } => self.pattern(batch, canvas, shell, pattern, frame),
            Step::Letters { copy, frame, .. } => {
                if self.between(command.element, frame, canvas) {
                    let mut draw = |batch: &mut Batch<'_>, inner: Canvas| self.letters(batch, command.instance, copy, inner);
                    if turned([frame.x, frame.y], None, batch, canvas, &mut draw)? {
                        return Ok(());
                    }
                }
                self.letters(batch, command.instance, copy, canvas)
            }
            Step::RowLabel { label, frame } => self.row_label(batch, canvas, label, frame),
            Step::Dust { specks, opacity, .. } => {
                let specks = specks.slice(&self.scene.specks).ok_or(Error::Index)?;
                super::desktop_dust::media(batch, specks, canvas.t, canvas.alpha * opacity, scene.dust_loop_at(at).zip(scene.dust_wait()))
            }
            Step::Spark { art, spot, scale, side, tint, color } => {
                if scale == 0. { return Ok(()); }
                let asset = art.and_then(|id| self.frame.resources.particle_art(id));
                let picture = asset.map(|a| (a, a.particle_size(self.layout, command.element, side)));
                Self::spark(batch, canvas, picture, spot, scale, side, tint, color)
            }
        }
    }

    fn layer(&self, element: u32, instance: u32, frame: Frame) -> DisplayLayer {
        DisplayLayer {
            element,
            instance,
            frame,
            clip: frame,
            opacity: 1.,
            ops: 0,
        }
    }

    fn content(
        &mut self,
        batch: &mut Batch<'_>,
        element: u32,
        instance: u32,
        ops: &[Op],
        canvas: Canvas,
    ) -> Result<(), Error> {
        let frame = ops[0].frame();
        let layer = self.layer(element, instance, frame);
        if self.between(element, frame, canvas)
            || (!canvas.t.straight() && matches!(ops[0], Op::Text { .. } | Op::Picture { .. }))
        {
            let mut draw = |batch: &mut Batch<'_>, inner: Canvas| {
                self.draw(batch, &layer, ops, inner)
            };
            if turned([frame.x, frame.y], None, batch, canvas, &mut draw)? {
                return Ok(());
            }
        }
        self.draw(batch, &layer, ops, canvas)
    }

    fn letters(&self, batch: &mut Batch<'_>, instance: u32, copy: u8, canvas: Canvas) -> Result<(), Error> {
        let shown = self.frame.resources.letters(instance, copy)?;
        batch.spend(shown.lines.len())?;
        let t = moved(0., shown.offset).then(canvas.t);
        let exact = (t != Affine::IDENTITY).then_some(t);
        if shown.tint.is_none() {
            return batch.text_lines(shown.lines, exact, canvas.alpha);
        }
        let lines: Vec<_> = shown.lines.iter().map(|&line| super::TextLine { tint: shown.tint, ..line }).collect();
        batch.text_lines(&lines, exact, canvas.alpha)
    }

    fn control(
        &mut self,
        batch: &mut Batch<'_>,
        element: u32,
        instance: u32,
        kind: Kind,
        frame: Frame,
        mut canvas: Canvas,
    ) -> Result<(), Error> {
        if kind == Kind::GlassWave && let Some(wave) = self.scene.wave(instance) {
            return glass_wave::draw(batch, canvas, frame, wave);
        }
        if self.frame.has_hosted_content(instance) {
            #[cfg(test)]
            if kind == Kind::Media {
                MEDIA_DRAWS.with_borrow_mut(|draws| {
                    if let Some(draws) = draws {
                        draws.push((canvas.mixing, canvas.alpha, 1.));
                    }
                });
            }
            let layer = self.layer(element, instance, frame);
            if kind == Kind::Media && let Some(shape) = self.frame.resources.hosted_clip(&layer)? {
                return clipped(batch, canvas, shape, |batch| self.draw(batch, &layer, &[], canvas));
            }
            return self.draw(batch, &layer, &[], canvas);
        }
        #[cfg(feature = "capture")]
        if kind == Kind::Media && frame.width > 0. && frame.height > 0. {
            let layer = self.layer(element, instance, frame);
            if batch.retrying {
                batch.retried_media.push(layer);
            } else if batch.swap_depth > 0
                && let Some(source) = self.frame.resources.media_source(&layer)
            {
                batch.swap_media.push(source);
            }
        }
        if matches!(kind, Kind::StepSlider | Kind::TimePicker | Kind::CodeField | Kind::Chart | Kind::ChartPreview | Kind::ChartLegend | Kind::PieChart)
            && let Some(fills) = self.frame.resources.step_fills(instance)
        {
            if kind == Kind::PieChart
                && let Some(layout) = self.layout
                && let Some(pie) = (drawing::Command { element, instance, step: Step::Control { kind, frame } })
                    .pie_labels(layout, self.scene)
                && !pie.particles.is_empty()
            {
                let origin = pie.layout.chart_frame();
                let chart = moved(frame.x + origin.x, frame.y + origin.y).then(canvas.t);
                for particle in pie.particles {
                    let Some(asset) = self.frame.resources.particle_art(particle.art) else {
                        continue;
                    };
                    for place in drawing::pie_particle_places(
                        particle.sector,
                        [asset.size.width, asset.size.height],
                        pie.drifted,
                    ) {
                        let (sin, cos) = place.rotation.sin_cos();
                        let turn = Affine { a: cos, b: sin, c: -sin, d: cos, tx: 0., ty: 0. };
                        let t = moved(-100., -100.).then(turn).then(moved(100., 100.)).then(chart);
                        let rect = Frame {
                            x: place.position[0] - place.size[0] / 2.,
                            y: place.position[1] - place.size[1] / 2.,
                            width: place.size[0],
                            height: place.size[1],
                        };
                        let picture = Picture {
                            handle: asset.handle,
                            time: asset.time,
                            shape: BoxShape { frame: rect, ..Default::default() },
                            image: rect,
                            tint: asset.tint,
                            opacity: 1.,
                            grows: asset.grows,
                        };
                        list(
                            batch,
                            Canvas { t, ..canvas },
                            DisplayList {
                                commands: &[Draw::Picture(0)],
                                pictures: &[picture],
                                ..Default::default()
                            },
                            canvas.alpha * place.alpha,
                        )?;
                    }
                }
            }
            if kind == Kind::StepSlider
                && self.layout.is_some_and(|p| p.layout.tree.n(element).has(loom_render::page_text::RTL))
            {
                let flip = Affine { a: -1., tx: 2. * frame.x + frame.width, ..Affine::IDENTITY };
                canvas.t = flip.then(canvas.t);
                let mirrored = canvas.t.a * canvas.t.d < canvas.t.b * canvas.t.c;
                let label = |c: &Draw| matches!(c, Draw::Text(_) | Draw::Picture(_));
                for commands in fills.commands.chunk_by(|a, b| label(a) == label(b)) {
                    let mut draw = |batch: &mut Batch<'_>, c: Canvas| {
                        list(batch, c, DisplayList { commands, ..fills }, c.alpha)
                    };
                    if mirrored && label(&commands[0]) && turned([frame.x, frame.y], None, batch, canvas, &mut draw)? {
                        continue;
                    }
                    draw(batch, canvas)?;
                }
                return Ok(());
            }
            if kind == Kind::Chart
                && let Some((old, progress)) = self.frame.resources.previous_chart(instance)
            {
                list(batch, canvas, old, canvas.alpha * (1. - progress))?;
                return list(batch, canvas, fills, canvas.alpha * progress);
            }
            return list(batch, canvas, fills, canvas.alpha);
        }
        if kind == Kind::Scene3D
            && let Some(handle) = self.frame.resources.scene_picture(instance)
        {
            let picture = Picture {
                handle,
                time: 0.,
                shape: self.frame.resources.scene_shape(instance, element, frame)?,
                image: frame,
                tint: None,
                opacity: canvas.alpha as f32,
                grows: 0.,
            };
            return list(
                batch,
                canvas,
                DisplayList {
                    commands: &[Draw::Picture(0)],
                    pictures: &[picture],
                    ..Default::default()
                },
                1.,
            );
        }
        if kind == Kind::Segments {
            return self.titles(batch, canvas, element, frame);
        }
        match self.fields.at(instance, frame) {
            Some(label) if matches!(kind, Kind::TextField | Kind::SearchField | Kind::TokenField) => {
                let layer = self.layer(element, instance, frame);
                self.draw(batch, &layer, &[label], canvas)
            }
            _ => Ok(()),
        }
    }

    fn draw(
        &mut self,
        batch: &mut Batch<'_>,
        layer: &DisplayLayer,
        ops: &[Op],
        canvas: Canvas,
    ) -> Result<(), Error> {
        if let Some((instance, radius)) = self.image_blur
            && instance == layer.instance && canvas.t.straight()
            && matches!(ops, [Op::Picture { .. }])
            && let Some(list) = self.frame.resources.placed_picture(layer)?
        {
            let attached = runtime_batch::attached(batch, list, canvas.t);
            let list = DisplayList { pictures: attached.as_deref().unwrap_or(list.pictures), ..list };
            return blurred_pictures(batch, self.frame.resources, canvas, list, list.commands, (instance, radius));
        }
        let exact = (canvas.t != Affine::IDENTITY).then_some(canvas.t);
        runtime_batch::draw(batch, self.frame, layer, ops, canvas.alpha, exact)
    }

    #[allow(clippy::too_many_arguments)]
    fn spark(
        batch: &mut Batch<'_>,
        canvas: Canvas,
        picture: Option<(&ImageAsset, loom_render::runtime::Size)>,
        [x, y]: [f64; 2],
        scale: f64,
        side: f64,
        tint: Option<Rgba>,
        color: Rgba,
    ) -> Result<(), Error> {
        let centered = |width: f64, height: f64| Frame { x: x - width / 2., y: y - height / 2., width, height };
        let Some((asset, size)) = picture else {
            let frame = centered(side * scale, side * scale);
            return fill(batch, canvas, BoxShape { frame, radii: [(frame.width / 2.) as f32; 4], ..Default::default() }, color);
        };
        let frame = centered(size.width * scale, size.height * scale);
        let picture = Picture {
            handle: asset.handle,
            time: asset.time,
            shape: BoxShape { frame, ..Default::default() },
            image: frame,
            tint: tint.map(|[r, g, b, _]| packed([r, g, b, 1.], 1.)).or(asset.tint),
            opacity: 1.,
            grows: asset.grows,
        };
        list(
            batch,
            canvas,
            DisplayList {
                commands: &[Draw::Picture(0)],
                pictures: &[picture],
                ..Default::default()
            },
            canvas.alpha * color[3],
        )
    }

    fn shade(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        shell: Shell,
        between: bool,
        gradient: u32,
    ) -> Result<(), Error> {
        let scene = self.scene;
        let gradient = scene.gradients.get(gradient as usize).ok_or(Error::Index)?;
        let source = gradient.stops.slice(&scene.stops).ok_or(Error::Index)?;
        let faded = if matches!(gradient.shape, GradientShape::Radial { .. }) {
            1.
        } else {
            canvas.alpha
        };
        let stops: Vec<_> = source
            .iter()
            .map(|&(at, color)| ColorStop {
                at: at as f32,
                color: packed(color, faded),
            })
            .collect();
        let range = TableRange {
            start: 0,
            count: stops.len() as u32,
        };
        let shape = shape(shell);
        let Frame { width, height, .. } = shape.frame;
        if stops.is_empty() || width <= 0. || height <= 0. {
            return Ok(());
        }
        let picture = |angle: f64, center, radius| GradientPicture {
            shape,
            gradient: Gradient {
                angle: angle as f32,
                stops: range,
            },
            center,
            radius,
        };
        let picture = match gradient.shape {
            GradientShape::Linear { angle } => return linear(batch, canvas, shape, angle, &stops, between),
            GradientShape::Radial { center, radius } => {
                if radius.iter().any(|r| *r <= 0.) {
                    return Ok(());
                }
                picture(
                    0.,
                    [center[0] / width, center[1] / height],
                    Some([radius[0] / width, radius[1] / height]),
                )
            }
            GradientShape::Conic { center, angle } => picture(angle, center, None),
        };
        list(
            batch,
            canvas,
            DisplayList {
                commands: &[Draw::GradientPicture(0)],
                gradients: &[picture],
                stops: &stops,
                ..Default::default()
            },
            if picture.radius.is_some() {
                canvas.alpha
            } else {
                1.
            },
        )
    }

    fn edge(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        shell: Shell,
        between: bool,
        stroke: Stroke,
    ) -> Result<(), Error> {
        let dash = stroke.dash.slice(&self.scene.dashes).ok_or(Error::Index)?;
        let color = packed(stroke.color, canvas.alpha);
        if shell.frame.width <= 0. || shell.frame.height <= 0. {
            return Ok(());
        }
        let shape = shape(shell);
        self.border.prepare(
            shape,
            color,
            Border::Line {
                border: stroke.width,
                width: (between && dash.is_empty() && !shape.needs_contour()).then_some(stroke.width),
                dash,
                phase: stroke.phase,
                trim: stroke.trim,
            },
            false,
            &mut self.outlines,
        )?;
        list(batch, canvas, self.border.list(), 1.)
    }

    #[allow(clippy::too_many_arguments)]
    fn path(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        place: Affine,
        fill: Option<Rgba>,
        even_odd: bool,
        stroke: Option<Stroke>,
        verbs: &[u8],
        points: &[f32],
    ) -> Result<(), Error> {
        let keep_lines = batch.keeps_wholes && self.scene.exits.slides.has_lines();
        let mut paint = |verbs: &[u8], points: &[f32], dashes: &[f32], mut style: PathStyle, color| {
            if verbs.len() > 1 << 20 || dashes.len() > 32 {
                return Err(Error::Limit);
            }
            if !place.is_finite() || !points.iter().all(|p| p.is_finite()) {
                return Err(Error::Geometry);
            }
            if let PathStyle::Stroke { width, miter, cap, join, .. } = style
                && (!width.is_finite()
                    || width < 0.
                    || !miter.is_finite()
                    || cap > 2
                    || join > 2
                    || !dashes.iter().all(|v| v.is_finite() && *v >= 0.))
            {
                return Err(Error::Geometry);
            }
            batch.spend(1)?;
            let (t, scale) = if canvas.t != Affine::IDENTITY {
                let scale = canvas.t.magnitude();
                if let PathStyle::Stroke { width, .. } = &mut style {
                    *width = (f64::from(*width) * scale) as f32;
                }
                (place.then(canvas.t), scale as f32)
            } else {
                (place, 1.)
            };
            if keep_lines && let PathStyle::Stroke { width, cap, join, .. } = style
                && (width == 0. || verbs.is_empty())
            {
                super::exit_groups::empty_line(color, width, cap, join);
            } else {
                batch.path_direct(verbs, points, dashes, t, style, color, 1., scale);
            }
            Ok(())
        };
        if let Some(color) = fill {
            let color = packed(color, canvas.alpha);
            if color & 255 != 0 {
                paint(
                    verbs,
                    points,
                    &[],
                    PathStyle::Fill { even_odd },
                    color,
                )?;
            }
        }
        let Some(stroke) = stroke.filter(|s| s.width > 0. || keep_lines && s.width == 0.) else {
            return Ok(());
        };
        let dash = stroke.dash.slice(&self.scene.dashes).ok_or(Error::Index)?;
        let [start, end] = stroke.trim.unwrap_or([0., 1.]);
        let inner = place.magnitude();
        let first = self.scene.exits.slides.has_lines().then(|| stage(|s| s.frame.items.len()));
        let keep = |batch: &mut Batch<'_>| if let Some(first) = first {
            let (whole, scale) = if canvas.t != Affine::IDENTITY { (place.then(canvas.t), canvas.t.magnitude() as f32) } else { (place, 1.) };
            super::exit_groups::keep_line(batch, first, (verbs, points, dash), (inner, scale), whole);
        };
        if dash.is_empty()
            && start <= 0.
            && end >= 1.
            && stroke.phase.is_finite()
            && inner.is_finite()
            && verbs.len() <= 1 << 16
        {
            if verbs.is_empty() {
                return Ok(());
            }
            paint(
                verbs,
                points,
                &[],
                PathStyle::Stroke {
                    width: stroke.width as f32,
                    miter: 10.,
                    cap: cap(stroke.cap),
                    join: join(stroke.join),
                    dash: TableRange::default(),
                },
                packed(stroke.color, canvas.alpha),
            )?;
            keep(batch);
            return Ok(());
        }
        let traced = trimmed(verbs, points, [start, end], (dash, stroke.phase), inner)?;
        if traced.verbs.is_empty() && (!keep_lines || verbs.is_empty()) {
            return Ok(());
        }
        let range = TableRange {
            start: 0,
            count: traced.dashes.len() as u32,
        };
        paint(
            &traced.verbs,
            &traced.points,
            &traced.dashes,
            PathStyle::Stroke {
                width: stroke.width as f32,
                miter: 10.,
                cap: cap(stroke.cap),
                join: join(stroke.join),
                dash: range,
            },
            packed(stroke.color, canvas.alpha),
        )?;
        keep(batch);
        Ok(())
    }

    fn glass(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        range: std::ops::Range<usize>,
        style: GlassStyle,
        limit: usize,
    ) -> Result<usize, Error> {
        let end = range.end;
        if style.baked && self.scene.allows_lenses() {
            return self.baked(batch, canvas, range, &style).map(|_| end);
        }
        let flat = self.flat_glass();
        if !flat && let Some(next) = self.lens(batch, canvas, range.clone(), style, limit)? {
            return Ok(next);
        }
        let plain = !batch.effects || flat || !self.scene.allows_lenses();
        if style.lens && (plain || canvas.flat || !canvas.t.straight())
            && let Some(control) = self.scene.commands.get(range.end)
            && let Step::Control { kind: Kind::Segments, frame } = control.step
            && control.element == self.scene.commands[range.start].element
            && let Some(page) = self.layout
            && let Some(color) = page.segment_plate(control.element)
        {
            if plain && page.paint(control.element).background.shown().is_some() {
                return Ok(end);
            }
            let color = if plain { color } else { page.theme.token("surface") };
            fill(batch, canvas, BoxShape { frame, radii: [(frame.height / 2.) as f32; 4], smooth: false }, color)?;
            return Ok(end);
        }
        let mut panel = Quad::default();
        for command in &self.scene.commands[range.clone()] {
            match command.step {
                Step::Fill { shell, color } => {
                    panel.shape = shape(shell);
                    panel.color = packed(color, canvas.alpha);
                    let covers = flat || style.force_blur
                        && style.custom_tint
                        && style.tint.is_some_and(|tint| tint[3] >= 1.);
                    if !covers && self.scene.allows_lenses() && self.frosted(batch, canvas, shell, self.frost(style)) {
                        panel.color = 0;
                    }
                }
                Step::Border { stroke, .. } => {
                    panel.border = stroke.width as f32;
                    panel.border_color = packed(stroke.color, canvas.alpha);
                }
                step => self.step(batch, range.start, step, canvas)?,
            }
        }
        Self::panel(batch, canvas, panel)?;
        Ok(end)
    }

    fn panel(batch: &mut Batch<'_>, canvas: Canvas, panel: Quad) -> Result<(), Error> {
        let Frame { width, height, .. } = panel.shape.frame;
        if width <= 0. || height <= 0. || panel.color & 255 == 0 && panel.border == 0. {
            return Ok(());
        }
        list(
            batch,
            canvas,
            DisplayList {
                commands: &[Draw::Quad(0)],
                quads: &[panel],
                ..Default::default()
            },
            1.,
        )
    }

    fn frost(&self, style: GlassStyle) -> BackdropFilter {
        let clear = [0.; 4];
        let (blur, saturation, brightness, tone) = loom_render::glass::frost_tone(style.force_blur, style.dark);
        let tint = if style.force_blur {
            style.tint.filter(|_| style.custom_tint)
        } else {
            self.scene.glass_tint(style)
        };
        BackdropFilter {
            blur,
            saturation,
            brightness,
            tone,
            darken: clear,
            tint: tint.unwrap_or(clear),
            cover: Cover::Plain(clear),
            corner: 0.,
        }
    }

    fn pattern(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        shell: Shell,
        index: u32,
        frame: Frame,
    ) -> Result<(), Error> {
        let pattern = self.scene.patterns.get(index as usize).ok_or(Error::Index)?;
        let Some(asset) = self.frame.resources.pattern_image(index) else {
            return Ok(());
        };
        let tiles = pattern.tiles([asset.size.width, asset.size.height], frame);
        let Some(first) = tiles.first() else {
            return Ok(());
        };
        if !pattern.blends {
            return clipped(batch, canvas, shape(shell), |batch| {
                let mut drawing = ImageDrawing::default();
                let scale = stage(|s| f64::from(s.scale));
                tiles.iter().try_for_each(|tile| {
                    let picture = Picture {
                        handle: asset.handle,
                        time: asset.time,
                        shape: BoxShape { frame: *tile, ..Default::default() },
                        image: *tile,
                        tint: asset.tint,
                        opacity: 1.,
                        grows: asset.grows,
                    };
                    drawing.prepare(picture, Placement::Stretch, asset.size, canvas.t, scale, asset.viewport)?;
                    list(batch, canvas, drawing.list(), canvas.alpha)
                })
            });
        }
        if !canvas.t.straight() || canvas.flat {
            return Ok(());
        }
        let own = seen(batch, canvas, shell);
        let [x, y, w, h] = placement(own.frame);
        let [tx, ty, tw, th] = placement(canvas.t.bounds(*first));
        let [a, b, c, d] = own.radii;
        if w > 0. && h > 0. {
            let opacity = (pattern.opacity * canvas.alpha) as f32;
            let painted = host::media::loom_pattern_paint(asset.handle, SOFT_LIGHT, false, x, y, w, h, tx, ty, tw, th, tiles.len() as u32, a, b, c, d, opacity);
            if !painted && host::media::awaits_pixels(asset.handle) {
                super::AWAITS_PICTURE.set(true);
            }
        }
        Ok(())
    }

    fn backdrop(
        &mut self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        at: usize,
        shell: Shell,
        filter: BackdropFilter,
    ) -> Result<(), Error> {
        if filter.blurs() && self.frosted(batch, canvas, shell, filter) {
            return Ok(());
        }
        if matches!(filter.cover, Cover::Plain(_))
            && let Some((panel, shadow, color, border)) = self.layout.and_then(|page|
                page.tinted_blur_panel(self.scene.commands[at].element, shell, self.scene))
        {
            if let Some(shadow) = shadow { self.step(batch, at, shadow, canvas)?; }
            return Self::panel(batch, canvas, Quad {
                shape: shape(panel),
                color: packed(color, canvas.alpha),
                border: if border.is_some() { 0.5 } else { 0. },
                border_color: border.map_or(0, |ink| packed(ink, canvas.alpha)),
                ..Default::default()
            });
        }
        filter
            .covered(shell, false)
            .map_or(Ok(()), |(shell, color)| fill(batch, canvas, shape(shell), color))
    }

    fn frosted(
        &self,
        batch: &mut Batch<'_>,
        canvas: Canvas,
        shell: Shell,
        filter: BackdropFilter,
    ) -> bool {
        use crate::desktop::backdrop::{LoomBackdrop, loom_backdrop};
        if !canvas.t.straight() || canvas.flat {
            return false;
        }
        let magnitude = canvas.t.magnitude();
        let own = seen(batch, canvas, shell);
        let frame @ [_, _, w, h] = placement(own.frame);
        if w <= 0. || h <= 0. || canvas.alpha <= 0. {
            return true;
        }
        let edge = filter.fade().map_or(0., |fade| {
            let edge = fade.edge.max(1.).min(shell.frame.height) * magnitude;
            if fade.rises { -edge } else { edge }
        });
        let look = LoomBackdrop {
            blur: (filter.blur * magnitude) as f32,
            saturation: filter.saturation as f32,
            brightness: filter.brightness as f32,
            edge: edge as f32,
            opacity: canvas.alpha as f32,
            tone: packed(filter.tone, 1.),
            darken: packed(filter.darken, 1.),
            tint: packed(filter.tint, 1.),
        };
        let at = (batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty())
            .then(|| stage(|s| s.frame.items.len()));
        let drawn = loom_backdrop(frame, own.radii, look, &FADE_LEVELS);
        if let Some(at) = at
            && stage(|s| s.frame.items.get(at).is_some_and(|item| matches!(item.shape, host::Shape::Backdrop(_))))
        {
            batch.exit_drops.insert(at, Frost { own, look, edge, blur: filter.blur * magnitude });
        }
        drawn
    }
}

#[derive(Clone, Copy)]
pub(super) struct Frost {
    pub own: BoxShape,
    pub look: crate::desktop::backdrop::LoomBackdrop,
    pub edge: f64,
    pub blur: f64,
}

impl Frost {
    pub(super) fn replay(self, k: f64, by: [f64; 2], opacity: f64) -> bool {
        use crate::desktop::backdrop::{LoomBackdrop, loom_backdrop};
        let f = self.own.frame;
        let x = (f.x * k + by[0]) as f32;
        let y = (f.y * k + by[1]) as f32;
        let w = (f.width * k) as f32;
        let h = (f.height * k) as f32;
        let radii = self.own.radii.map(|r| (f64::from(r) * k) as f32);
        let look = LoomBackdrop {
            blur: (self.blur * k) as f32,
            edge: (self.edge * k) as f32,
            opacity: self.look.opacity.clamp(0., 1.) * opacity as f32,
            ..self.look
        };
        loom_backdrop([x, y, w, h], radii, look, &FADE_LEVELS)
    }
}

#[test]
fn moving_the_trim_reuses_the_measured_scene_outline() {
    let mut scene = Scene::default();
    scene.paths.push("M1 1 C1 21 24 21 24 1".into());
    let input = RuntimeFrame { display: &Default::default(), resources: &() };
    let mut local = host::Stage::default();
    host::swap(&mut local);
    StrokeOutlines::with_cached(|cache| *cache = StrokeOutlines::default());
    for start in [0.1, 0.2, 0.2] {
        let stroke = Stroke {
            width: 2., color: [1.; 4], dash: TableRange::default(), phase: 0.,
            trim: Some([start, 0.8]), cap: Cap::Round, join: Join::Round,
        };
        let step = Step::Path {
            path: 0, frame: Frame { x: 0., y: 0., width: 25., height: 25. },
            fits: false, fill: None, even_odd: false, stroke: Some(stroke),
        };
        scene.commands.clear();
        scene.commands.push(drawing::Command { element: 0, instance: 0, step });
        host::begin(host::rect(0., 0., 32., 32.), 1.);
        page(&mut Batch::new(DisplayList::default(), false), input, &scene, Affine::IDENTITY, 1.).unwrap();
        assert_eq!(host::end().items().len(), 1);
        assert_eq!(StrokeOutlines::with_cached(|cache| cache.count()), 1);
    }
    host::swap(&mut local);
}

#[test]
fn the_flat_glass_setting_keeps_the_panel_fill() {
    use crate::desktop::glass::{loom_glass_supported, set_window_effects};
    let _guard = crate::desktop::media::tests::exclusive();
    let mut scene = Scene::default();
    let frame = Frame { x: 8., y: 8., width: 40., height: 30. };
    let shell = Shell { frame, radii: [8.; 4], smooth: false };
    let color = [0.2, 0.4, 0.6, 1.];
    let style = GlassStyle {
        lens: false, baked: false, dark: false, follows_system: true, radius: None, tint: None, strength: 1.,
        border: false, shadow: false, force_blur: false, custom_tint: false, clip: false, clear: false,
        outline_blur: None, lens_depth: None, elevation: None, flatten: None, clarity: None,
    };
    scene.commands.push(drawing::Command { element: 0, instance: 0, step: Step::Fill { shell, color } });
    scene.glass.push((TableRange { start: 0, count: 1 }, style));
    let input = RuntimeFrame { display: &Default::default(), resources: &() };
    let effects = loom_glass_supported();
    set_window_effects(true);
    let mut local = host::Stage::default();
    host::swap(&mut local);
    host::begin(host::rect(0., 0., 64., 64.), 1.);
    page(&mut Batch::new(DisplayList::default(), true), input, &scene, Affine::IDENTITY, 1.).unwrap();
    let built = host::end();
    host::swap(&mut local);
    set_window_effects(effects);
    let flat = std::env::var_os("LOOM_GLASS").is_some_and(|v| v == "flat");
    assert_eq!(matches!(built.items()[0].shape, host::Shape::Quad(..)), flat);
}

#[cfg(feature = "capture")]
#[test]
fn a_rejected_group_never_draws_its_children_or_loses_its_siblings() {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut scene = Scene::default();
    let frame = Frame { x: 0., y: 0., width: 10., height: 10. };
    let fill = |x| Step::Fill {
        shell: Shell { frame: Frame { x, ..frame }, radii: [0.; 4], smooth: false },
        color: [1., 0., 0., 1.],
    };
    let capture = Step::Group { effect: Effect::Capture(frame), end: 3 };
    scene.commands = [fill(0.), capture, fill(12.), fill(24.)].into_iter().enumerate()
        .map(|(index, step)| drawing::Command { element: index as u32, instance: index as u32, step }).collect();
    let input = RuntimeFrame { display: &Default::default(), resources: &() };
    let mut local = host::Stage::default();
    host::swap(&mut local);
    host::begin(host::rect(0., 0., 64., 64.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    batch.recovery = Some(Default::default());
    let refused = page(&mut batch, input, &scene, Affine::IDENTITY, 1.);
    host::swap(&mut local);
    host::retire(&mut local);
    let mut recovery = batch.recovery.take().unwrap();
    assert_eq!(refused, Err(Error::Effect));
    assert!(recovery.retry());
    assert_eq!(recovery.omitted.len(), 1);
    assert_eq!(recovery.omitted[0].element, 1);
    assert_eq!(recovery.omitted[0].scope, loom_render::recovery::Scope::Group);
    let mut local = host::Stage::default();
    host::swap(&mut local);
    host::begin(host::rect(0., 0., 64., 64.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    batch.recovery = Some(recovery);
    let result = page(&mut batch, input, &scene, Affine::IDENTITY, 1.);
    let built = host::end();
    host::swap(&mut local);
    assert_eq!(result, Ok(()));
    assert_eq!(built.items().len(), 2);
    let positions: Vec<_> = built.items().iter().map(|item| {
        let host::Shape::Quad(bounds, ..) = item.shape else { panic!() };
        f32::from(bounds.origin.x)
    }).collect();
    assert_eq!(positions, [0., 24.]);
}

#[cfg(feature = "capture")]
#[test]
fn segments_without_a_backdrop_use_the_surface_when_effects_are_off() {
    use loom_render::{list::Trust, runtime::{Page, PageSurface, Size}};
    let _guard = crate::desktop::media::tests::exclusive();
    let hex = include_str!("../runtime/tests/fixtures/choices.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let surface = PageSurface { viewport: Size { width: 180., height: 300. }, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut super::DesktopMeasurer::new(1.)).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut drawing = Scene::default();
    let scene = snapshot.layout.native_display_scene(snapshot.display, &mut drawing).unwrap();
    let (range, style) = scene.glass[0];
    let start = range.start as usize;
    let input = RuntimeFrame { display: snapshot.display, resources: snapshot.layout };
    let (mut painter, canvas) = Painter::new(input, scene, Affine::IDENTITY, 1.).unwrap();
    let mut local = host::Stage::default();
    host::swap(&mut local);
    host::begin(host::rect(0., 0., 180., 300.), 1.);
    painter.glass(&mut Batch::new(DisplayList::default(), false), canvas, start..start + range.count as usize, style, scene.commands.len()).unwrap();
    let built = host::end();
    host::swap(&mut local);
    let [item] = built.items() else { panic!("expected one plate") };
    let host::Shape::Quad(bounds, radii, host::Fill::Solid(ink), ..) = &item.shape else { panic!("expected a solid plate") };
    assert_eq!(radii.top_left, bounds.size.height / 2.);
    assert_eq!(u32::from(gpui::Rgba::from(*ink)), packed(snapshot.layout.theme.token("surface"), 1.));
}

#[cfg(feature = "capture")]
#[test]
fn rotated_segments_use_the_surface_when_the_lens_cannot_be_drawn() {
    let _guard = crate::desktop::media::tests::exclusive();
    desktop_lens::tests::with_page(include_str!("../runtime/tests/fixtures/choices.txt"), 180., 300., |page| {
        let snapshot = page.snapshot().unwrap();
        let mut drawing = Scene::default();
        let scene = snapshot.layout.native_display_scene(snapshot.display, &mut drawing).unwrap();
        let (range, style) = scene.glass[0];
        let start = range.start as usize;
        let input = RuntimeFrame { display: snapshot.display, resources: snapshot.layout };
        let turn = Affine { a: 0., b: 1., c: -1., d: 0., tx: 180., ty: 0. };
        let (mut painter, canvas) = Painter::new(input, scene, turn, 1.).unwrap();
        let mut local = host::Stage::default();
        host::swap(&mut local);
        host::begin(host::rect(0., 0., 180., 300.), 1.);
        painter.glass(&mut Batch::new(DisplayList::default(), true), canvas, start..start + range.count as usize, style, scene.commands.len()).unwrap();
        let built = host::end();
        host::swap(&mut local);
        let [item] = built.items() else { panic!("expected a single rotated plate") };
        let host::Shape::Path(_, host::Fill::Solid(ink)) = &item.shape else { panic!("expected a solid path") };
        assert_eq!(u32::from(gpui::Rgba::from(*ink)), packed(snapshot.layout.theme.token("surface"), 1.));
        Some(())
    }).unwrap();
}

#[cfg(feature = "capture")]
#[test]
fn segments_paint_a_translucent_background_once() {
    use super::{DesktopMeasurer, Presenter, Surface};
    use loom_render::{
        bindings::{PageResources, Prepared},
        runtime::{Grid, PageSurface, Size},
    };

    let _guard = crate::desktop::media::tests::exclusive();
    let hex = "4c4f4f4d04000200092332343831636338300000000000011a000111000501000000000700";
    let resources = PageResources::default();
    let flat = std::env::var_os("LOOM_GLASS").is_some_and(|v| v == "flat");
    desktop_lens::tests::with_page(hex, 64., 32., |page| {
        page.set_scene_only(true);
        for (dark, right_to_left) in [(false, false), (false, true), (true, false), (true, true)] {
            for backing in [1., 2.] {
                let surface = PageSurface {
                    viewport: Size { width: 64., height: 32. },
                    grid: Grid { backing, ..Default::default() },
                    dark,
                    right_to_left,
                    ..Default::default()
                };
                let snapshot = page.step(&[], &[], surface, &mut DesktopMeasurer::new(backing)).unwrap();
                let scene = resources.scene(&snapshot, Prepared::default());
                for effects in [false, true] {
                    let screen = Surface { width: 64., height: 32., scale: backing as f32, effects };
                    let mut presenter = Presenter::default();
                    presenter.update(screen, scene.revision(), scene.frame()).unwrap();
                    let items = presenter.scene.as_ref().unwrap().items();
                    let has_lens = effects && !flat;
                    assert_eq!(items.len(), 1 + usize::from(has_lens));
                    if has_lens {
                        assert!(matches!(items[0].shape, host::Shape::Glass(_)));
                    }
                    let host::Shape::Quad(bounds, radii, host::Fill::Solid(ink), ..) = &items.last().unwrap().shape else {
                        panic!("expected a solid segment background");
                    };
                    assert_eq!(radii.top_left, bounds.size.height / 2.);
                    assert_eq!(u32::from(gpui::Rgba::from(*ink)), 0x2481cc80);
                }
            }
        }
        Some(())
    }).unwrap();
}

#[cfg(test)]
#[path = "cover_tests.rs"]
mod cover_tests;
#[cfg(test)]
#[path = "glass_rendering_tests.rs"]
mod glass_rendering_tests;
