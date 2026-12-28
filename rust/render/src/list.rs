use crate::{Frame, TableRange, geometry::Affine};

pub use crate::path::{Path, PathStyle};

pub const MAX_COMMANDS: usize = 200_000;
pub const MAX_GROUP_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub effects: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    pub session: u64,
    pub display: u64,
    pub resources: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoxShape {
    pub frame: Frame,
    pub radii: [f32; 4],
    pub smooth: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quad {
    pub shape: BoxShape,
    pub color: u32,
    pub border: f32,
    pub border_color: u32,
    pub gradient: Option<Gradient>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    pub angle: f32,
    pub stops: TableRange,
}

#[derive(Clone, Copy, Debug)]
pub struct GradientPicture {
    pub shape: BoxShape,
    pub gradient: Gradient,
    pub center: [f64; 2],
    pub radius: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorStop {
    pub at: f32,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub shape: BoxShape,
    pub offset: [f32; 2],
    pub blur: f32,
    pub spread: f32,
    pub inset: bool,
    pub color: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct TextLine {
    pub block: u32,
    pub line: u32,
    pub x: f32,
    pub baseline: f32,
    pub scale: f32,
    pub opacity: f32,
    pub tint: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub handle: u32,
    pub time: f64,
    pub shape: BoxShape,
    pub image: Frame,
    pub tint: Option<u32>,
    pub opacity: f32,
    pub grows: f32,
}

#[derive(Debug)]
pub struct PixelPicture {
    pub frame: Frame,
    pub source: std::sync::Arc<loom_runtime::display::Pixels>,
}

#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub shadow: bool,
    pub frost: Option<crate::glass::Frost>,
    pub program: TableRange,
    pub panel: Quad,
}

#[derive(Clone, Copy, Debug)]
pub struct Backdrop {
    pub shape: BoxShape,
    pub frost: crate::glass::Frost,
    pub plate: Glass,
}

pub use loom_runtime::model::Trust;

pub fn blur_radius(points: f64, trust: Trust) -> f64 {
    let limit = match trust {
        Trust::Untrusted => 30.,
        Trust::User | Trust::App => 200.,
    };
    points.max(0.).min(limit)
}

impl Layer {
    pub fn blur(points: f64, trust: Trust) -> Self {
        Self::Blur(blur_radius(points, trust) as f32)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Cutout {
    SourceOut,
    DestinationOut,
    Copy,
}

#[derive(Clone, Copy, Debug)]
pub enum Layer {
    Composite(Frame),
    Cut {
        bounds: Frame,
        mode: Cutout,
    },
    Clip(Frame),
    RoundedClip(BoxShape),
    Mask {
        bounds: Frame,
        content: u32,
    },
    Strips {
        content: u32,
    },
    CrossFade {
        before: u32,
        progress: f32,
    },
    Opacity(f32),
    Transform(Affine),
    Place(Affine),
    Project(crate::turns::Projection),
    Blur(f32),
    ContentShadow {
        offset: [f32; 2],
        sigma: f32,
        color: u32,
    },
    Blend {
        mode: u32,
        linear: bool,
    },
    AlphaFilter {
        bounds: Frame,
        filter: crate::silhouette::Silhouette,
    },
    Shader {
        bounds: Frame,
        shader: u32,
    },
    FillBlur {
        shape: BoxShape,
        passes: TableRange,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderKind {
    Builtin(crate::shade::Builtin),
    Program { id: u32, words: TableRange },
}

#[derive(Clone, Copy, Debug)]
pub struct ShaderEffect {
    pub kind: ShaderKind,
    pub time: f32,
    pub reach: f32,
    pub arguments: crate::shade::Arguments,
    pub starts: TableRange,
    pub columns: u32,
    pub passes: TableRange,
}

#[derive(Clone, Copy, Debug)]
pub struct ShaderFill {
    pub kind: crate::shader_fills::BuiltinFill,
    pub shape: BoxShape,
    pub time: f32,
    pub arguments: crate::shader_fills::Arguments,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Layers(TableRange),
    Quad(u32),
    Path(u32),
    Shadow(u32),
    Text(u32),
    Picture(u32),
    Pixels(u32),
    ShaderFill(u32),
    Glass(u32),
    Backdrop(u32),
    GradientPicture(u32),
    Group { layer: u32, children: u32 },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Whole<'a> {
    pub quads: &'a [bool],
    pub layers: &'a [bool],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DisplayList<'a> {
    pub commands: &'a [Command],
    pub paths: &'a [Path],
    pub verbs: &'a [u8],
    pub coordinates: &'a [f32],
    pub dashes: &'a [f32],
    pub quads: &'a [Quad],
    pub whole: Whole<'a>,
    pub shadows: &'a [Shadow],
    pub text: &'a [TextLine],
    pub pictures: &'a [Picture],
    pub pixels: &'a [PixelPicture],
    pub shader_fills: &'a [ShaderFill],
    pub sampling: crate::sampling::Sampling,
    pub attached: &'a [(usize, Frame)],
    pub glass: &'a [Glass],
    pub backdrops: &'a [Backdrop],
    pub gradients: &'a [GradientPicture],
    pub layers: &'a [Layer],
    pub stops: &'a [ColorStop],
    pub programs: &'a [u8],
    pub shaders: &'a [ShaderEffect],
    pub shader_floats: &'a [f32],
    pub shader_words: &'a [u32],
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Error {
    Surface,
    Limit,
    Index,
    Group,
    Geometry,
    Effect,
    SegmentsGlass,
    Resource,
}

impl Surface {
    pub fn validate(self) -> Result<(), Error> {
        let width = (self.width * self.scale).ceil();
        let height = (self.height * self.scale).ceil();
        if self.scale > 0.0
            && self.scale <= 64.0
            && (1.0..=16384.0).contains(&width)
            && (1.0..=16384.0).contains(&height)
            && width * height <= 33_554_432.0
        {
            Ok(())
        } else {
            Err(Error::Surface)
        }
    }
}

#[inline]
pub(crate) fn frame_ok(frame: Frame) -> bool {
    [
        frame.x,
        frame.y,
        frame.width,
        frame.height,
        frame.x + frame.width,
        frame.y + frame.height,
    ]
    .into_iter()
    .fold(true, |ok, v| ok & (v as f32).is_finite())
        & (frame.width >= 0.0)
        & (frame.height >= 0.0)
}

fn shape_ok(shape: BoxShape) -> bool {
    frame_ok(shape.frame) && shape.radii.iter().all(|r| r.is_finite() && *r >= 0.0)
}

impl BoxShape {
    pub(crate) fn segment(frame: Frame) -> Self {
        Self {
            frame,
            radii: [(frame.height / 2.) as f32; 4],
            smooth: false,
        }
    }

    pub fn valid(self) -> bool {
        shape_ok(self)
    }
}

fn opacity_ok(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

impl DisplayList<'_> {
    pub fn validate(&self) -> Result<(), Error> {
        self.validate_layers(0)
    }

    pub(crate) fn validate_layers(&self, layers: usize) -> Result<(), Error> {
        let mut covered = 0usize;
        if self.commands.len() > MAX_COMMANDS || self.attached.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        for &(at, area) in self.attached {
            if at >= self.pictures.len() {
                return Err(Error::Index);
            }
            if ![area.x, area.y, area.width, area.height].into_iter().all(f64::is_finite)
                || area.width <= 0. || area.height <= 0.
            {
                return Err(Error::Geometry);
            }
        }
        let mut ends = [0; MAX_GROUP_DEPTH];
        let mut splits = [0; MAX_GROUP_DEPTH];
        let mut depth = 0;
        let mut stop_work = 0usize;
        let mut path_work = 0usize;
        let mut program_bytes = 0usize;
        for (index, command) in self.commands.iter().enumerate() {
            while depth > 0 && ends[depth - 1] == index {
                depth -= 1;
            }
            let valid = match *command {
                Command::Layers(range) => {
                    if range.start as usize != covered || range.count == 0 {
                        return Err(Error::Index);
                    }
                    covered = covered
                        .checked_add(range.count as usize)
                        .filter(|&n| n <= layers)
                        .ok_or(Error::Index)?;
                    true
                }
                Command::Group { layer, children } => {
                    let end = (index + 1)
                        .checked_add(children as usize)
                        .ok_or(Error::Group)?;
                    let enclosing = depth.checked_sub(1).map_or(self.commands.len(), |d| {
                        if index < splits[d] {
                            splits[d]
                        } else {
                            ends[d]
                        }
                    });
                    if end > enclosing || depth == MAX_GROUP_DEPTH {
                        return Err(Error::Group);
                    }
                    let layer = *self.layers.get(layer as usize).ok_or(Error::Index)?;
                    let first = match layer {
                        Layer::Mask { content, .. } | Layer::Strips { content } => content,
                        Layer::CrossFade { before, .. } => before,
                        _ => 0,
                    };
                    if first > children {
                        return Err(Error::Group);
                    }
                    splits[depth] = index + 1 + first as usize;
                    ends[depth] = end;
                    depth += 1;
                    match layer {
                        Layer::Mask { bounds, .. } | Layer::Cut { bounds, .. } => frame_ok(bounds),
                        Layer::Strips { .. } => self.commands[index + 1 + first as usize..end]
                            .iter()
                            .all(|strip| matches!(strip, Command::Quad(_))),
                        Layer::CrossFade { progress, .. } => opacity_ok(progress),
                        Layer::Composite(frame) | Layer::Clip(frame) => frame_ok(frame),
                        Layer::RoundedClip(shape) => shape_ok(shape),
                        Layer::Opacity(value) => opacity_ok(value),
                        Layer::Transform(t) | Layer::Place(t) => t.is_finite(),
                        Layer::Project(p) => p.is_finite(),
                        Layer::Blend { mode, .. } => (1..=19).contains(&mode),
                        Layer::ContentShadow { offset, sigma, .. } => {
                            offset.iter().all(|v| v.is_finite()) && sigma.is_finite() && sigma >= 0.
                        }
                        Layer::Blur(sigma) => sigma.is_finite() && sigma >= 0.0,
                        Layer::AlphaFilter { bounds, filter } => {
                            frame_ok(bounds)
                                && filter.radius.is_finite()
                                && filter.blur.is_finite()
                                && filter.blur >= 0.0
                                && filter.gain.is_finite()
                                && filter.bias.is_finite()
                                && filter.tint.iter().all(|v| v.is_finite())
                        }
                        Layer::Shader { bounds, shader } => {
                            let effect = self.shaders.get(shader as usize).ok_or(Error::Index)?;
                            effect.starts.slice(self.shader_floats).ok_or(Error::Index)?;
                            effect.passes.slice(self.shader_floats).ok_or(Error::Index)?;
                            if let ShaderKind::Program { words, .. } = effect.kind {
                                words.slice(self.shader_words).ok_or(Error::Index)?;
                            }
                            frame_ok(bounds) && effect.reach.is_finite() && effect.reach >= 0.0
                        }
                        Layer::FillBlur { shape, passes } => {
                            passes.slice(self.shader_floats).ok_or(Error::Index)?;
                            shape_ok(shape)
                        }
                    }
                }
                Command::Path(i) => {
                    let path = self.paths.get(i as usize).ok_or(Error::Index)?;
                    path.validate(self, &mut path_work)?
                        && self.brush_ok(path.gradient, &mut stop_work)?
                }
                Command::Quad(i) => self.quad_ok(
                    *self.quads.get(i as usize).ok_or(Error::Index)?,
                    &mut stop_work,
                )?,
                Command::Shadow(i) => {
                    let s = self.shadows.get(i as usize).ok_or(Error::Index)?;
                    shape_ok(s.shape)
                        && s.offset.iter().all(|v| v.is_finite())
                        && s.blur.is_finite()
                        && s.blur >= 0.0
                        && s.spread.is_finite()
                }
                Command::Text(i) => {
                    let t = self.text.get(i as usize).ok_or(Error::Index)?;
                    t.valid()
                }
                Command::Picture(i) => {
                    let p = self.pictures.get(i as usize).ok_or(Error::Index)?;
                    p.valid()
                }
                Command::Pixels(i) => {
                    frame_ok(self.pixels.get(i as usize).ok_or(Error::Index)?.frame)
                }
                Command::ShaderFill(i) => {
                    let fill = self.shader_fills.get(i as usize).ok_or(Error::Index)?;
                    shape_ok(fill.shape)
                }
                Command::GradientPicture(i) => {
                    let p = self.gradients.get(i as usize).ok_or(Error::Index)?;
                    let quad = Quad {
                        shape: p.shape,
                        gradient: Some(p.gradient),
                        ..Default::default()
                    };
                    self.quad_ok(quad, &mut stop_work)?
                        && p.center.iter().all(|&v| (v as f32).is_finite())
                        && p.radius
                            .is_none_or(|r| r.iter().all(|&v| v > 0. && (v as f32).is_finite()))
                }
                Command::Glass(i) => {
                    let glass = self.glass.get(i as usize).ok_or(Error::Index)?;
                    program_bytes += glass.program.count as usize;
                    if program_bytes > 64 << 20 {
                        return Err(Error::Limit);
                    }
                    glass.program.slice(self.programs).ok_or(Error::Index)?;
                    glass.frost.is_none_or(crate::glass::Frost::valid)
                        && self.quad_ok(glass.panel, &mut stop_work)?
                }
                Command::Backdrop(i) => {
                    let backdrop = self.backdrops.get(i as usize).ok_or(Error::Index)?;
                    shape_ok(backdrop.shape)
                        && backdrop.frost.valid()
                        && self.quad_ok(backdrop.plate.panel, &mut stop_work)?
                }
            };
            if !valid {
                return Err(Error::Geometry);
            }
        }
        if covered != layers {
            return Err(Error::Index);
        }
        Ok(())
    }

    fn quad_ok(&self, quad: Quad, work: &mut usize) -> Result<bool, Error> {
        Ok(shape_ok(quad.shape)
            && quad.border.is_finite()
            && quad.border >= 0.0
            && self.brush_ok(quad.gradient, work)?)
    }

    fn brush_ok(&self, gradient: Option<Gradient>, work: &mut usize) -> Result<bool, Error> {
        if let Some(g) = gradient {
            if g.stops.count > 256 {
                return Err(Error::Limit);
            }
            *work += g.stops.count as usize;
            if *work > 1 << 20 {
                return Err(Error::Limit);
            }
            let stops = g.stops.slice(self.stops).ok_or(Error::Index)?;
            if !g.angle.is_finite() || !stops.iter().all(|s| s.at.is_finite()) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl TextLine {
    pub fn valid(self) -> bool {
        self.x.is_finite()
            && self.baseline.is_finite()
            && self.scale.is_finite()
            && self.scale > 0.0
            && opacity_ok(self.opacity)
    }
}

impl Picture {
    pub fn valid(self) -> bool {
        shape_ok(self.shape)
            && frame_ok(self.image)
            && self.time.is_finite()
            && opacity_ok(self.opacity)
            && self.grows.is_finite()
    }
}

impl Layer {
    pub fn blend(name: &str, bounds: Frame) -> Option<Self> {
        let mode = match name {
            "sourceOut" => Cutout::SourceOut,
            "destinationOut" => Cutout::DestinationOut,
            "copy" => Cutout::Copy,
            _ => return Self::mix(name),
        };
        Some(Self::Cut { bounds, mode })
    }

    pub fn layer_filter(name: &str) -> Option<Self> {
        if name.starts_with("plus") || name.ends_with("BlendMode") {
            Self::mix(name)
        } else {
            None
        }
    }

    fn mix(name: &str) -> Option<Self> {
        const MODES: [&str; 19] = [
            "multiply",
            "screen",
            "overlay",
            "darken",
            "lighten",
            "colorDodge",
            "colorBurn",
            "softLight",
            "hardLight",
            "difference",
            "exclusion",
            "hue",
            "saturation",
            "color",
            "luminosity",
            "linearBurn",
            "linearDodge",
            "subtract",
            "divide",
        ];
        let alias = match name {
            "plusL" => Some("linearDodge"),
            "plusD" => Some("linearBurn"),
            _ => name.strip_suffix("BlendMode"),
        };
        let mode = MODES.iter().position(|&s| s == alias.unwrap_or(name))? as u32 + 1;
        Some(Self::Blend {
            mode,
            linear: alias.is_none(),
        })
    }
}
