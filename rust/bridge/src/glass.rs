#![forbid(unsafe_code)]

pub(crate) mod fields;
pub(crate) mod geometry;
pub(crate) mod lens;
pub(crate) mod wave;

use crate::{LoomBridgeAnswer, bytes};
use loom_glass::{
    CaptureFormat, Element, Foreground, Inputs, Number, Options, Point, Rect, Rgba, Rim, Scene,
    ShapeTransform, Size, Snap, Tint,
    builder::{Builder, ContentPixels, Frame, Glass, Mask, Member, Outline, Parts, Press, Shape},
    drawing::{EncodeResult, encode_result},
    lens::LensState,
    plan::Plan,
    press::PressState,
    program_controls::Vibrant,
    sdf::Step,
    segmented::{LensDraw, Segmented},
    segments::{SegmentSize, SegmentedLayout},
    tab_lens::TabLens,
    tabs::Tabs,
    warmup,
};

pub(crate) mod code;
pub(crate) mod plan;
pub(crate) mod recipe;
pub(crate) mod uniforms;

const GLASS: u64 = 0;
const VIBRANT: u64 = 1;
const LIGHT: u64 = 2;
const LENS: u64 = 3;
const TABS: u64 = 4;
const TAB_INK: u64 = 5;
const SEGMENTED: u64 = 6;
const WARM_UP: u64 = 7;
const MAX_SEGMENTS: usize = 64;
const MAX_SIDE: i64 = 8192;
const MAX_PIXELS: i64 = 16_777_216;
const MAX_FRAME: i64 = 65_536;
const MAX_ITEMS: usize = 16;
const MAX_COMMANDS: usize = 64;

enum Layer {
    Highlight(f64),
    Backdrop,
    Glass,
    Content(usize),
    Edge,
}

struct Ink {
    matrix: [f64; 20],
    area: Rect,
    press: Option<Press>,
}

#[derive(Clone, Copy)]
struct Canvas {
    size: Size,
    scale: f64,
    gamma: f64,
}

enum Command {
    Glass(Box<Glass>, Vec<Command>),
    Vibrant(Box<Vibrant>, Option<Mask>, Canvas),
    Light(Box<Press>, Canvas),
    Lens(LensDraw, Option<Box<Plan>>),
    Tabs(Tabs, Layer, Option<Box<Plan>>, f64),
    Ink(Box<Ink>, Canvas),
    Segmented(Box<Segmented>, Option<Box<Plan>>, Vec<Option<Mask>>),
    WarmUp,
}

impl Command {
    fn plan(&self) -> Option<&Plan> {
        match self {
            Self::Glass(glass, _) => Some(&glass.plan),
            Self::Lens(_, plan) | Self::Tabs(_, _, plan, _) | Self::Segmented(_, plan, _) => {
                plan.as_deref()
            }
            Self::Vibrant(..) | Self::Light(..) | Self::Ink(..) | Self::WarmUp => None,
        }
    }

    fn run(&self, builder: &mut Builder) -> bool {
        match self {
            Self::Glass(glass, before) if before.is_empty() => builder.glass(glass, None),
            Self::Glass(glass, before) => builder.glass(
                glass,
                Some(&|builder| before.iter().all(|command| command.run(builder))),
            ),
            Self::Vibrant(vibrant, mask, c) => {
                builder.vibrant((**vibrant).clone(), mask.clone(), c.size, c.scale, c.gamma)
            }
            Self::Light(press, c) => builder.light(press, c.size, c.scale, c.gamma),
            Self::Lens(draw, plan) => plan.as_ref().is_some_and(|plan| builder.lens(*draw, plan)),
            Self::Tabs(tabs, Layer::Highlight(opacity), _, gamma) => {
                builder.tab_highlight(tabs, *opacity, *gamma)
            }
            Self::Tabs(tabs, layer, plan, _) => plan.as_ref().is_some_and(|plan| match layer {
                Layer::Highlight(_) => false,
                Layer::Backdrop => builder.tab_backdrop(tabs, plan),
                Layer::Glass => builder.tab_glass(tabs, plan),
                Layer::Content(bend) => builder.tab_content(tabs, *bend, plan),
                Layer::Edge => builder.tab_edge(tabs, plan),
            }),
            Self::Ink(ink, c) => builder.tab_ink(
                ink.matrix,
                ink.area,
                ink.press.as_ref(),
                c.size,
                c.scale,
                c.gamma,
            ),
            Self::Segmented(control, plan, labels) => plan
                .as_ref()
                .is_some_and(|plan| builder.segmented(control, plan, labels)),
            Self::WarmUp => {
                warmup::build(builder);
                true
            }
        }
    }
}

struct Words<'a> {
    words: &'a [u64],
    pixels: &'a [u8],
}

impl<'a> Words<'a> {
    fn next(&mut self) -> Option<u64> {
        let (first, rest) = self.words.split_first()?;
        self.words = rest;
        Some(*first)
    }

    fn number(&mut self) -> Option<f64> {
        self.next().map(f64::from_bits)
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut out = [0.0; N];
        for slot in &mut out {
            *slot = self.number()?;
        }
        Some(out)
    }

    fn integer(&mut self) -> Option<i64> {
        self.next().map(|word| word as i64)
    }

    fn flag(&mut self) -> Option<bool> {
        match self.next()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn count(&mut self, limit: usize) -> Option<usize> {
        let count = usize::try_from(self.next()?).ok()?;
        (count <= limit && count <= self.words.len()).then_some(count)
    }

    fn list<T>(&mut self, limit: usize, item: fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        (0..self.count(limit)?).map(|_| item(self)).collect()
    }

    fn optional<T>(&mut self, item: fn(&mut Self) -> Option<T>) -> Option<Option<T>> {
        if self.flag()? {
            item(self).map(Some)
        } else {
            Some(None)
        }
    }

    fn point(&mut self) -> Option<Point> {
        let [x, y] = self.numbers()?;
        Some(Point::new(x, y))
    }

    fn size(&mut self) -> Option<Size> {
        let [width, height] = self.numbers()?;
        Some(Size::new(width, height))
    }

    fn rect(&mut self) -> Option<Rect> {
        let [x, y, width, height] = self.numbers()?;
        Some(Rect::new(x, y, width, height))
    }

    fn color(&mut self) -> Option<Rgba> {
        let [r, g, b, a] = self.numbers()?;
        Some(Rgba::new(r, g, b, a))
    }

    fn rounded(&mut self) -> Option<(Rect, f64)> {
        Some((self.rect()?, self.number()?))
    }

    fn pair(&mut self) -> Option<[i64; 2]> {
        Some([self.integer()?, self.integer()?])
    }

    fn sides(&mut self) -> Option<[i64; 2]> {
        let [width, height] = self.pair()?;
        let fits = (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height);
        (fits && width * height <= MAX_PIXELS).then_some([width, height])
    }

    fn frame_sides(&mut self) -> Option<[i64; 2]> {
        let [width, height] = self.pair()?;
        let fits = (0..=MAX_FRAME).contains(&width) && (0..=MAX_FRAME).contains(&height);
        fits.then_some([width, height])
    }

    fn element(&mut self) -> Option<Element> {
        Some(Element {
            frame: self.rect()?,
            corner_radius: self.number()?,
            continuous: self.flag()?,
            gradient_ovalization: self.number()?,
            stretch: self.size()?,
        })
    }

    fn inputs(&mut self) -> Option<Inputs> {
        let masks = [self.next()?, self.next()?];
        let mut inputs = Inputs::default();
        for (index, number) in Number::ALL.iter().enumerate() {
            if masks[index / 64] >> (index % 64) & 1 == 1 {
                inputs.numbers.set(*number, self.number()?);
            }
        }
        inputs.colors.shadow = self.optional(Self::color)?;
        inputs.colors.face = self.optional(Self::color)?;
        inputs.colors.bleed = self.optional(Self::color)?;
        inputs.shadow_offset = self.optional(Self::point)?;
        Some(inputs)
    }

    fn rim(&mut self) -> Option<Rim> {
        let [
            key_angle,
            fill_angle,
            key_spread,
            fill_spread,
            key_height,
            fill_height,
            key_amount,
            fill_amount,
            curvature,
            diffuse_amount_scale,
            diffuse_height_scale,
            diffuse_spread_scale,
        ] = self.numbers()?;
        Some(Rim {
            key_angle,
            fill_angle,
            key_spread,
            fill_spread,
            key_height,
            fill_height,
            key_amount,
            fill_amount,
            curvature,
            diffuse_amount_scale,
            diffuse_height_scale,
            diffuse_spread_scale,
            key_color: self.color()?,
            fill_color: self.color()?,
            opacity: self.number()?,
            matrix: self.numbers()?,
            clamp: self.number()?,
        })
    }

    fn tint(&mut self) -> Option<Tint> {
        Some(Tint {
            matrix: self.numbers()?,
            clamp: self.number()?,
            distances: self.numbers()?,
            alphas: self.numbers()?,
            fill_offset: self.number()?,
            bezier: self.numbers()?,
        })
    }

    fn foreground(&mut self) -> Option<Foreground> {
        let [
            refraction_amount,
            refraction_height,
            refraction_offset,
            refraction_angle,
            aberration_amount,
            aberration_height,
            aberration_offset,
            aberration_angle,
            edge_start,
            edge_end,
            edge_opacity_start,
            edge_opacity_end,
        ] = self.numbers()?;
        Some(Foreground {
            refraction_amount,
            refraction_height,
            refraction_offset,
            refraction_angle,
            aberration_amount,
            aberration_height,
            aberration_offset,
            aberration_angle,
            edge_start,
            edge_end,
            edge_opacity_start,
            edge_opacity_end,
        })
    }

    fn options(&mut self) -> Option<Options> {
        let snap = self.next()?;
        let align = self.number()?;
        Some(Options {
            capture_snap: match snap {
                0 => Snap::None,
                1 => Snap::Nearest,
                2 => Snap::Down(align),
                _ => return None,
            },
            pyramid_apron_k: self.number()?,
            pyramid_edge_mode: self.integer()?,
            pyramid_reach: self.number()?,
            pyramid_extra_outset: self.number()?,
            pyramid_covers_stretch: self.flag()?,
            pyramid_y_up: self.flag()?,
            pyramid_capture_format: match self.next()? {
                0 => CaptureFormat::Auto,
                1 => CaptureFormat::Eight,
                2 => CaptureFormat::Half,
                _ => return None,
            },
            pyramid_no_base_mip: self.integer()?,
            pyramid_lossy: self.flag()?,
            capture_lossy: self.flag()?,
            compression_rule: self.flag()?,
            draw_rim: self.flag()?,
            draw_glass: self.flag()?,
            headroom: self.number()?,
            target_gamma: self.number()?,
        })
    }

    fn transform(&mut self) -> Option<ShapeTransform> {
        Some(ShapeTransform {
            origin: self.point()?,
            scale: self.size()?,
        })
    }

    #[inline(never)]
    fn scene(&mut self) -> Option<Scene> {
        let canvas = self.size()?;
        let [scale, backdrop_scale, margin_width, smoothness] = self.numbers()?;
        let origin_px = self.point()?;
        let elements = self.list(MAX_ITEMS, Self::element)?;
        let mut scene = Scene::new("", margin_width, elements, self.inputs()?);
        scene.canvas = canvas;
        scene.scale = scale;
        scene.backdrop_scale = backdrop_scale;
        scene.smoothness = smoothness;
        scene.origin_px = origin_px;
        scene.rim = self.optional(Self::rim)?;
        scene.tint = self.optional(Self::tint)?;
        scene.foreground = self.optional(Self::foreground)?;
        scene.content_fill = self.optional(Self::tint)?;
        scene.render_options = self.options()?;
        scene.shape_transform = self.optional(Self::transform)?;
        Some(scene)
    }

    fn plan(&mut self) -> Option<Plan> {
        let scene = self.scene()?;
        let canvas = self.numbers()?;
        let origin_pixels = self.pair()?;
        let root_pixels = self.frame_sides()?;
        let [width, height] = self.sides()?;
        Some(Plan::sharing_canvas(
            &scene,
            canvas,
            origin_pixels,
            root_pixels,
            width,
            height,
        ))
    }

    fn step(&mut self) -> Option<Step> {
        Some(match self.next()? {
            0 => Step::Move(self.point()?),
            1 => Step::Line(self.point()?),
            2 => Step::Quad(self.point()?, self.point()?),
            3 => Step::Cubic(self.point()?, self.point()?, self.point()?),
            4 => Step::Close,
            _ => return None,
        })
    }

    fn outline(&mut self) -> Option<Outline> {
        let steps = self.list(usize::MAX, Self::step)?;
        let box_rect = self.numbers()?;
        let rect = self.numbers()?;
        let coverage = self.optional(Self::coverage)?.unwrap_or_default();
        Some(Outline::covered(steps, box_rect, rect, coverage))
    }

    fn coverage(&mut self) -> Option<Vec<u8>> {
        let [width, height] = self.sides()?;
        let length = usize::try_from(width * height).ok()?;
        let (coverage, rest) = self.pixels.split_at_checked(length)?;
        self.pixels = rest;
        Some(coverage.to_vec())
    }

    fn member(&mut self) -> Option<Member> {
        match self.next()? {
            0 => Some(Member::Rounded(self.element()?, self.numbers()?)),
            1 => self.outline().map(Member::Path),
            _ => None,
        }
    }

    fn shape(&mut self) -> Option<Shape> {
        match self.next()? {
            0 => Some(Shape::Analytic),
            1 => {
                let dark = self.flag()?;
                Some(Shape::Path(self.outline()?, dark))
            }
            2 => Some(Shape::Group {
                members: self.list(MAX_ITEMS, Self::member)?,
                rect: self.numbers()?,
                smoothness: self.number()?,
                clamp: self.number()?,
            }),
            _ => None,
        }
    }

    fn content(&mut self) -> Option<ContentPixels> {
        let [width, height] = self.sides()?;
        let rect = self.numbers()?;
        let length = usize::try_from(width * height * 4).ok()?;
        let (rgba, rest) = self.pixels.split_at_checked(length)?;
        self.pixels = rest;
        Some(ContentPixels {
            rgba: rgba.to_vec(),
            width,
            height,
            rect,
        })
    }

    fn press_state(&mut self) -> Option<PressState> {
        Some(PressState {
            scale: self.number()?,
            glow_center: self.point()?,
            glow_size: self.number()?,
            glow_base_size: self.number()?,
            glow_limit: self.number()?,
            glow_is_white: self.flag()?,
            glow_opacity: self.number()?,
            big_glow_opacity: self.number()?,
            active: self.flag()?,
        })
    }

    fn shadow(&mut self) -> Option<(Point, f64)> {
        Some((self.point()?, self.number()?))
    }

    fn vibrant(&mut self) -> Option<Vibrant> {
        Some(Vibrant {
            matrix: self.numbers()?,
            clamp: self.number()?,
            opacity: self.number()?,
            shape: self.optional(Self::rounded)?,
            mask: self.optional(Self::rect)?,
            clip: self.optional(Self::rounded)?,
            knock: self.optional(Self::rounded)?,
            box_shadow: self.optional(Self::shadow)?,
            shadow_base_side: self.optional(Self::number)?,
            offscreen8: self.flag()?,
            glow: self.flag()?,
            direct: self.flag()?,
            floors: self.flag()?,
            stretch: self.optional(Self::size)?,
        })
    }

    fn press(&mut self) -> Option<Press> {
        Some(Press {
            state: self.press_state()?,
            frame: self.rect()?,
            radius: self.number()?,
            dark: self.flag()?,
            highlight: self.optional(Self::vibrant)?,
            origin: self.optional(Self::point)?,
            stretch: self.optional(Self::size)?,
        })
    }

    fn lit(&mut self) -> Option<Vec<usize>> {
        self.list(MAX_ITEMS, |words| usize::try_from(words.next()?).ok())
    }

    fn glass(&mut self) -> Option<Glass> {
        let mut glass = Glass::new(self.plan()?);
        glass.shape = self.shape()?;
        glass.content = self.optional(Self::content)?;
        glass.foreground_aspect = self.optional(Self::number)?;
        glass.opacity = self.optional(Self::number)?;
        glass.press = self.list(MAX_ITEMS, Self::press)?;
        glass.parts = Parts::from_raw(u8::try_from(self.next()?).ok()?);
        glass.outline_blur = self.number().filter(|v| v.is_finite() && *v >= 0.0)?;
        glass.lit = self.optional(Self::lit)?;
        let members = match &glass.shape {
            Shape::Group { members, .. } => members.len(),
            _ => 0,
        };
        let is_inside = members == 0 || glass.lit.iter().flatten().all(|index| *index < members);
        is_inside.then_some(glass)
    }

    fn canvas(&mut self) -> Option<Canvas> {
        Some(Canvas {
            size: self.size()?,
            scale: self.number()?,
            gamma: self.number()?,
        })
    }

    fn mask(&mut self) -> Option<Mask> {
        let rect = self.rect()?;
        let [width, height] = self.sides()?;
        let length = usize::try_from(width * height).ok()?;
        let (coverage, rest) = self.pixels.split_at_checked(length)?;
        self.pixels = rest;
        Some(Mask {
            coverage: coverage.to_vec(),
            width,
            height,
            rect,
        })
    }

    fn label(&mut self) -> Option<Option<Mask>> {
        self.optional(Self::mask)
    }

    fn lens(&mut self) -> Option<Command> {
        let draw = LensDraw {
            rect: self.rect()?,
            canvas: self.size()?,
            scale: self.number()?,
            progress: self.number()?,
            dark: self.flag()?,
            draws_pill: self.flag()?,
            follows_tabs: self.flag()?,
            parts: Parts::from_raw(u8::try_from(self.next()?).ok()?),
        };
        let plan = self.optional(Self::plan)?.map(Box::new);
        Some(Command::Lens(draw, plan))
    }

    fn tabs(&mut self) -> Option<Command> {
        let rect = self.rect()?;
        let size = self.size()?;
        let [optics, progress] = self.numbers()?;
        let tabs = Tabs {
            tabs: TabLens::new(rect, size, optics, progress),
            dark: self.flag()?,
            canvas: self.size()?,
            scale: self.number()?,
        };
        let gamma = self.number()?;
        let layer = match self.next()? {
            0 => Layer::Highlight(self.number()?),
            1 => Layer::Backdrop,
            2 => Layer::Glass,
            3 => Layer::Content(usize::try_from(self.next()?).ok()?),
            4 => Layer::Edge,
            _ => return None,
        };
        let plan = self.optional(Self::plan)?.map(Box::new);
        Some(Command::Tabs(tabs, layer, plan, gamma))
    }

    fn ink(&mut self) -> Option<Command> {
        let ink = Ink {
            matrix: self.numbers()?,
            area: self.rect()?,
            press: self.optional(Self::press)?,
        };
        Some(Command::Ink(Box::new(ink), self.canvas()?))
    }

    fn lens_state(&mut self) -> Option<LensState> {
        Some(LensState {
            rect: self.rect()?,
            p: self.number()?,
            lifted: self.flag()?,
            selected: usize::try_from(self.next()?).ok()?,
            platter: self.press_state()?,
            animating: self.flag()?,
            pill_layers: self.integer()?,
            clones_grouped: self.flag()?,
            lens_scale: self.size()?,
        })
    }

    fn segmented(&mut self) -> Option<Command> {
        let advances = self.list(MAX_SEGMENTS, Self::number)?;
        let size = match self.next()? {
            0 => SegmentSize::ExtraLarge,
            1 => SegmentSize::Large,
            2 => SegmentSize::Regular,
            _ => return None,
        };
        let control = Segmented {
            layout: SegmentedLayout::new(&advances, size),
            state: self.lens_state()?,
            dark: self.flag()?,
            key: self.flag()?,
            origin: self.point()?,
        };
        let plan = self.optional(Self::plan)?.map(Box::new);
        let labels = self.list(MAX_SEGMENTS, Self::label)?;
        if control.state.selected >= advances.len() || labels.len() > advances.len() {
            return None;
        }
        Some(Command::Segmented(Box::new(control), plan, labels))
    }

    fn command(&mut self, is_nested: bool) -> Option<Command> {
        match self.next()? {
            GLASS if !is_nested => {
                let glass = self.glass()?;
                let before = (0..self.count(MAX_COMMANDS)?)
                    .map(|_| self.command(true))
                    .collect::<Option<_>>()?;
                Some(Command::Glass(Box::new(glass), before))
            }
            VIBRANT => {
                let vibrant = Box::new(self.vibrant()?);
                let mask = self.label()?;
                Some(Command::Vibrant(vibrant, mask, self.canvas()?))
            }
            LIGHT => {
                let press = Box::new(self.press()?);
                Some(Command::Light(press, self.canvas()?))
            }
            LENS => self.lens(),
            TABS => self.tabs(),
            TAB_INK => self.ink(),
            SEGMENTED => self.segmented(),
            WARM_UP => Some(Command::WarmUp),
            _ => None,
        }
    }
}

fn program(words: &[u64], pixels: &[u8]) -> Option<Vec<u8>> {
    let (inspect, words) = match words {
        [2, stream @ ..] => (true, stream),
        _ => (false, words),
    };
    let mut words = Words { words, pixels };
    let frame = words.optional(|words| {
        Some(Frame {
            origin_pixels: words.pair()?,
            size: words.frame_sides()?,
        })
    })?;
    let commands = (0..words.count(MAX_COMMANDS)?)
        .map(|_| words.command(false))
        .collect::<Option<Vec<_>>>()?;
    if !words.words.is_empty() || !words.pixels.is_empty() {
        return None;
    }
    let planned = || {
        commands
            .iter()
            .find_map(Command::plan)
            .map(|plan| Frame::window(plan.root_pixels))
    };
    let Some(frame) = frame.or_else(planned) else {
        return Some(vec![2]);
    };
    let (mut builder, mut out) = (Builder::new(frame), Vec::new());
    if inspect {
        use loom_glass::program::Target;
        if !commands.iter().all(|command| command.run(&mut builder)) {
            return None;
        }
        for step in &builder.finish()?.steps {
            let (kind, texture, mip) = match step.target {
                Target::Frame => (0, 0, 0),
                Target::Texture(i, mip) => (1, u8::try_from(i).ok()?, u8::try_from(mip).ok()?),
                Target::Image => (2, 0, 0),
            };
            out.extend([step.entry as u8, kind, texture, mip]);
        }
        return Some(out);
    }
    let result = encode_result(
        &mut builder,
        frame,
        |builder| commands.iter().all(|command| command.run(builder)),
        &mut out,
    );
    let state = match result {
        EncodeResult::Empty => 0,
        EncodeResult::Encoded => 1,
        EncodeResult::NoProgram => 2,
        EncodeResult::Invalid => 3,
    };
    if state != 1 {
        out.clear();
    }
    out.insert(0, state);
    Some(out)
}

pub(crate) fn build(words: Option<&[u64]>, pixels: Option<&[u8]>) -> LoomBridgeAnswer {
    bytes(|| program(words?, pixels?))
}

#[cfg(test)]
mod tests;
