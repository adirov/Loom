use crate::field_passes::{
    FieldImage, FieldPass, FieldPasses, FieldSoften, FieldUnion, distances, rounded_parameters,
};
use crate::glow::{NOISE, NOISE_SIDE, SHADOW_TEXELS, SHADOWS};
use crate::layout::{BACKDROP_CLARITY, COUNT};
use crate::overlays::{pack_foreground_aspect, pack_foreground_content};
use crate::pack::{self, pack_tint};
use crate::plan::Plan;
use crate::press::PressState;
use crate::program::{
    Action, Binding, Blend, Entry, Format, Image, MAX_SIDE, Program, Shader, Span, Step, Target,
    Texture, Writer,
};
use crate::program_controls::Vibrant;
use crate::rect_ops::{self, inset, intersection};
use crate::scene::Element;
use crate::sdf::{self, SEGMENT_LIMIT, THRESHOLD};
use crate::{Point, Rect, Size, swift_max, swift_min};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub origin_pixels: [i64; 2],
    pub size: [i64; 2],
}

impl Frame {
    pub fn crop(plan: &Plan) -> Self {
        Self {
            origin_pixels: plan.origin_pixels,
            size: [plan.width, plan.height],
        }
    }

    pub fn window(pixels: [i64; 2]) -> Self {
        Self {
            origin_pixels: [0, 0],
            size: pixels,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub coverage: Vec<u8>,
    pub width: i64,
    pub height: i64,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentPixels {
    pub rgba: Vec<u8>,
    pub width: i64,
    pub height: i64,
    pub rect: [f64; 4],
}

pub type Outline = crate::outline::Outline;

#[derive(Clone, Debug)]
pub enum Member {
    Rounded(Element, [f64; 4]),
    Path(Outline),
}

impl Member {
    pub fn rect(&self) -> [f64; 4] {
        match self {
            Self::Rounded(_, rect) => *rect,
            Self::Path(o) => o.rect,
        }
    }

    fn shape_box(&self) -> [f64; 4] {
        match self {
            Self::Rounded(e, _) => [e.frame.x, e.frame.y, e.frame.width, e.frame.height],
            Self::Path(o) => o.box_rect,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    Analytic,
    Path(Outline, bool),
    Group {
        members: Vec<Member>,
        rect: [f64; 4],
        smoothness: f64,
        clamp: f64,
    },
}

#[derive(Clone, Debug)]
pub struct Press {
    pub state: PressState,
    pub frame: Rect,
    pub radius: f64,
    pub dark: bool,
    pub highlight: Option<Vibrant>,
    pub origin: Option<Point>,
    pub stretch: Option<Size>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts(u8);

impl Parts {
    pub const BODY: Self = Self(1);
    pub const FRINGE: Self = Self(2);
    pub const RIM: Self = Self(4);
    pub const WHOLE: Self = Self(7);

    pub fn from_raw(raw: u8) -> Self {
        Self(raw & 7)
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Debug)]
pub struct Glass {
    pub plan: Plan,
    pub shape: Shape,
    pub content: Option<ContentPixels>,
    pub foreground_aspect: Option<f64>,
    pub opacity: Option<f64>,
    pub press: Vec<Press>,
    pub parts: Parts,
    pub lit: Option<Vec<usize>>,
    pub outline_blur: f64,
}

impl Glass {
    pub fn new(plan: Plan) -> Self {
        Self {
            plan,
            shape: Shape::Analytic,
            content: None,
            foreground_aspect: None,
            opacity: None,
            press: Vec::new(),
            parts: Parts::WHOLE,
            lit: None,
            outline_blur: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelBox {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl PixelBox {
    fn origin(&self) -> [f32; 2] {
        [self.x as f32, self.y as f32]
    }

    fn area(&self) -> [f32; 4] {
        [
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        ]
    }

    fn union(&self, o: &Self) -> Self {
        let (l, t) = (self.x.min(o.x), self.y.min(o.y));
        Self {
            x: l,
            y: t,
            width: (self.x + self.width).max(o.x + o.width) - l,
            height: (self.y + self.height).max(o.y + o.height) - t,
        }
    }
}

pub(crate) struct Pieces {
    pub(crate) textures: Vec<Texture>,
    pub(crate) steps: Vec<Step>,
}

pub(crate) struct Field {
    pub(crate) image: i64,
    pub(crate) rect: [f32; 4],
}

pub struct Builder {
    pub frame: Frame,
    program: Program,
    bounds: Option<PixelBox>,
    failed: bool,
    keys: Vec<u8>,
    key_spans: Vec<Span>,
    scratch: Vec<u8>,
    no_field: Option<i64>,
    noise: Option<i64>,
}

const STORAGE: usize = (SEGMENT_LIMIT + 1) * 4;
const ZERO_UNIFORMS: [f32; COUNT] = [0.0; COUNT];
const DEFAULT_FIELD_RECT: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn limited(value: f32) -> f32 {
    if value.is_nan() {
        value
    } else {
        value.clamp(-1e30, 1e30)
    }
}

pub(crate) fn pad<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (slot, value) in out.iter_mut().zip(v) {
        *slot = limited(*value);
    }
    out
}

fn masked<'a>(
    head: [Binding<'a>; 2],
    mask: Option<Binding<'a>>,
    tail: Option<Binding<'a>>,
) -> Vec<Binding<'a>> {
    head.into_iter().chain(mask).chain(tail).collect()
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn rect4(r: [f64; 4]) -> Rect {
    Rect::new(r[0], r[1], r[2], r[3])
}

fn local_steps(outline: &Outline) -> Vec<sdf::Step> {
    let rect = outline.rect;
    let map = |p: Point| Point::new(p.x - rect[0], rect[1] + rect[3] - p.y);
    outline
        .steps
        .iter()
        .map(|step| match *step {
            sdf::Step::Move(a) => sdf::Step::Move(map(a)),
            sdf::Step::Line(a) => sdf::Step::Line(map(a)),
            sdf::Step::Quad(a, b) => sdf::Step::Quad(map(a), map(b)),
            sdf::Step::Cubic(a, b, c) => sdf::Step::Cubic(map(a), map(b), map(c)),
            sdf::Step::Close => sdf::Step::Close,
        })
        .collect()
}

fn noise_id() -> u64 {
    static ID: OnceLock<u64> = OnceLock::new();
    *ID.get_or_init(|| {
        let mut key = Vec::new();
        let mut w = Writer::new(&mut key);
        w.texture(&Texture::new(
            NOISE_SIDE as i64,
            NOISE_SIDE as i64,
            Format::R8Unorm,
        ));
        w.int(0);
        w.bytes(NOISE);
        hash(&key)
    })
}

impl Builder {
    pub fn new(frame: Frame) -> Self {
        Self {
            frame,
            program: Program::default(),
            bounds: None,
            failed: false,
            keys: Vec::new(),
            key_spans: Vec::new(),
            scratch: Vec::new(),
            no_field: None,
            noise: None,
        }
    }

    pub fn reset(&mut self, frame: Frame) {
        self.frame = frame;
        self.program.clear();
        (self.bounds, self.failed, self.no_field, self.noise) = (None, false, None, None);
        self.keys.clear();
        self.key_spans.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.program.steps.is_empty()
    }

    pub fn finish(&mut self) -> Option<&Program> {
        let bounds = self
            .bounds
            .filter(|_| !self.failed && !self.program.steps.is_empty())?;
        self.program.bounds = bounds.area();
        self.program.is_valid().then_some(&self.program)
    }

    pub(crate) fn fail(&mut self) -> bool {
        self.failed = true;
        false
    }

    pub(crate) fn pixel_box(
        &self,
        r: Rect,
        scale: f64,
        outset: i64,
        even: bool,
    ) -> Option<PixelBox> {
        let (left, top, right, bottom) = (
            rect_ops::min_x(r),
            rect_ops::min_y(r),
            rect_ops::max_x(r),
            rect_ops::max_y(r),
        );
        let (ox, oy) = (
            self.frame.origin_pixels[0] as f64,
            self.frame.origin_pixels[1] as f64,
        );
        if ![left, top, right, bottom].iter().all(|v| v.is_finite()) {
            return None;
        }
        let clamp = |v: f64, hi: i64| swift_min(swift_max(v, 0.0), hi as f64) as i64;
        let outset_f = outset as f64;
        let mut x0 = clamp((left * scale - ox).floor() - outset_f, self.frame.size[0]);
        let mut y0 = clamp((top * scale - oy).floor() - outset_f, self.frame.size[1]);
        let x1 = clamp((right * scale - ox).ceil() + outset_f, self.frame.size[0]);
        let y1 = clamp((bottom * scale - oy).ceil() + outset_f, self.frame.size[1]);
        if even {
            x0 &= !1;
            y0 &= !1;
        }
        (x1 > x0 && y1 > y0).then_some(PixelBox {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }

    pub(crate) fn whole(&self) -> PixelBox {
        PixelBox {
            x: 0,
            y: 0,
            width: self.frame.size[0],
            height: self.frame.size[1],
        }
    }

    pub(crate) fn cropped(&self, plan: &Plan) -> Option<PixelBox> {
        let x = plan.origin_pixels[0] - self.frame.origin_pixels[0];
        let y = plan.origin_pixels[1] - self.frame.origin_pixels[1];
        let (left, top) = (x.max(0) & !1, y.max(0) & !1);
        let right = (x + plan.width).min(self.frame.size[0]);
        let bottom = (y + plan.height).min(self.frame.size[1]);
        (right > left && bottom > top).then_some(PixelBox {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    pub(crate) fn cover(&mut self, b: PixelBox) {
        self.bounds = Some(self.bounds.map_or(b, |old| old.union(&b)));
    }

    pub(crate) fn texture(&mut self, width: i64, height: i64, format: Format, mips: i64) -> i64 {
        self.program.textures.push(Texture {
            width,
            height,
            format,
            mips,
        });
        self.program.textures.len() as i64 - 1
    }

    fn known(&self, id: u64, texture: &Texture) -> Option<i64> {
        let key = &self.scratch[..];
        let found = self
            .program
            .images
            .iter()
            .zip(&self.key_spans)
            .position(|(image, span)| {
                image.id == id && image.texture == *texture && self.keys[span.range()] == *key
            });
        found.map(|i| i as i64)
    }

    fn remember(&mut self, id: u64, texture: Texture, content: crate::program::Content) -> i64 {
        let start = self.keys.len();
        self.keys.extend_from_slice(&self.scratch);
        self.key_spans.push(Span::new(start, self.scratch.len()));
        self.program.images.push(Image {
            id,
            texture,
            content,
        });
        self.program.images.len() as i64 - 1
    }

    pub(crate) fn image(&mut self, texture: Texture, own: &[Texture], inner: &[Step]) -> i64 {
        self.scratch.clear();
        self.program
            .write_image_key(&mut Writer::new(&mut self.scratch), &texture, own, inner);
        let id = hash(&self.scratch);
        if let Some(found) = self.known(id, &texture) {
            return found;
        }
        let content = self.program.add_inner(own, inner);
        self.remember(id, texture, content)
    }

    pub(crate) fn pixels(&mut self, width: i64, height: i64, format: Format, data: &[u8]) -> i64 {
        self.pixels_with(Texture::new(width, height, format), data, None)
    }

    fn pixels_with(&mut self, texture: Texture, data: &[u8], known_id: Option<u64>) -> i64 {
        self.scratch.clear();
        let mut w = Writer::new(&mut self.scratch);
        w.texture(&texture);
        w.int(0);
        w.bytes(data);
        let id = known_id.unwrap_or_else(|| hash(&self.scratch));
        if let Some(found) = self.known(id, &texture) {
            return found;
        }
        let content = crate::program::Content::Pixels(self.program.add_pixels(data));
        self.remember(id, texture, content)
    }

    pub(crate) fn no_field(&mut self) -> i64 {
        if let Some(found) = self.no_field {
            return found;
        }
        let found = self.pixels(1, 1, Format::Rgba16Float, &[0; 8]);
        self.no_field = Some(found);
        found
    }

    pub(crate) fn noise(&mut self) -> i64 {
        if let Some(found) = self.noise {
            return found;
        }
        let side = NOISE_SIDE as i64;
        let found = self.pixels_with(
            Texture::new(side, side, Format::R8Unorm),
            NOISE,
            Some(noise_id()),
        );
        self.noise = Some(found);
        found
    }

    pub(crate) fn compute(
        &mut self,
        shader: Shader,
        entry: Entry,
        bindings: &[Binding],
        target: Target,
        size: [i64; 2],
    ) -> Step {
        let action = Action::Compute {
            x: (size[0] + 7) / 8,
            y: (size[1] + 7) / 8,
        };
        self.program.step(shader, entry, target, action, bindings)
    }

    pub(crate) fn draw(
        &mut self,
        shader: Shader,
        entry: Entry,
        bindings: &[Binding],
        target: Target,
        blend: Blend,
        area: Option<PixelBox>,
    ) {
        let action = Action::Draw {
            blend,
            first: 0,
            count: 3,
            area: area.map(|a| a.area()),
        };
        let step = self.program.step(shader, entry, target, action, bindings);
        self.program.steps.push(step);
        if let (Target::Frame, Some(area)) = (target, area) {
            self.cover(area);
        }
    }

    pub(crate) fn push_step(&mut self, step: Step) {
        self.program.steps.push(step);
    }

    fn pyramid(&mut self, plan: &Plan) -> Binding<'static> {
        let p = &plan.pyramid;
        let stored = p.stored_size();
        let format = if p.capture_half {
            Format::Rgba16Float
        } else {
            Format::Rgba8Unorm
        };
        let cap = self.texture(p.cap_size[0], p.cap_size[1], format, 1);
        let pyr = if p.skips_pyramid() {
            cap
        } else {
            self.texture(stored[0], stored[1], Format::Rgba8Unorm, p.mips)
        };
        let edge = plan.root.render_options.pyramid_edge_mode;
        let pass = |this: &mut Self,
                    entry: Entry,
                    source: Binding,
                    target: i64,
                    mip: i64,
                    size: [i64; 2],
                    params: &[f32]| {
            let shader = if target == cap && p.capture_half {
                Shader::Pyramid16
            } else {
                Shader::Pyramid8
            };
            let step = this.compute(
                shader,
                entry,
                &[
                    source,
                    Binding::Target,
                    Binding::Uniform(&pad::<16>(params)),
                    Binding::LinearSampler,
                ],
                Target::Texture(target, mip),
                size,
            );
            this.program.steps.push(step);
        };
        let co = p.cap_origin_canvas();
        let capture = p.capture_parameters(plan.root_pixels, self.frame.origin_pixels);
        pass(
            self,
            Entry::Capture,
            Binding::Frame,
            cap,
            0,
            p.cap_size,
            &capture,
        );
        let captured = Rect::new(
            co[0] as f64 * p.cpx,
            co[1] as f64 * p.cpx,
            p.cap_size[0] as f64 * p.cpx,
            p.cap_size[1] as f64 * p.cpx,
        );
        if let Some(b) = self.pixel_box(captured, 1.0, 2, true) {
            self.cover(b);
        }
        if p.skips_pyramid() {
            return Binding::Texture(cap);
        }
        let copy_values = |w: i64, h: i64| p.copy_values(w, h, edge).map(|v| v as f32);
        if !p.no_base_mip {
            let (w, h) = p.level_size(0);
            pass(
                self,
                Entry::CopyBase,
                Binding::Texture(cap),
                pyr,
                0,
                [w, h],
                &copy_values(w, h),
            );
        }
        if p.blurred_level() < p.mips {
            let (w, h) = p.blurred_size();
            pass(
                self,
                Entry::CopyBlur,
                Binding::Texture(cap),
                pyr,
                p.blurred_level(),
                [w, h],
                &copy_values(w, h),
            );
        }
        for level in p.downsampled_levels() {
            let (w, h) = p.level_size(level);
            pass(
                self,
                Entry::Downsample,
                Binding::TextureMip(pyr, level - 1),
                pyr,
                level,
                [w, h],
                &p.downsample_parameters(w, h),
            );
        }
        Binding::Texture(pyr)
    }

    pub(crate) fn uniforms(
        &self,
        plan: &Plan,
        offset: [i64; 2],
        elements: Option<&[usize]>,
    ) -> [f32; COUNT] {
        let origin = Point::new(
            (self.frame.origin_pixels[0] + offset[0]) as f64,
            (self.frame.origin_pixels[1] + offset[1]) as f64,
        );
        let mut out = [0.0; COUNT];
        pack::pack_at(
            &plan.root,
            &plan.pyramid.geometry(),
            origin,
            elements,
            &mut out,
        );
        out.iter_mut().for_each(|v| *v = limited(*v));
        out
    }

    pub(crate) fn glass_bindings<'a>(
        &mut self,
        source: Binding<'a>,
        u: &'a [f32],
        v: &'a [f32; 52],
        field: Option<&'a Field>,
    ) -> [Binding<'a>; 6] {
        let image = match field {
            Some(field) => field.image,
            None => self.no_field(),
        };
        [
            source,
            Binding::LinearSampler,
            Binding::Uniform(&u[..BACKDROP_CLARITY]),
            Binding::Uniform(v),
            Binding::Image(image),
            Binding::Uniform(field.map_or(&DEFAULT_FIELD_RECT, |f| &f.rect)),
        ]
    }

    pub(crate) fn control_bindings<'a>(
        &mut self,
        source: Binding<'a>,
        u: Option<&'a [f32]>,
        values: &'a [f32; 52],
        params: &'a [f32; 84],
        aux: Option<Binding<'a>>,
        field: Option<&'a Field>,
    ) -> [Binding<'a>; 9] {
        let [a, b, c, d, e, f] =
            self.glass_bindings(source, u.unwrap_or(&ZERO_UNIFORMS), values, field);
        let aux = match aux {
            Some(aux) => aux,
            None => Binding::Image(self.no_field()),
        };
        [
            a,
            b,
            c,
            d,
            e,
            f,
            Binding::Uniform(params),
            aux,
            Binding::Image(self.noise()),
        ]
    }

    pub(crate) fn control_parameters(
        &self,
        values: &[f32],
        aux: Option<PixelBox>,
        target: Option<PixelBox>,
        table: [f32; 2],
    ) -> [f32; 84] {
        let mut p = [0.0; 84];
        p[..76].copy_from_slice(&pad::<76>(values));
        p[76..78].copy_from_slice(&[
            self.frame.origin_pixels[0] as f32,
            self.frame.origin_pixels[1] as f32,
        ]);
        p[78..80].copy_from_slice(&aux.map_or([0.0, 0.0], |b| b.origin()));
        p[80..82].copy_from_slice(&target.map_or([0.0, 0.0], |b| b.origin()));
        p[82..].copy_from_slice(&table);
        p
    }

    pub(crate) fn composite(&mut self, texture: i64, area: PixelBox, opacity: f64, hardware: bool) {
        let p = self.control_parameters(&[opacity as f32], Some(area), None, [0.0, 0.0]);
        let bindings = self.control_bindings(
            Binding::Frame,
            None,
            &[0.0; 52],
            &p,
            Some(Binding::Texture(texture)),
            None,
        );
        let (entry, blend) = if hardware {
            (Entry::OverFrag, Blend::SourceOver)
        } else {
            (Entry::GroupFrag, Blend::Replace)
        };
        self.draw(
            Shader::Controls,
            entry,
            &bindings,
            Target::Frame,
            blend,
            Some(area),
        );
    }

    pub(crate) fn mixed(
        &mut self,
        area: PixelBox,
        opacity: Option<f64>,
        body: impl FnOnce(&mut Self),
    ) {
        let Some(opacity) = opacity.filter(|o| *o < 1.0) else {
            return body(self);
        };
        let kept = self.texture(area.width, area.height, Format::Rgba8Unorm, 1);
        let p = [area.x as f32, area.y as f32, opacity as f32, 0.0];
        let field = self.no_field();
        self.draw(
            Shader::Opacity,
            Entry::KeepFrag,
            &[Binding::Frame, Binding::Image(field), Binding::Uniform(&p)],
            Target::Texture(kept, 0),
            Blend::Replace,
            None,
        );
        body(self);
        self.draw(
            Shader::Opacity,
            Entry::MixFrag,
            &[Binding::Frame, Binding::Texture(kept), Binding::Uniform(&p)],
            Target::Frame,
            Blend::Replace,
            Some(area),
        );
    }

    fn path_passes(
        &mut self,
        outline: &Outline,
        size: [i64; 2],
        scale: f64,
        distance: (f64, f64),
        target: Target,
        out: &mut Pieces,
    ) -> bool {
        let plan = FieldPasses::new(&local_steps(outline), size[0], size[1]);
        let first = out.textures.len() as i64;
        let pixel = (1.0 / scale) as f32;
        for image in plan.images {
            let seeds = matches!(image, FieldImage::Seeds | FieldImage::SpareSeeds);
            out.textures.push(Texture::new(
                size[0],
                size[1],
                if seeds {
                    Format::Rgba8Unorm
                } else {
                    Format::R32Float
                },
            ));
        }
        let mut mask = None;
        if plan.floods {
            let Some(coverage) = outline
                .coverage(size[0] as usize, size[1] as usize)
                .filter(|c| c.len() as i64 == size[0] * size[1])
            else {
                return false;
            };
            mask = Some(Binding::Image(self.pixels(
                size[0],
                size[1],
                Format::R8Unorm,
                &coverage,
            )));
        }
        let source = |image: FieldImage| Binding::Texture(first + plan.index(image) as i64);
        let into = |image: FieldImage| Target::Texture(first + plan.index(image) as i64, 0);
        for pass in &plan.passes {
            let step = match pass {
                FieldPass::Exact(segments) => {
                    let mut storage = Vec::with_capacity(4 + segments.len());
                    storage.extend([(segments.len() / 4) as f32, limited(pixel), 0.0, 0.0]);
                    storage.extend(segments.iter().copied().take(STORAGE - 4).map(limited));
                    self.compute(
                        Shader::Sdf,
                        Entry::PathCS,
                        &[Binding::PaddedStorage(&storage, STORAGE as u16), Binding::Target],
                        into(FieldImage::Distance),
                        size,
                    )
                }
                FieldPass::Edges { into: image } => {
                    let uniform = [THRESHOLD, 0.0, 0.0, 0.0];
                    let bindings =
                        masked([Binding::Uniform(&uniform), Binding::Target], mask, None);
                    self.compute(
                        Shader::Flood,
                        Entry::FloodInitCS,
                        &bindings,
                        into(*image),
                        size,
                    )
                }
                FieldPass::Jump {
                    jump,
                    from,
                    into: image,
                } => {
                    let uniform = [*jump as f32, THRESHOLD, 0.0, 0.0];
                    let bindings = masked(
                        [Binding::Uniform(&uniform), Binding::Target],
                        mask,
                        Some(source(*from)),
                    );
                    self.compute(
                        Shader::Flood,
                        Entry::FloodJumpCS,
                        &bindings,
                        into(*image),
                        size,
                    )
                }
                FieldPass::Nearest { from } => {
                    let uniform = [THRESHOLD, pixel, 0.0, 0.0];
                    let bindings = masked(
                        [Binding::Uniform(&uniform), Binding::Target],
                        mask,
                        Some(source(*from)),
                    );
                    self.compute(
                        Shader::Flood,
                        Entry::FloodFieldCS,
                        &bindings,
                        into(FieldImage::Distance),
                        size,
                    )
                }
                FieldPass::Blur {
                    parameters,
                    from,
                    into: image,
                } => {
                    let uniform = pad::<16>(parameters);
                    self.compute(
                        Shader::Sdf,
                        Entry::BlurCS,
                        &[Binding::Uniform(&uniform), Binding::Target, source(*from)],
                        into(*image),
                        size,
                    )
                }
                FieldPass::Gradients => {
                    let uniform = pad::<16>(&[distance.0 as f32, distance.1 as f32]);
                    let bindings = [
                        Binding::Uniform(&uniform),
                        Binding::Target,
                        source(FieldImage::Distance),
                        source(FieldImage::Blurred),
                    ];
                    self.compute(Shader::Sdf, Entry::GradientsCS, &bindings, target, size)
                }
            };
            out.steps.push(step);
        }
        true
    }

    fn bordered(&mut self, source: Binding, size: [i64; 2]) -> Step {
        self.compute(
            Shader::Sdf,
            Entry::BorderCS,
            &[Binding::Uniform(&[0.0; 16]), Binding::Target, source],
            Target::Image,
            [size[0] + 2, size[1] + 2],
        )
    }

    fn field(
        &mut self,
        plan: &Plan,
        rect: [f64; 4],
        size: [i64; 2],
        own: &[Texture],
        inner: &[Step],
    ) -> Field {
        let image = self.image(
            Texture::new(size[0] + 2, size[1] + 2, Format::Rgba16Float),
            own,
            inner,
        );
        let r = plan.root_rect(rect);
        let (tw, th) = (r[2] / size[0] as f64, r[3] / size[1] as f64);
        Field {
            image,
            rect: [
                (r[0] - tw) as f32,
                (r[1] - th) as f32,
                (r[2] + 2.0 * tw) as f32,
                (r[3] + 2.0 * th) as f32,
            ],
        }
    }

    fn path_field(&mut self, outline: &Outline, dark: bool, plan: &Plan) -> Option<Field> {
        let scale = plan.root.scale;
        let (w, h) = sdf::pixel_size(outline.rect[2], outline.rect[3], scale)?;
        let size = [w as i64, h as i64];
        let mut out = Pieces {
            textures: vec![Texture::new(size[0], size[1], Format::Rgba16Float)],
            steps: Vec::new(),
        };
        let side = swift_min(outline.box_rect[2], outline.box_rect[3]);
        if !self.path_passes(
            outline,
            size,
            scale,
            distances(side, dark),
            Target::Texture(0, 0),
            &mut out,
        ) {
            return None;
        }
        let border = self.bordered(Binding::Texture(0), size);
        out.steps.push(border);
        Some(self.field(plan, outline.rect, size, &out.textures, &out.steps))
    }

    fn group_field(
        &mut self,
        group: &[Member],
        rect: [f64; 4],
        smoothness: f64,
        clamp: f64,
        blur: f64,
        plan: &Plan,
    ) -> Option<Field> {
        let scale = plan.root.scale;
        let members: Vec<(Rect, Size)> = group
            .iter()
            .map(|m| {
                (
                    rect4(m.rect()),
                    Size::new(m.shape_box()[2], m.shape_box()[3]),
                )
            })
            .collect();
        let union = FieldUnion::new(&members, rect4(rect), smoothness, clamp, scale)?;
        let size = [union.width as i64, union.height as i64];
        let mut own = vec![Texture::new(size[0], size[1], Format::Rgba16Float); 2];
        let clear = pad::<16>(&[clamp as f32]);
        let mut inner = vec![self.compute(
            Shader::Sdf,
            Entry::ClearCS,
            &[Binding::Uniform(&clear), Binding::Target],
            Target::Texture(0, 0),
            size,
        )];
        for (i, part) in union.parts.iter().enumerate() {
            let part_size = [part.width as i64, part.height as i64];
            let mut piece = Pieces {
                textures: Vec::new(),
                steps: Vec::new(),
            };
            match &group[i] {
                Member::Rounded(e, _) => {
                    let values =
                        pad::<16>(&rounded_parameters(e, members[i].0, (1.0 / scale) as f32));
                    let step = self.compute(
                        Shader::Sdf,
                        Entry::RoundedCS,
                        &[Binding::Uniform(&values), Binding::Target],
                        Target::Image,
                        part_size,
                    );
                    piece.steps.push(step);
                }
                Member::Path(o) => {
                    if !self.path_passes(
                        o,
                        part_size,
                        scale,
                        union.distances(),
                        Target::Image,
                        &mut piece,
                    ) {
                        return None;
                    }
                }
            }
            let made = self.image(
                Texture::new(part_size[0], part_size[1], Format::Rgba16Float),
                &piece.textures,
                &piece.steps,
            );
            let parameters = pad::<16>(&part.parameters);
            let bindings = [
                Binding::Uniform(&parameters),
                Binding::Target,
                Binding::Texture(part.from as i64),
                Binding::Image(made),
            ];
            inner.push(self.compute(
                Shader::Sdf,
                Entry::UnionCS,
                &bindings,
                Target::Texture(part.into as i64, 0),
                size,
            ));
        }
        let mut result = union.result() as i64;
        if let Some(soften) = FieldSoften::new(blur, scale) {
            let spare = own.len() as i64;
            own.push(own[0]);
            for (horizontal, from, into) in [(true, result, spare), (false, spare, 1 - result)] {
                let values = pad::<16>(&soften.parameters(horizontal));
                inner.push(self.compute(
                    Shader::Sdf,
                    Entry::SoftenCS,
                    &[
                        Binding::Uniform(&values),
                        Binding::Target,
                        Binding::Texture(from),
                    ],
                    Target::Texture(into, 0),
                    size,
                ));
            }
            let values = pad::<16>(&[FieldSoften::NORMAL_STEP]);
            inner.push(self.compute(
                Shader::Sdf,
                Entry::NormalsCS,
                &[
                    Binding::Uniform(&values),
                    Binding::Target,
                    Binding::Texture(1 - result),
                ],
                Target::Texture(spare, 0),
                size,
            ));
            result = spare;
        }
        let border = self.bordered(Binding::Texture(result), size);
        inner.push(border);
        Some(self.field(plan, rect, size, &own, &inner))
    }

    pub fn light(&mut self, press: &Press, canvas: Size, scale: f64, gamma: f64) -> bool {
        let origin = press
            .origin
            .unwrap_or(Point::new(press.frame.x, press.frame.y));
        let k = press.state.scale;
        let map = |p: Point| Point::new(origin.x + p.x * k, origin.y + p.y * k);
        Vibrant::glows(
            &press.state,
            press.frame,
            map,
            k,
            Some(press.radius),
            press.dark,
        )
        .into_iter()
        .all(|mut glow| {
            glow.stretch = press.stretch;
            self.vibrant(glow, None, canvas, scale, gamma)
        })
    }

    pub fn glass(&mut self, g: &Glass, before_rim: Option<&dyn Fn(&mut Self) -> bool>) -> bool {
        let plan = &g.plan;
        let scene = &plan.root;
        let scale = scene.scale;
        if !scene.render_options.draw_glass || scene.elements.is_empty() {
            return self.extra(g, before_rim);
        }
        let Some(area) = self.cropped(plan) else {
            return self.extra(g, before_rim);
        };
        if let Some(opacity) = g.opacity.filter(|o| *o < 1.0)
            && g.content.is_none()
            && (scene.tint.is_some() || scene.content_fill.is_some())
        {
            let mut whole = g.clone();
            whole.opacity = None;
            let mut drawn = false;
            self.mixed(area, Some(opacity), |this| {
                drawn = this.glass(&whole, before_rim)
            });
            return drawn;
        }
        if let Some(o) = g.opacity.filter(|o| *o < 1.0)
            && g.content.is_none()
            && matches!(g.shape, Shape::Analytic)
            && g.parts == Parts::WHOLE
        {
            return self.group(g, area, o, before_rim);
        }
        let u = self.uniforms(plan, [0, 0], None);
        let sdf = match &g.shape {
            Shape::Analytic => None,
            Shape::Path(o, dark) => match self.path_field(o, *dark, plan) {
                Some(field) => Some(field),
                None => return self.fail(),
            },
            Shape::Group {
                members,
                rect,
                smoothness,
                clamp,
            } => {
                match self.group_field(members, *rect, *smoothness, *clamp, g.outline_blur, plan) {
                    Some(field) => Some(field),
                    None => return self.fail(),
                }
            }
        };
        let mut lit_field = None;
        if scene.content_fill.is_some()
            && let (
                Some(lit),
                Shape::Group {
                    members,
                    rect,
                    smoothness,
                    clamp,
                },
            ) = (&g.lit, &g.shape)
        {
            let chosen: Vec<Member> = lit.iter().map(|i| members[*i].clone()).collect();
            match self.group_field(&chosen, *rect, *smoothness, *clamp, g.outline_blur, plan) {
                Some(field) => lit_field = Some(field),
                None => return self.fail(),
            }
        }
        let lit_field = lit_field.as_ref().or(sdf.as_ref());
        if g.parts.contains(Parts::BODY) {
            let source = self.pyramid(plan);
            self.mixed(area, g.opacity, |this| {
                let bindings = this.glass_bindings(source, &u, &[0.0; 52], sdf.as_ref());
                this.draw(
                    Shader::Body,
                    Entry::GlassFrag,
                    &bindings,
                    Target::Frame,
                    Blend::SourceOver,
                    Some(area),
                );
                if g.content.is_some() {
                    this.overlays(g, &u, sdf.as_ref(), lit_field, area);
                }
            });
            if g.content.is_none() {
                self.overlays(g, &u, sdf.as_ref(), lit_field, area);
            }
        }
        if g.parts.contains(Parts::FRINGE) {
            if let (Some(f), Some(content)) = (&scene.foreground, &g.content) {
                if content.rgba.len() as i64 != content.width * content.height * 4
                    || content.width <= 0
                    || content.height <= 0
                {
                    return self.fail();
                }
                let r = plan.root_rect(content.rect);
                let v = pad::<52>(&pack_foreground_content(
                    f,
                    scale,
                    content.width,
                    content.height,
                    rect4(r),
                ));
                let picture = self.pixels(
                    content.width,
                    content.height,
                    Format::Rgba8Unorm,
                    &content.rgba,
                );
                let p = self.control_parameters(&[], None, None, [0.0, 0.0]);
                let bindings = self.control_bindings(
                    Binding::Image(picture),
                    Some(&u),
                    &v,
                    &p,
                    None,
                    sdf.as_ref(),
                );
                self.draw(
                    Shader::Controls,
                    Entry::ForegroundFrag,
                    &bindings,
                    Target::Frame,
                    Blend::SourceOver,
                    Some(area),
                );
            } else if let Some(f) = &scene.foreground {
                let v = self.foreground_values(f, plan, g.foreground_aspect);
                self.mixed(area, g.opacity, |this| {
                    let p = this.control_parameters(&[], None, None, [0.0, 0.0]);
                    let bindings =
                        this.control_bindings(Binding::Frame, Some(&u), &v, &p, None, sdf.as_ref());
                    this.draw(
                        Shader::Controls,
                        Entry::ForegroundFrag,
                        &bindings,
                        Target::Frame,
                        Blend::SourceOver,
                        Some(area),
                    );
                });
            }
        }
        if !self.extra(g, before_rim) {
            return self.fail();
        }
        if g.parts.contains(Parts::RIM)
            && let Some(rim) = scene.rim_values(1.0)
        {
            let rim = pad::<52>(&rim);
            self.mixed(area, g.opacity, |this| {
                let bindings = this.glass_bindings(Binding::Frame, &u, &rim, sdf.as_ref());
                this.draw(
                    Shader::Overlay,
                    Entry::RimFrag,
                    &bindings,
                    Target::Frame,
                    Blend::Replace,
                    Some(area),
                );
            });
        }
        true
    }

    fn extra(&mut self, g: &Glass, before_rim: Option<&dyn Fn(&mut Self) -> bool>) -> bool {
        if !g.parts.contains(Parts::RIM) {
            return true;
        }
        let scene = &g.plan.root;
        let (scale, gamma) = (scene.scale, scene.render_options.target_gamma);
        let canvas = scene.canvas;
        for press in &g.press {
            if let Some(highlight) = &press.highlight {
                self.vibrant(highlight.clone(), None, canvas, scale, gamma);
            }
            self.light(press, canvas, scale, gamma);
        }
        before_rim.is_none_or(|before| before(self))
    }

    fn overlays(
        &mut self,
        g: &Glass,
        u: &[f32],
        sdf: Option<&Field>,
        lit_field: Option<&Field>,
        area: PixelBox,
    ) {
        let scene = &g.plan.root;
        let gamma = scene.render_options.target_gamma;
        if let Some(t) = &scene.tint {
            let v = pad::<52>(&pack_tint(t, gamma, true));
            let bindings = self.glass_bindings(Binding::Frame, u, &v, sdf);
            self.draw(
                Shader::Overlay,
                Entry::TintFrag,
                &bindings,
                Target::Frame,
                Blend::Replace,
                Some(area),
            );
        }
        if let Some(f) = &scene.content_fill {
            let lit_u;
            let u = match g.lit.as_deref() {
                Some(lit) => {
                    lit_u = self.uniforms(&g.plan, [0, 0], Some(lit));
                    &lit_u[..]
                }
                None => u,
            };
            let v = pad::<52>(&pack_tint(f, gamma, false));
            let bindings = self.glass_bindings(Binding::Frame, u, &v, lit_field);
            self.draw(
                Shader::Overlay,
                Entry::TintFrag,
                &bindings,
                Target::Frame,
                Blend::Replace,
                Some(area),
            );
        }
    }

    fn foreground_values(
        &self,
        f: &crate::scene::Foreground,
        plan: &Plan,
        aspect: Option<f64>,
    ) -> [f32; 52] {
        let mut v = [0.0; 24];
        v[..22].copy_from_slice(&pack_foreground_aspect(
            f,
            plan.root.scale,
            plan.root_pixels[0],
            plan.root_pixels[1],
            aspect,
        ));
        v[22..].copy_from_slice(&[
            self.frame.origin_pixels[0] as f32,
            self.frame.origin_pixels[1] as f32,
        ]);
        pad(&v)
    }

    fn group(
        &mut self,
        g: &Glass,
        area: PixelBox,
        o: f64,
        before_rim: Option<&dyn Fn(&mut Self) -> bool>,
    ) -> bool {
        let plan = &g.plan;
        let scene = &plan.root;
        let source = self.pyramid(plan);
        let off = self.texture(area.width, area.height, Format::Rgba8Unorm, 1);
        let shifted = self.uniforms(plan, [area.x, area.y], None);
        let bindings = self.glass_bindings(source, &shifted, &[0.0; 52], None);
        self.draw(
            Shader::Body,
            Entry::GlassFrag,
            &bindings,
            Target::Texture(off, 0),
            Blend::Replace,
            None,
        );
        self.composite(off, area, o, false);
        if let Some(f) = &scene.foreground {
            let v = self.foreground_values(f, plan, g.foreground_aspect);
            let p = self.control_parameters(&[], None, None, [0.0, 0.0]);
            let bindings =
                self.control_bindings(Binding::Frame, Some(&shifted), &v, &p, None, None);
            self.draw(
                Shader::Controls,
                Entry::ForegroundFrag,
                &bindings,
                Target::Texture(off, 0),
                Blend::Replace,
                None,
            );
            self.composite(off, area, o, true);
        }
        if !self.extra(g, before_rim) {
            return self.fail();
        }
        if let Some(values) = scene.rim_values(o) {
            let values = pad::<52>(&values);
            let u = self.uniforms(plan, [0, 0], None);
            let bindings = self.glass_bindings(Binding::Frame, &u, &values, None);
            self.draw(
                Shader::Overlay,
                Entry::RimFrag,
                &bindings,
                Target::Frame,
                Blend::Replace,
                Some(area),
            );
        }
        true
    }

    pub fn vibrant(
        &mut self,
        mut v: Vibrant,
        mask: Option<Mask>,
        canvas: Size,
        scale: f64,
        gamma: f64,
    ) -> bool {
        let mut aux = None;
        let mut table = [0.0f32; 2];
        if let Some(mask) = mask {
            let (w, h) = (mask.width, mask.height);
            if w <= 0
                || h <= 0
                || w >= MAX_SIDE
                || h >= MAX_SIDE
                || mask.coverage.len() as i64 != w * h
            {
                return self.fail();
            }
            let stride = (w + 2) as usize;
            let mut texels = vec![0u8; stride * (h + 2) as usize];
            for row in 0..h as usize {
                let start = (row + 1) * stride + 1;
                texels[start..start + w as usize]
                    .copy_from_slice(&mask.coverage[row * w as usize..(row + 1) * w as usize]);
            }
            let rect = mask.rect;
            v.mask = Some(inset(
                rect,
                -(rect_ops::width(rect) / w as f64),
                -(rect_ops::height(rect) / h as f64),
            ));
            aux = Some(Binding::Image(self.pixels(
                w + 2,
                h + 2,
                Format::R8Unorm,
                &texels,
            )));
        } else if v.mask.is_some() {
            return self.fail();
        } else if let Some(k) = v.shadow_table() {
            let t = &SHADOWS[k];
            let side = t.side as i64;
            aux = Some(Binding::Image(self.pixels(
                side,
                side,
                Format::R8Unorm,
                &SHADOW_TEXELS[t.offset..t.offset + t.side * t.side],
            )));
            table = [t.left as f32, t.top as f32];
        }
        let values = v.parameters(canvas, scale, gamma);
        let mut reach: Option<Option<Rect>> = None;
        for r in [v.shape.map(|s| s.0), v.mask, v.clip.map(|c| c.0)]
            .into_iter()
            .flatten()
        {
            reach = Some(match reach {
                Some(old) => old.and_then(|old| intersection(old, r)),
                None => Some(r),
            });
        }
        let area = match reach {
            Some(reach) => match reach.and_then(|r| self.pixel_box(r, scale, 1, true)) {
                Some(b) => b,
                None => return true,
            },
            None => self.whole(),
        };
        if v.glow && !v.direct {
            let off = self.texture(area.width, area.height, Format::Rgba8Unorm, 1);
            let p = self.control_parameters(&values, None, Some(area), table);
            let bindings = self.control_bindings(Binding::Frame, None, &[0.0; 52], &p, aux, None);
            self.draw(
                Shader::Controls,
                Entry::VibrantFrag,
                &bindings,
                Target::Texture(off, 0),
                Blend::Replace,
                None,
            );
            self.composite(off, area, 1.0, true);
        } else {
            let p = self.control_parameters(&values, None, None, table);
            let bindings = self.control_bindings(Binding::Frame, None, &[0.0; 52], &p, aux, None);
            self.draw(
                Shader::Controls,
                Entry::VibrantFrag,
                &bindings,
                Target::Frame,
                Blend::Replace,
                Some(area),
            );
        }
        true
    }
}
