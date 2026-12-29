use super::backdrop::BackdropFilter;
use super::depth::{Depth, Spin};
use super::keyframes::Keyframes;
use super::motion::{Motions, Shown};
use super::mask::MaskOperand;
use super::shader::Shader;
use super::shimmer::Shimmer;
use super::space::Spaced;
use super::theme::{Ink, Theme};
use super::timing::{self, MotionLimits};
use super::wallpaper::Wallpaper;
use crate::layout::page::input;
use crate::layout::style::{Input, or};
use crate::layout::tree::Kind;
use crate::model::Value;
use super::scene::physics;
use crate::session::EvaluatedProperty;
use crate::values::{Result, Values};
use loom_motion::Curve;
use std::sync::Arc;

pub(crate) mod key {
    pub const CORNER_RADIUS: u16 = 19;
    pub const SHADOW: u16 = 23;
    pub const ANIMATION: u16 = 43;
    pub const KEYFRAMES: u16 = 72;
    pub const MATCHED_GEOMETRY: u16 = 73;
    pub const GRADIENT: u16 = 75;
    pub const SHADOW_STYLE: u16 = 76;
    pub const BLUR: u16 = 77;
    pub const ROTATION_3D: u16 = 78;
    pub const MASK: u16 = 79;
    pub const PATH_DATA: u16 = 80;
    pub const PARTICLES: u16 = 82;
    pub const REPLICATE: u16 = 83;
    pub const TRANSFORM: u16 = 84;
    pub const ANCHOR: u16 = 85;
    pub const BLEND: u16 = 86;
    pub const BACKDROP: u16 = 87;
    pub const STROKE: u16 = 88;
    pub const DASH: u16 = 89;
    pub const LINE_CAP: u16 = 90;
    pub const LINE_JOIN: u16 = 91;
    pub const FILL_RULE: u16 = 92;
    pub const SPEED: u16 = 93;
    pub const TIME_OFFSET: u16 = 94;
    pub const BEGIN_TIME: u16 = 95;
    pub const SCRUB: u16 = 96;
    pub const MASK_CONTENT: u16 = 97;
    pub const CORNERS: u16 = 109;
    pub const BORDER_SIDES: u16 = 110;
    pub const CONTENT_MODE: u16 = 126;
    pub const SHADER: u16 = 135;
    pub const COLOR_ANIMATION: u16 = 148;
    pub const PHYSICS: u16 = 152;
    pub const BODY: u16 = 153;
    pub const JOINT: u16 = 159;
    pub const PREVENTS_CAPTURE: u16 = 164;
    pub const ROLL: u16 = 173;
    pub const LOADING: u16 = 205;
    pub const ALONG_PATH: u16 = 265;
    pub const BACKFACE: u16 = 182;
    pub const CUBE: u16 = 183;
    pub const GAME: u16 = 219;
    pub const BENDS_BOTTOM: u16 = 248;
    pub const ALPHA_MORPHOLOGY: u16 = 249;
    pub const ROW_PIN: u16 = 292;
    pub const SCROLL_PATH: u16 = 293;
}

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub ink: Ink,
    pub radius: f64,
    pub opacity: f64,
    pub offset: [f64; 2],
    pub follows_content: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Axial { start: [f64; 2], end: [f64; 2] },
    Radial { start: [f64; 2], end: [f64; 2] },
    Conic { center: [f64; 2], angle: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shades {
    pub shape: Shape,
    pub stops: Vec<(f64, Ink)>,
    pub(super) given: Option<Box<[(f64, Ink)]>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners {
    pub radii: [f64; 4],
    pub smooth: bool,
    pub proportional: bool,
    pub is_stroked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mixing {
    Mode { index: u32, linear: bool },
    DestinationOut,
    SourceOut,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskKind {
    Content,
    Circle,
    Capsule,
    Sweep,
    Shimmer,
    Path,
    Image,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub trim: Option<[f64; 2]>,
    pub dash: Vec<f64>,
    pub(super) dash_set: bool,
    pub phase: f64,
    pub cap: Option<Cap>,
    pub join: Option<Join>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Replicas {
    pub count: u16,
    pub offset: [f64; 2],
    pub rotation: f64,
    pub scale: f64,
    pub delay: f64,
    pub opacity_step: f64,
}

impl Replicas {
    pub fn opacity(self, copy: u16) -> f64 {
        (1.0 + f64::from(copy) * self.opacity_step).clamp(0., 1.)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ExtraEffects {
    pub(super) pie: Option<Arc<super::pie::Pie>>,
    pub(super) wave: Option<Box<super::glass_wave::Wave>>,
    pub(super) voice: Option<Box<super::voice_blob::Voice>>,
    pub(super) timer: Option<Box<super::fire_timer::Timer>>,
    pub(super) radial: Option<Box<super::radial::Meter>>,
    pub(super) picker: Option<Option<u32>>,
    pub(super) emitter: Option<Arc<super::sparks::Emitter>>,
    pub(super) dust: Option<Box<super::media_dust::MediaDust>>,
    pub(super) sprite: Option<Arc<super::scene::sprite::Sprite>>,
    pub(super) game_art: Option<Arc<super::scene::game_art::GameArt>>,
    pub(super) camera: Option<Box<super::scene::camera_view::View>>,
    pub(super) physics: Option<Box<physics::Config>>,
    pub(super) body: Option<Box<physics::Body>>,
    pub(super) body_id: Option<Arc<str>>,
    pub(super) letter_body: Option<Arc<physics::letters::Spec>>,
    pub(super) soft: Option<Arc<physics::soft::Spec>>,
    pub(super) links: Option<Arc<Vec<physics::links::Link>>>,
    pub(super) segments: Option<Box<super::SegmentTitles>>,
    pub(super) implicit_segment_panel: bool,
    pub(super) ring: Option<Box<super::infinite::Ring>>,
    pub(super) toggle: Option<Box<super::toggle::Toggle>>,
    pub(super) slider: Option<Box<super::slider::Slider>>,
    pub(super) code_field: Option<Box<(Box<str>, bool)>>,
    pub(crate) wallpaper: Option<Box<Wallpaper>>,
    pub(crate) spaced: Option<Box<Spaced>>,
    pub(crate) shader: Option<Box<Shader>>,
    pub(crate) shimmer: Option<Box<super::shimmer::Shimmer>>,
    pub(crate) mask: Option<Box<MaskOperand>>,
    pub(crate) line: Option<Box<Line>>,
    pub(crate) sides: Option<Box<[f64; 4]>>,
    pub(crate) path: Option<std::sync::Arc<str>>,
    pub(crate) backdrop: Option<Box<BackdropFilter>>,
    pub(crate) replicas: Option<Box<Replicas>>,
    pub(crate) morphology: Option<Box<super::Morphology>>,
    pub(crate) matrix: Option<std::sync::Arc<loom_motion::transforms::Matrix>>,
    pub(super) depth: Option<Arc<Depth>>,
    pub(crate) tilt: Option<Arc<super::pointer_tilt::Tilt>>,
    pub(super) glass_group: Option<f64>,
    pub(crate) glass: Option<Box<super::GlassStyle>>,
    pub(crate) text_path: Option<Box<super::TextPath>>,
    pub(crate) text_roll: Option<Box<super::text_roll::Spec>>,
    pub(crate) cube: Option<Box<super::cube::Cube>>,
    pub(crate) scroll_path: Option<Arc<super::scroll_path::ScrollPath>>,
    pub(crate) timing: Option<super::view_clock::ViewTiming>,
}

impl ExtraEffects {
    fn paints_self(&self) -> bool {
        self.pie.is_some()
            || self.wave.is_some()
            || self.voice.is_some()
            || self.timer.is_some()
            || self.radial.is_some()
            || self.picker.is_some()
            || self.emitter.is_some()
            || self.dust.is_some()
            || self.sprite.is_some()
            || self.game_art.is_some()
            || self.camera.is_some()
            || self.segments.is_some()
            || self.ring.is_some()
            || self.toggle.is_some()
            || self.slider.is_some()
            || self.wallpaper.is_some()
            || self.spaced.is_some()
            || self.shader.is_some()
            || self.shimmer.is_some()
            || self.sides.is_some()
            || self.path.is_some()
            || self.backdrop.is_some()
            || self.tilt.is_some()
            || self.glass.is_some()
    }

    fn roams(&self) -> bool {
        self.scroll_path.is_some()
            || self.matrix.is_some()
            || self.cube.is_some()
            || self.tilt.is_some()
            || self.body.is_some()
            || self.letter_body.is_some()
            || self.soft.is_some()
            || self.replicas.as_deref().is_some_and(|r| r.count > 1)
    }

    fn is_impure(&self) -> bool {
        self.roams()
            || self.shimmer.is_some()
            || self.wallpaper.is_some()
            || self.spaced.is_some()
            || self.shader.is_some()
            || self.emitter.is_some()
            || self.dust.is_some()
            || self.glass.as_deref().is_some_and(|glass| !glass.baked || glass.lens || glass.force_blur)
            || self.glass_group.is_some()
            || self.physics.is_some()
            || self.camera.is_some()
            || self.sprite.is_some()
            || self.game_art.is_some()
            || self.slider.is_some()
            || self.backdrop.is_some()
            || self.morphology.is_some()
            || self.pie.is_some()
            || self.wave.is_some()
            || self.voice.is_some()
            || self.timer.is_some()
            || self.radial.is_some()
            || self.picker.is_some()
            || self.segments.is_some()
            || self.ring.is_some()
            || self.toggle.is_some()
            || matches!(self.mask.as_deref(), Some(MaskOperand::Sweep { .. } | MaskOperand::Shimmer))
    }

    fn is_only_sides(&self) -> bool {
        let Self {
            pie,
            wave,
            voice,
            timer,
            radial,
            picker,
            emitter,
            dust,
            sprite,
            game_art,
            camera,
            physics,
            body,
            body_id,
            letter_body,
            soft,
            links,
            segments,
            implicit_segment_panel,
            ring,
            toggle,
            slider,
            code_field,
            wallpaper,
            spaced,
            shader,
            shimmer,
            mask,
            line,
            sides,
            path,
            backdrop,
            replicas,
            morphology,
            matrix,
            depth,
            tilt,
            glass_group,
            glass,
            text_path,
            text_roll,
            cube,
            scroll_path,
            timing,
        } = self;
        sides.is_some()
            && pie.is_none()
            && wave.is_none()
            && voice.is_none()
            && timer.is_none()
            && radial.is_none()
            && picker.is_none()
            && emitter.is_none()
            && dust.is_none()
            && sprite.is_none()
            && game_art.is_none()
            && camera.is_none()
            && physics.is_none()
            && body.is_none()
            && body_id.is_none()
            && letter_body.is_none()
            && soft.is_none()
            && links.is_none()
            && segments.is_none()
            && !implicit_segment_panel
            && ring.is_none()
            && toggle.is_none()
            && slider.is_none()
            && code_field.is_none()
            && wallpaper.is_none()
            && spaced.is_none()
            && shader.is_none()
            && shimmer.is_none()
            && mask.is_none()
            && line.is_none()
            && path.is_none()
            && backdrop.is_none()
            && replicas.is_none()
            && morphology.is_none()
            && matrix.is_none()
            && depth.is_none()
            && tilt.is_none()
            && glass_group.is_none()
            && glass.is_none()
            && text_path.is_none()
            && text_roll.is_none()
            && cube.is_none()
            && scroll_path.is_none()
            && timing.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    pub(crate) loading_chart: Option<bool>,
    pub(crate) loading: bool,
    pub(super) checkmark: Option<bool>,
    pub shadow: Option<Shadow>,
    pub gradient: Option<Shades>,
    pub(super) has_gradient: bool,
    pub corners: Option<Corners>,
    pub blur: f64,
    pub mixing: Option<Mixing>,
    pub is_mask: bool,
    pub bends_below: bool,
    pub(super) bends_bottom: bool,
    pub even_odd: bool,
    pub original_size: bool,
    pub(super) is_attached: bool,
    pub anchor: Option<Anchor>,
    pub guarded: bool,
    pub(super) one_sided: bool,
    pub time_offset: f64,
    pub missing: u16,
    pub(super) loses_particles: bool,
    pub plain_shadow: f64,
    pub motions: Option<Motions>,
    pub(crate) extra: Option<Box<ExtraEffects>>,
}

static DEFAULT_LINE: Line = Line {
    trim: None,
    dash: Vec::new(),
    dash_set: false,
    phase: 0.0,
    cap: None,
    join: None,
};

static EMPTY_EFFECTS: Effects = Effects {
    loading_chart: None,
    loading: false,
    checkmark: None,
    shadow: None,
    gradient: None,
    has_gradient: false,
    corners: None,
    blur: 0.0,
    mixing: None,
    is_mask: false,
    bends_below: false,
    bends_bottom: false,
    even_odd: false,
    original_size: false,
    is_attached: false,
    anchor: None,
    guarded: false,
    one_sided: false,
    time_offset: 0.0,
    missing: 0,
    loses_particles: false,
    plain_shadow: 0.0,
    motions: None,
    extra: None,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    At([f64; 2]),
    Edge { across: i8, down: i8 },
}

impl Anchor {
    pub fn unit(self, right_to_left: bool) -> [f64; 2] {
        match self {
            Self::At(at) => at,
            Self::Edge { across, down } => {
                let across = if right_to_left { -across } else { across };
                [across, down].map(|side| 0.5 + f64::from(side) / 2.0)
            }
        }
    }
}

pub(super) struct Fields<'a> {
    pub values: Values<'a>,
    pub record: Value,
}

impl<'a> Fields<'a> {
    pub fn find(&self, name: &str) -> Result<Option<Value>> {
        let Value::Record(id) = self.record else {
            return Ok(None);
        };
        let (keys, fields) = self.values.record(id)?;
        for (&key, &field) in keys.iter().zip(fields) {
            if self.values.string(key)? == name {
                return Ok(Some(field));
            }
        }
        Ok(None)
    }

    pub fn input(&self, name: &str) -> Result<Input<'a>> {
        self.find(name)?
            .map_or(Ok(Input::Null), |field| input(self.values, field))
    }

    pub fn length(&self, name: &str) -> Result<Option<f64>> {
        Ok(coordinate(self.input(name)?))
    }

    pub fn coordinate(&self, value: Value) -> Result<f64> {
        Ok(coordinate(input(self.values, value)?).unwrap_or(0.0))
    }

    pub fn list(&self, name: &str) -> Result<Option<&'a [Value]>> {
        match self.find(name)? {
            Some(Value::List(range)) => self.values.list(range).map(Some),
            _ => Ok(None),
        }
    }

    pub fn ink(&self, value: Value, theme: &mut Theme) -> Result<Ink> {
        let name = input(self.values, value)?;
        Ok(name.text().map_or(Ink::NONE, |name| theme.ink(name, true)))
    }

    pub(super) fn point(&self, name: &str) -> Result<Option<[f64; 2]>> {
        let Some(&[x, y]) = self.list(name)? else {
            return Ok(None);
        };
        let (Some(x), Some(y)) = (self.values.double(x), self.values.double(y)) else {
            return Ok(None);
        };
        let fits = |v: f64| (v as f32).is_finite();
        Ok((fits(x) && fits(y)).then_some([x, y]))
    }
}

fn coordinate(value: Input<'_>) -> Option<f64> {
    let limit = crate::layout::style::COORDINATE;
    value.double().filter(|v| !v.is_nan()).map(|v| v.clamp(-limit, limit))
}

fn shadow(fields: &Fields<'_>, theme: &mut Theme) -> Result<Option<Shadow>> {
    if !matches!(fields.record, Value::Record(_)) {
        return Ok(None);
    }
    let radius = fields.length("radius")?.unwrap_or(6.0);
    let whole = !matches!(fields.input("path")?, Input::Bool(false));
    Ok(Some(Shadow {
        ink: fields
            .input("color")?
            .text()
            .map_or(Ink::NONE, |name| theme.ink(name, false)),
        radius,
        opacity: fields.length("opacity")?.map_or(0.18, |v| f64::from(v as f32)),
        offset: [
            fields.length("x")?.unwrap_or(0.0),
            fields.length("y")?.unwrap_or(radius / 3.0),
        ],
        follows_content: !whole,
    }))
}

pub(super) fn turned(angle: f64) -> f64 {
    use std::f64::consts::TAU;
    if angle.is_finite() && angle % TAU != 0.0 {
        angle.sin().atan2(angle.cos())
    } else {
        0.0
    }
}

fn gradient(fields: &Fields<'_>, theme: &mut Theme) -> Result<Option<Shades>> {
    let Some(colors) = fields.list("colors")?.filter(|colors| !colors.is_empty()) else {
        return Ok(None);
    };
    let places = match fields.find("stops")? {
        Some(_) => fields.list("stops")?,
        None => fields.list("locations")?,
    };
    let places = places.filter(|places| places.len() == colors.len()).and_then(|places| {
        let places = places
            .iter()
            .map(|&v| fields.values.double(v).filter(|v| v.is_finite()));
        places.collect::<Option<Vec<_>>>()
    });
    let shape = match fields.input("type")?.text() {
        Some("radial") => Shape::Radial {
            start: fields.point("start")?.unwrap_or([0.5; 2]),
            end: fields.point("end")?.unwrap_or([1.0; 2]),
        },
        Some("conic") => {
            let center = match fields.point("center")? {
                Some(center) => center,
                None => fields.point("start")?.unwrap_or([0.5; 2]),
            };
            let angle = match (fields.find("startAngle")?, fields.point("end")?) {
                (None, Some(end)) => (end[1] - center[1]).atan2(end[0] - center[0]),
                (angle, _) => turned(angle.and_then(|a| fields.values.double(a)).unwrap_or(0.0)),
            };
            Shape::Conic { center, angle }
        }
        _ => match (fields.point("start")?, fields.point("end")?) {
            (Some(start), Some(end)) => Shape::Axial { start, end },
            _ => {
                let angle = fields.length("angle")?.unwrap_or(90.0).to_radians();
                let (x, y) = (angle.cos() / 2.0, angle.sin() / 2.0);
                Shape::Axial {
                    start: [0.5 - x, 0.5 - y],
                    end: [0.5 + x, 0.5 + y],
                }
            }
        },
    };
    let mut inks = Vec::with_capacity(colors.len().max(2));
    for &color in colors {
        let ink = input(fields.values, color)?
            .text()
            .map_or(Ink::NONE, |name| theme.ink(name, true));
        inks.push(ink);
    }
    let mut places = places.unwrap_or_default();
    if inks.len() == 1 {
        inks.push(inks[0]);
    }
    if places.len() != inks.len() {
        let last = (inks.len() - 1) as f64;
        places = (0..inks.len()).map(|at| at as f64 / last).collect();
    }
    let mut stops: Vec<_> = places.into_iter().zip(inks).collect();
    let given = (!stops.is_sorted_by_key(|stop| stop.0)).then(|| stops.clone().into());
    in_order(&mut stops);
    Ok(Some(Shades { shape, stops, given }))
}

pub(super) fn in_order<Color>(stops: &mut [(f64, Color)]) {
    stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
}

fn surface_matrix(fields: &Fields<'_>) -> Result<Option<loom_motion::transforms::Matrix>> {
    let list = match fields.record {
        Value::List(range) => fields.values.list(range)?,
        Value::Record(_) => match fields.find("matrix")?.or(fields.find("value")?) {
            Some(Value::List(range)) => fields.values.list(range)?,
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    let number = |i| fields.values.double(list[i]).unwrap_or(0.);
    Ok(matrix_of(list.len(), number))
}

pub(super) fn matrix_of(count: usize, number: impl Fn(usize) -> f64) -> Option<loom_motion::transforms::Matrix> {
    use loom_motion::transforms::{Affine, Matrix};
    match count {
        6 => Some(Matrix::affine(Affine(std::array::from_fn(number)))),
        16 => Some(Matrix(std::array::from_fn(number))),
        _ => None,
    }
}

fn rotation_3d(fields: &Fields<'_>) -> Result<Option<Spin>> {
    let raw = fields.find("value")?.or(fields.find("angle")?).unwrap_or(fields.record);
    let Some(angle) = fields.values.double(raw).filter(|n| n.is_finite() && *n != 0.) else {
        return Ok(None);
    };
    let mut degrees = [0.; 3];
    let name = fields.input("axis")?;
    let name = name.text().unwrap_or("y");
    let i = if name.eq_ignore_ascii_case("x") { 0 } else if name.eq_ignore_ascii_case("z") { 2 } else { 1 };
    degrees[i] = angle;
    let distance = fields.find("perspective")?.and_then(|v| fields.values.double(v)).unwrap_or(500.);
    let depth = if distance.is_normal() && distance > 0. { -1. / distance } else { 0. };
    Ok(Some(Spin { degrees, depth }))
}

fn corners(fields: &Fields<'_>, radius: f64) -> Result<Option<Corners>> {
    if !matches!(fields.record, Value::Record(_)) {
        return Ok(None);
    }
    let number = |name| -> Result<Option<f64>> {
        Ok(fields
            .find(name)?
            .and_then(|v| fields.values.double(v))
            .filter(|v| !v.is_nan()))
    };
    let all = number("all")?.unwrap_or(radius);
    let mut radii = [0.0; 4];
    let names = ["topLeading", "topTrailing", "bottomTrailing", "bottomLeading"];
    for (radius, name) in radii.iter_mut().zip(names) {
        *radius = number(name)?.unwrap_or(all).max(0.0);
    }
    let curve = fields.input("curve")?;
    let largest = radii.into_iter().fold(0.0, f64::max);
    let is_uneven = radii.iter().any(|&radius| radius > 0.0 && radius != largest);
    Ok(Some(Corners {
        radii,
        smooth: curve.text() == Some("continuous"),
        proportional: curve.text() == Some("path"),
        is_stroked: is_uneven || curve.text() == Some("drawn") || curve.text() == Some("path") && largest > 0.0,
    }))
}

impl Corners {
    pub fn fitted(&self, width: f64, height: f64) -> [f64; 4] {
        let limit = width.min(height) / 2.0;
        let radii = self
            .radii
            .map(|r| if self.proportional { r } else { r.min(limit) }.max(0.0));
        if !self.proportional {
            return radii;
        }
        let [tl, tr, br, bl] = radii;
        let fit = |side: f64, a: f64, b: f64| if a + b > side { side.max(0.0) / (a + b) } else { 1.0 };
        let sides = [
            fit(width, tl, tr),
            fit(width, bl, br),
            fit(height, tl, bl),
            fit(height, tr, br),
        ];
        let factor = sides.into_iter().fold(1.0, f64::min);
        radii.map(|r| r * factor)
    }
}

pub(super) fn mixing(name: &str) -> Option<Mixing> {
    match name {
        "destinationOut" => return Some(Mixing::DestinationOut),
        "sourceOut" => return Some(Mixing::SourceOut),
        "copy" => return Some(Mixing::Copy),
        _ => {}
    }
    let mapped = match name {
        "plusL" => Some("linearDodge"),
        "plusD" => Some("linearBurn"),
        _ => name.strip_suffix("BlendMode"),
    };
    let index = MODES.iter().position(|&mode| mode == mapped.unwrap_or(name))?;
    Some(Mixing::Mode {
        index: index as u32 + 1,
        linear: mapped.is_none(),
    })
}

fn named_glass_tint(theme: &mut Theme, name: Option<&str>) -> super::Rgba {
    let ink = name.map_or(Ink::NONE, |s| theme.ink(s, false));
    theme.color(ink, "card")
}

#[test]
fn clear_glass_names_use_the_card_fallback_but_transparent_hex_is_a_color() {
    for dark in [false, true] {
        let mut theme = Theme::standard(dark);
        let card = theme.token("card");
        for name in ["clear", "none"] {
            assert_eq!(named_glass_tint(&mut theme, Some(name)), card);
        }
        assert_eq!(named_glass_tint(&mut theme, Some("#00000000")), [0.; 4]);
    }
}

fn glass(fields: &Fields<'_>, theme: &mut Theme) -> Result<super::GlassStyle> {
    let number = |key| -> Result<Option<f64>> {
        Ok(fields
            .find(key)?
            .and_then(|v| fields.values.double(v))
            .filter(|v| !v.is_nan()))
    };
    let flag = |key, fallback| -> Result<bool> {
        match fields.find(key)? {
            None | Some(Value::Null) => Ok(fallback),
            Some(v) => fields.values.truth(v),
        }
    };
    let appearance = fields.input("appearance")?;
    let dark = match appearance.text() {
        Some("dark") => true,
        Some("light") => false,
        Some("chrome") => {
            let [r, g, b, _] = theme.token("background");
            0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5
        }
        _ => theme.dark,
    };
    let strength = number("tintAlpha")?.map(|n| n.clamp(0., 1.));
    let mut tint = match fields.find("tint")? {
        None | Some(Value::Null) => None,
        Some(Value::List(r)) if (3..=4).contains(&r.count) => {
            let list = fields.values.list(r)?;
            Some(std::array::from_fn(|i| {
                list.get(i).map_or(1., |&v| {
                    fields
                        .values
                        .double(v)
                        .filter(|v| !v.is_nan())
                        .unwrap_or(0.)
                        .clamp(0., 1.)
                })
            }))
        }
        Some(v) => {
            let name = input(fields.values, v)?;
            Some(named_glass_tint(theme, name.text()))
        }
    };
    let custom_tint = tint.is_some() && flag("customTint", false)?;
    if !custom_tint && let (Some(color), Some(alpha)) = (&mut tint, strength) {
        color[3] = alpha;
    }
    let limited = |key, limit: f64| -> Result<Option<f64>> { Ok(number(key)?.map(|n| n.clamp(0., limit))) };
    Ok(super::GlassStyle {
        baked: fields.input("material")?.text() == Some("glass") && fields.input("look")?.text() == Some("baked"),
        lens: fields.input("material")?.text() == Some("glass") && fields.input("look")?.text() != Some("baked") && !flag("forceBlur", false)?,
        dark,
        follows_system: !matches!(appearance.text(), Some("dark" | "light" | "chrome")),
        radius: number("radius")?.or(number("cornerRadius")?),
        tint,
        strength: strength.unwrap_or(0.3),
        border: flag("border", true)?,
        shadow: flag("shadow", true)?,
        force_blur: flag("forceBlur", false)?,
        custom_tint,
        clip: flag("clip", false)?,
        clear: fields.input("style")?.text() == Some("clear"),
        outline_blur: limited("outlineBlur", 64.)?,
        lens_depth: limited("lensDepth", 256.)?,
        elevation: limited("elevation", 1.)?,
        flatten: limited("flatten", 1.)?,
        clarity: limited("clarity", 1.)?,
    })
}

impl MaskOperand {
    pub fn resolve(values: Values<'_>, record: Value) -> Result<Option<Self>> {
        mask(&Fields { values, record })
    }
}

fn mask(fields: &Fields<'_>) -> Result<Option<MaskOperand>> {
    let value = input(fields.values, fields.record)?;
    let field = fields.input("value")?;
    let name = value.text().or(field.text());
    let shape = match name {
        Some("circle") => Some(MaskKind::Circle),
        Some("capsule") => Some(MaskKind::Capsule),
        Some("content") if value.text().is_some() => Some(MaskKind::Content),
        _ => None,
    };
    let number = |key| -> Result<Option<f64>> {
        Ok(fields
            .find(key)?
            .and_then(|v| fields.values.double(v))
            .filter(|v| v.is_finite()))
    };
    Ok(Some(match name {
        Some("pending" | "thinking") => {
            let thinking = name == Some("thinking");
            MaskOperand::Sweep {
                thinking,
                band: number("band")?.filter(|n| *n > 0.),
                alpha: number("alpha")?.unwrap_or(if thinking { 0.6 } else { 0.3 }),
                period: number("period")?.unwrap_or(1.),
            }
        }
        Some("shimmer") => MaskOperand::Shimmer,
        _ => {
            if let Some(Value::String(id)) = fields.find("path")? {
                let outline: Vec<f64> = if let Some(list) = fields.list("outline")? {
                    list.iter()
                        .filter_map(|v| fields.values.double(*v))
                        .filter(|v| v.is_finite() && *v > 0.)
                        .take(8)
                        .collect()
                } else {
                    number("outline")?.filter(|v| *v > 0.).into_iter().collect()
                };
                MaskOperand::Path {
                    trim: None,
                    data: fields.values.string(id)?.into(),
                    stroke: if outline.is_empty() {
                        number("stroke")?.unwrap_or(0.).max(0.)
                    } else {
                        0.
                    },
                    outline,
                    cap: match fields.input("cap")?.text() {
                        Some("round") => Cap::Round,
                        Some("square") => Cap::Square,
                        _ => Cap::Butt,
                    },
                    join: match fields.input("join")?.text() {
                        Some("round") => Join::Round,
                        Some("bevel") => Join::Bevel,
                        _ => Join::Miter,
                    },
                    even_odd: fields.input("fillRule")?.text() == Some("evenOdd"),
                }
            } else if let Some(image) = fields.find("image")? {
                MaskOperand::Image {
                    name: fields.values.text(image)?.into(),
                    slice: fields.input("slice")?.text().map(Into::into),
                    asset_scale: match fields.find("assetScale")? {
                        Some(v @ (Value::Int(_) | Value::Double(_))) => fields.values.double(v).filter(|n| n.is_finite() && *n > 0.),
                        _ => None,
                    },
                    fallback: shape,
                }
            } else if let Some(kind) = shape {
                MaskOperand::Shape(kind)
            } else {
                return Ok(None);
            }
        }
    }))
}

fn dash(line: &mut Line, fields: &Fields<'_>) -> Result<()> {
    let list = match fields.record {
        Value::List(range) => Some(fields.values.list(range)?),
        _ => match fields.find("pattern")? {
            Some(_) => fields.list("pattern")?,
            None => fields.list("value")?,
        },
    };
    let Some(list) = list.filter(|list| !list.is_empty()) else {
        return Ok(());
    };
    line.phase = fields.length("phase")?.unwrap_or(0.0);
    line.dash.clear();
    for &length in list {
        line.dash
            .push(coordinate(input(fields.values, length)?).unwrap_or(0.0).max(0.0));
    }
    Ok(())
}

fn trim(fields: &Fields<'_>, value: Input<'_>) -> Result<[f64; 2]> {
    let unit = |v: f64| if v > 0.0 { v.min(1.0) } else { 0.0 };
    if !matches!(fields.record, Value::Record(_)) {
        return Ok([0.0, unit(value.double().unwrap_or(1.0))]);
    }
    let end = match fields.input("end")?.double() {
        Some(end) => end,
        None => fields.input("value")?.double().unwrap_or(1.0),
    };
    Ok([unit(fields.input("start")?.double().unwrap_or(0.0)), unit(end)])
}

fn anchor(fields: &Fields<'_>, value: Input<'_>) -> Result<Anchor> {
    if matches!(fields.record, Value::Record(_)) {
        let unit = |name| Ok(fields.length(name)?.unwrap_or(0.5));
        return Ok(Anchor::At([unit("x")?, unit("y")?]));
    }
    let (across, down) = match value.text().unwrap_or("") {
        "leading" => (-1, 0),
        "trailing" => (1, 0),
        "top" => (0, -1),
        "bottom" => (0, 1),
        "topLeading" => (-1, -1),
        "topTrailing" => (1, -1),
        "bottomLeading" => (-1, 1),
        "bottomTrailing" => (1, 1),
        _ => (0, 0),
    };
    Ok(Anchor::Edge { across, down })
}

fn has_text(values: Values<'_>, props: &[EvaluatedProperty]) -> bool {
    const TEXTS: [u16; 4] = [0, 37, 67, 244];
    const SPANS: u16 = 125;
    props.iter().filter(|p| p.action.is_none()).any(|p| match p.value {
        Value::Null => false,
        Value::String(id) if TEXTS.contains(&p.key) => values.string(id).is_ok_and(|text| !text.is_empty()),
        _ => TEXTS.contains(&p.key) || p.key == SPANS,
    })
}

impl Effects {
    #[inline(always)]
    pub(crate) fn empty() -> &'static Self {
        &EMPTY_EFFECTS
    }

    #[inline(always)]
    pub(crate) fn extra_mut(&mut self) -> &mut ExtraEffects {
        self.extra.get_or_insert_default()
    }

    #[inline(always)]
    pub(crate) fn pie(&self) -> Option<&Arc<super::pie::Pie>> {
        self.extra.as_deref().and_then(|e| e.pie.as_ref())
    }

    #[inline(always)]
    pub(super) fn wave(&self) -> Option<&super::glass_wave::Wave> {
        self.extra.as_deref().and_then(|e| e.wave.as_deref())
    }

    #[inline(always)]
    pub(super) fn voice(&self) -> Option<&super::voice_blob::Voice> {
        self.extra.as_deref().and_then(|e| e.voice.as_deref())
    }

    #[inline(always)]
    pub(super) fn timer(&self) -> Option<&super::fire_timer::Timer> {
        self.extra.as_deref().and_then(|e| e.timer.as_deref())
    }

    #[inline(always)]
    pub(super) fn code_field(&self) -> Option<(&str, bool)> {
        self.extra.as_deref().and_then(|e| e.code_field.as_deref()).map(|(t, d)| (t.as_ref(), *d))
    }

    #[inline(always)]
    pub(super) fn radial(&self) -> Option<&super::radial::Meter> {
        self.extra.as_deref().and_then(|e| e.radial.as_deref())
    }

    #[inline(always)]
    pub(super) fn picker(&self) -> Option<Option<u32>> {
        self.extra.as_deref().and_then(|e| e.picker)
    }

    #[inline(always)]
    pub(super) fn emitter(&self) -> Option<&Arc<super::sparks::Emitter>> {
        self.extra.as_deref().and_then(|e| e.emitter.as_ref())
    }

    #[inline(always)]
    pub(super) fn dust(&self) -> Option<&super::media_dust::MediaDust> {
        self.extra.as_deref().and_then(|e| e.dust.as_deref())
    }

    #[inline(always)]
    pub(super) fn sprite(&self) -> Option<&Arc<super::scene::sprite::Sprite>> {
        self.extra.as_deref().and_then(|e| e.sprite.as_ref())
    }

    #[inline(always)]
    pub(super) fn game_art(&self) -> Option<&Arc<super::scene::game_art::GameArt>> {
        self.extra.as_deref().and_then(|e| e.game_art.as_ref())
    }

    #[inline(always)]
    pub(super) fn camera(&self) -> Option<&super::scene::camera_view::View> {
        self.extra.as_deref().and_then(|e| e.camera.as_deref())
    }

    #[inline(always)]
    pub(super) fn physics(&self) -> Option<&physics::Config> {
        self.extra.as_deref().and_then(|e| e.physics.as_deref())
    }

    #[inline(always)]
    pub(crate) fn has_camera(&self) -> bool { self.camera().is_some() }

    pub(crate) fn has_body(&self) -> bool { self.body().is_some() || self.soft().is_some() }

    pub(crate) fn has_letter_body(&self) -> bool { self.letter_body().is_some() }
    pub(super) fn letter_body(&self) -> Option<&Arc<physics::letters::Spec>> {
        self.extra.as_deref()?.letter_body.as_ref()
    }

    pub(super) fn body(&self) -> Option<&physics::Body> {
        self.extra.as_deref().and_then(|e| e.body.as_deref())
    }

    #[inline(always)]
    pub(super) fn body_id(&self) -> Option<&Arc<str>> {
        self.extra.as_deref().and_then(|e| e.body_id.as_ref())
    }

    #[inline(always)]
    pub(super) fn soft(&self) -> Option<&Arc<physics::soft::Spec>> {
        self.extra.as_deref().and_then(|e| e.soft.as_ref())
    }

    #[inline(always)]
    pub(super) fn links(&self) -> Option<&Arc<Vec<physics::links::Link>>> {
        self.extra.as_deref().and_then(|e| e.links.as_ref())
    }

    #[inline(always)]
    pub(super) fn segments(&self) -> Option<&super::SegmentTitles> {
        self.extra.as_deref().and_then(|e| e.segments.as_deref())
    }

    #[inline(always)]
    pub(super) fn ring(&self) -> Option<&super::infinite::Ring> {
        self.extra.as_deref().and_then(|e| e.ring.as_deref())
    }

    #[inline(always)]
    pub(super) fn toggle(&self) -> Option<&super::toggle::Toggle> {
        self.extra.as_deref().and_then(|e| e.toggle.as_deref())
    }

    #[inline(always)]
    pub(super) fn slider(&self) -> Option<&super::slider::Slider> {
        self.extra.as_deref().and_then(|e| e.slider.as_deref())
    }

    #[inline(always)]
    pub(crate) fn wallpaper(&self) -> Option<&Wallpaper> {
        self.extra.as_deref().and_then(|e| e.wallpaper.as_deref())
    }

    #[inline(always)]
    pub(crate) fn spaced(&self) -> Option<&Spaced> {
        self.extra.as_deref().and_then(|e| e.spaced.as_deref())
    }

    #[inline(always)]
    pub(crate) fn shader(&self) -> Option<&Shader> {
        self.extra.as_deref().and_then(|e| e.shader.as_deref())
    }

    pub(super) fn shader_mut(&mut self) -> Option<&mut Shader> {
        self.extra.as_deref_mut().and_then(|e| e.shader.as_deref_mut())
    }

    #[inline(always)]
    pub(crate) fn shimmer(&self) -> Option<&super::shimmer::Shimmer> {
        self.extra.as_deref().and_then(|e| e.shimmer.as_deref())
    }

    #[inline(always)]
    pub(crate) fn mask(&self) -> Option<&MaskOperand> {
        self.extra.as_deref().and_then(|e| e.mask.as_deref())
    }

    #[inline(always)]
    pub(crate) fn line(&self) -> &Line {
        self.extra.as_deref().and_then(|e| e.line.as_deref()).unwrap_or(&DEFAULT_LINE)
    }

    #[inline(always)]
    pub(crate) fn timing(&self) -> Option<super::view_clock::ViewTiming> {
        self.extra.as_deref().and_then(|e| e.timing)
    }

    #[inline(always)]
    pub(crate) fn sides(&self) -> Option<[f64; 4]> {
        self.extra.as_deref().and_then(|e| e.sides.as_deref().copied())
    }

    pub(crate) fn strokes_border(&self, kind: Kind) -> bool {
        kind != Kind::Segments && self.path().is_none() && self.sides().is_none()
            && (!self.line().dash.is_empty() || kind != Kind::Circle && self.corners.is_some_and(|corners| corners.is_stroked))
    }

    #[inline(always)]
    pub(crate) fn path(&self) -> Option<&Arc<str>> {
        self.extra.as_deref().and_then(|e| e.path.as_ref())
    }

    #[inline(always)]
    pub(crate) fn backdrop(&self) -> Option<&BackdropFilter> {
        self.extra.as_deref().and_then(|e| e.backdrop.as_deref())
    }

    #[inline(always)]
    pub(crate) fn replicas(&self) -> Option<Replicas> {
        self.extra.as_deref().and_then(|e| e.replicas.as_deref().copied())
    }

    #[inline(always)]
    pub(crate) fn morphology(&self) -> Option<super::Morphology> {
        self.extra.as_deref().and_then(|e| e.morphology.as_deref().copied())
    }

    #[inline(always)]
    pub(crate) fn matrix(&self) -> Option<&Arc<loom_motion::transforms::Matrix>> {
        self.extra.as_deref().and_then(|e| e.matrix.as_ref())
    }

    #[inline(always)]
    pub(super) fn depth(&self) -> Option<&Depth> {
        self.extra.as_deref().and_then(|e| e.depth.as_deref())
    }

    #[inline(always)]
    pub(crate) fn tilt(&self) -> Option<&Arc<super::pointer_tilt::Tilt>> {
        self.extra.as_deref().and_then(|e| e.tilt.as_ref())
    }

    #[inline(always)]
    pub(super) fn glass_group(&self) -> Option<f64> {
        self.extra.as_deref().and_then(|e| e.glass_group)
    }

    #[inline(always)]
    pub(crate) fn glass(&self) -> Option<super::GlassStyle> {
        self.extra.as_deref().and_then(|e| e.glass.as_deref().copied())
    }

    #[inline(always)]
    pub(crate) fn text_path(&self) -> Option<&super::TextPath> {
        self.extra.as_deref().and_then(|e| e.text_path.as_deref())
    }

    #[inline(always)]
    pub(crate) fn text_roll(&self) -> Option<&super::text_roll::Spec> {
        self.extra.as_deref().and_then(|e| e.text_roll.as_deref())
    }

    #[inline(always)]
    pub(super) fn cube(&self) -> Option<&super::cube::Cube> {
        self.extra.as_deref().and_then(|e| e.cube.as_deref())
    }

    #[inline(always)]
    pub(crate) fn scroll_path(&self) -> Option<&Arc<super::scroll_path::ScrollPath>> {
        self.extra.as_deref().and_then(|e| e.scroll_path.as_ref())
    }

    #[inline(always)]
    pub(crate) fn only_motions(&self) -> bool {
        self.loading_chart.is_none()
            && !self.loading
            && self.checkmark.is_none()
            && self.shadow.is_none()
            && self.gradient.is_none()
            && !self.has_gradient
            && self.corners.is_none()
            && self.blur == 0.0
            && self.mixing.is_none()
            && !self.is_mask
            && !self.bends_below
            && !self.bends_bottom
            && !self.even_odd
            && !self.original_size
            && !self.is_attached
            && self.anchor.is_none()
            && !self.guarded
            && !self.one_sided
            && self.time_offset == 0.0
            && self.missing == 0
            && self.plain_shadow == 0.0
            && self.extra.is_none()
    }

    #[inline(always)]
    pub(crate) fn is_empty(&self) -> bool {
        self.motions.is_none() && self.only_motions()
    }

    pub(super) fn paints_self(&self) -> bool {
        self.loading_chart.is_some()
            || self.checkmark.is_some()
            || self.shadow.is_some()
            || self.plain_shadow > 0.0
            || self.gradient.is_some()
            || self.is_mask
            || self.missing != 0
            || self.extra.as_deref().is_some_and(ExtraEffects::paints_self)
    }

    pub(crate) fn blend_paths(document: &crate::document::Document<'_>) -> Vec<crate::document::BlendPath> {
        use crate::model::PropertyValue;
        let tree = &document.tree;
        if !tree.properties.iter().any(|p| p.key == key::BLEND) {
            return Vec::new();
        }
        let mut parents = vec![Vec::new(); tree.nodes.len()];
        let mut paths = vec![crate::document::BlendPath::default(); tree.nodes.len()];
        let mut pending = Vec::new();
        for (i, node) in tree.nodes.iter().enumerate() {
            for p in node.properties.slice(&tree.properties).unwrap_or_default().iter().filter(|p| p.key == key::BLEND) {
                let cuts = match p.value {
                    PropertyValue::Constant(Value::String(id)) => matches!(document.constants.string(id).and_then(mixing),
                        Some(Mixing::Copy | Mixing::SourceOut | Mixing::DestinationOut)),
                    PropertyValue::Constant(_) => false,
                    _ => true,
                };
                paths[i].blends = true;
                pending.push((i, cuts));
            }
            for child in node.children.slice(&tree.children).unwrap_or_default() {
                if let Some(list) = parents.get_mut(child.0 as usize) {
                    list.push(i);
                }
            }
        }
        while let Some((child, cuts)) = pending.pop() {
            for &parent in &parents[child] {
                let path = &mut paths[parent];
                if !path.blends || cuts && !path.holds_cut {
                    path.blends = true;
                    path.holds_cut |= cuts;
                    pending.push((parent, cuts && Kind::from_code(tree.nodes[parent].kind).is_some_and(Kind::transparent)));
                }
            }
        }
        paths
    }

    pub(crate) fn has(key: u16) -> bool {
        matches!(
            key,
            140 | 199 | key::SHADOW
                | key::ANIMATION
                | key::KEYFRAMES..=key::MATCHED_GEOMETRY
                | key::GRADIENT..=key::PATH_DATA
                | key::PARTICLES
                | key::REPLICATE
                | key::TRANSFORM..=key::MASK_CONTENT
                | key::CORNERS
                | key::BORDER_SIDES
                | key::CONTENT_MODE
                | key::SHADER
                | key::COLOR_ANIMATION
                | key::GAME
                | key::PHYSICS | key::BODY | key::JOINT
                | key::PREVENTS_CAPTURE
                | key::LOADING
                | key::ALONG_PATH
                | key::ROLL
                | key::BACKFACE
                | key::CUBE
                | key::BENDS_BOTTOM
                | key::ALPHA_MORPHOLOGY
                | key::ROW_PIN
                | key::SCROLL_PATH
        )
    }

    pub(crate) fn triggers(kind: Kind, key: u16, raw: Value, value: Input<'_>) -> bool {
        if !Self::has(key) {
            return false;
        }
        if matches!(
            key,
            key::ANIMATION | key::COLOR_ANIMATION | key::KEYFRAMES | key::MATCHED_GEOMETRY
        ) {
            return true;
        }
        if raw == Value::Null {
            return false;
        }
        match key {
            key::SCRUB => false,
            key::SHADOW => or(value.finite(), 0.0) != 0.0,
            key::BLUR => or(value.finite(), 0.0) > 0.0,
            key::TIME_OFFSET => or(value.finite(), 0.0) != 0.0,
            key::MASK_CONTENT | key::PREVENTS_CAPTURE => value.truthy(),
            key::LOADING => kind == Kind::SearchField && value.truthy(),
            key::BENDS_BOTTOM => kind == Kind::Scroll && value.truthy(),
            key::BACKFACE => !value.truthy(),
            key::CONTENT_MODE => value.text().is_some_and(|mode| mode == "original" || mode.starts_with("viewport")),
            key::FILL_RULE => value.text() == Some("evenOdd"),
            key::LINE_CAP | key::LINE_JOIN if kind == Kind::Svg => value.text().is_some_and(|name| !name.is_empty()),
            key::LINE_CAP => matches!(value.text(), Some("round" | "square")),
            key::LINE_JOIN => matches!(value.text(), Some("round" | "bevel")),
            key::ANCHOR => !matches!(kind, Kind::Scroll | Kind::HScroll),
            key::PATH_DATA => value.text().is_some_and(|s| !s.is_empty()),
            key::BLEND => value.text().is_some_and(|s| !s.is_empty() && s != "normal"),
            _ => true,
        }
    }

    pub(crate) fn following(&self, shown: &Shown) -> Arc<Self> {
        let mut own = self.clone();
        own.follow(self, shown);
        Arc::new(own)
    }

    pub(crate) fn follow(&mut self, base: &Self, shown: &Shown) {
        self.blur = shown.blur.unwrap_or(base.blur);
        self.shadow = shown.shadow.map(|shadow| Shadow {
            ink: shadow.ink,
            radius: shadow.radius,
            opacity: shown.shadow_opacity.unwrap_or(shadow.opacity),
            offset: shadow.offset,
            follows_content: shadow.follows_content,
        });
        let trim = shown.trim.or(base.line().trim);
        let phase = shown.phase.unwrap_or(base.line().phase);
        if trim != self.line().trim || phase != self.line().phase {
            let line = self.extra_mut().line.get_or_insert_default();
            line.trim = trim;
            line.phase = phase;
        }
    }

    pub(crate) fn read(
        values: Values<'_>,
        theme: &mut Theme,
        kind: Kind,
        props: &[EvaluatedProperty],
        limits: &MotionLimits,
    ) -> Result<Option<Self>> {
        let mut found = Self::default();
        if kind == Kind::Image {
            let property = |key| props.iter().rev().find(|p| p.key == key && p.action.is_none()).map(|p| p.value);
            if let Some(Value::String(id)) = property(140) && !values.string(id)?.is_empty() {
                found.checkmark = Some(property(30).and_then(|v| values.double(v)).unwrap_or_default() != 0.);
            }
        }
        if kind == Kind::PieChart { found.extra_mut().pie = Some(Arc::new(super::pie::Pie::read(values, props, theme)?)); }
        if kind == Kind::GlassWave { found.extra_mut().wave = Some(Box::new(super::glass_wave::Wave::read(values, props, theme)?)); }
        if kind == Kind::VoiceBlob { found.extra_mut().voice = Some(Box::new(super::voice_blob::Voice::read(values, props)?)); }
        if kind == Kind::FireTimer {
            found.extra_mut().timer = Some(Box::new(super::fire_timer::Timer::read(values, props, theme)?));
        }
        if kind == Kind::CodeField {
            let mut text = String::new();
            let mut disabled = false;
            for prop in props.iter().filter(|p| p.action.is_none()) {
                match prop.key {
                    0 | 37 => values.write_text(prop.value, &mut text)?,
                    58 => disabled = values.truth(prop.value)?,
                    _ => {}
                }
            }
            found.extra_mut().code_field = Some(Box::new((text.into_boxed_str(), disabled)));
        }
        if kind == Kind::RadialProgress { found.extra_mut().radial = Some(Box::new(super::radial::Meter::read(values, props)?)); }
        if kind == Kind::ColorPicker {
            let text = props.iter().rev().find(|p| p.key == 66 && p.action.is_none()).map(|p| p.value);
            found.extra_mut().picker = Some(match text {
                Some(Value::String(id)) => super::color_picker::read(values.string(id)?),
                _ => None,
            });
        }
        if kind == Kind::InfiniteProgress { found.extra_mut().ring = Some(Default::default()); }
        if kind == Kind::Toggle { found.extra_mut().toggle = Some(Default::default()); }
        if matches!(kind, Kind::Slider | Kind::Progress)
            && let Some(slider) = super::slider::Slider::read(values, props, kind, theme)?
        {
            found.extra_mut().slider = Some(Box::new(slider));
        }
        let (mut plain, mut radius) = (0.0, 0.0);
        let mut matrix = None;
        let mut spin = None;
        let mut is_pinned = false;
        let mut bends = None;
        let mut scrub = None;
        let mut tinted_material = None;
        for prop in props.iter().filter(|p| p.action.is_none()) {
            let value = input(values, prop.value)?;
            if prop.key == 199 && let Some(g) = values.double(prop.value).filter(|v| v.is_finite() && *v >= 0.) {
                found.extra_mut().glass_group = Some(g);
            }
            if let Some(ring) = found.extra.as_deref_mut().and_then(|e| e.ring.as_deref_mut()) { ring.apply(prop.key, value); }
            if let Some(toggle) = found.extra.as_deref_mut().and_then(|e| e.toggle.as_deref_mut()) { toggle.apply(theme, prop.key, value); }
            if prop.key == key::CORNER_RADIUS {
                radius = or(value.finite(), 0.0);
            }
            if matches!(prop.key, key::ANIMATION | key::COLOR_ANIMATION | key::KEYFRAMES | key::MATCHED_GEOMETRY) {
                found.motions.get_or_insert_default();
            }
            if !Self::has(prop.key) || value == Input::Null {
                continue;
            }
            let fields = Fields {
                values,
                record: prop.value,
            };
            match prop.key {
                key::ANIMATION => {
                    let (duration, curve) = timing::curve(values, prop.value);
                    let motions = found.motions.get_or_insert_default();
                    (motions.duration, motions.curve) = (duration, curve.map(|curve| limits.curve(curve)));
                }
                key::COLOR_ANIMATION => {
                    let (duration, curve) = timing::curve(values, prop.value);
                    let plain = Curve::named("default", duration, 0.0);
                    let color = (duration > 0.0).then(|| Box::new(limits.curve(curve.unwrap_or(plain))));
                    found.motions.get_or_insert_default().color = color;
                }
                key::KEYFRAMES => {
                    let mut read = Keyframes::read(values, theme, prop.value, limits);
                    if kind != Kind::Text && let Some(read) = &mut read {
                        read.drop_letters();
                    }
                    if read.as_ref().is_some_and(|read| read.is_partial || read.drives_control) {
                        found.missing = key::KEYFRAMES;
                    }
                    let motions = found.motions.get_or_insert_default();
                    motions.has_own_text = kind == Kind::Text && has_text(values, props);
                    motions.keyframes = read.map(Arc::new);
                }
                key::SCRUB => scrub = Some(match prop.value {
                    Value::Record(_) => match fields.input("by")? {
                        Input::Null => fields.length("value")?.unwrap_or(0.0),
                        by => coordinate(by).unwrap_or(0.0),
                    },
                    _ => coordinate(value).unwrap_or(0.0),
                }),
                key::SHADOW => plain = or(value.finite(), 0.0),
                key::SHADOW_STYLE => found.shadow = shadow(&fields, theme)?,
                key::SHADER => {
                    let read = Shader::read(&fields, prop.value, kind, theme, limits.argument)?;
                    if read.as_ref().is_some_and(|shader| shader.is_partial) {
                        found.missing = key::SHADER;
                    }
                    if let Some(shader) = read {
                        found.extra_mut().shader = Some(Box::new(shader));
                    } else if let Some(extra) = found.extra.as_deref_mut() {
                        extra.shader = None;
                    }
                }
                key::GRADIENT => {
                    found.has_gradient = prop.value != Value::Null;
                    let kind = fields.input("type")?;
                    if kind.text() == Some("shimmer") {
                        if let Some(shimmer) = Shimmer::read(&fields, theme)? {
                            found.extra_mut().shimmer = Some(Box::new(shimmer));
                            continue;
                        } else if let Some(extra) = found.extra.as_deref_mut() {
                            extra.shimmer = None;
                        }
                    }
                    if kind.text() == Some("wallpaper") {
                        if let Some(wallpaper) = Wallpaper::read(&fields, theme, limits.duration)? {
                            found.extra_mut().wallpaper = Some(Box::new(wallpaper));
                        } else if let Some(extra) = found.extra.as_deref_mut() {
                            extra.wallpaper = None;
                        }
                        continue;
                    }
                    if let Some(spaced) = Spaced::read(&fields)? {
                        found.extra_mut().spaced = Some(Box::new(spaced));
                    } else {
                        if let Some(extra) = found.extra.as_deref_mut() {
                            extra.spaced = None;
                        }
                        found.gradient = gradient(&fields, theme)?;
                    }
                }
                key::BLUR => found.blur = or(value.finite(), 0.0).clamp(0.0, limits.blur),
                key::MASK => {
                    let read = MaskOperand::resolve(values, prop.value)?;
                    if matches!(read, Some(MaskOperand::Sweep { .. } | MaskOperand::Shimmer)) {
                        found.missing = key::MASK;
                    }
                    if let Some(mask) = read {
                        found.extra_mut().mask = Some(Box::new(mask));
                    } else if let Some(extra) = found.extra.as_deref_mut() {
                        extra.mask = None;
                    }
                }
                key::MASK_CONTENT => found.is_mask = value.truthy(),
                key::PATH_DATA => {
                    if let Some(path) = value.text().filter(|s| !s.is_empty()) {
                        found.extra_mut().path = Some(path.into());
                    } else if let Some(extra) = found.extra.as_deref_mut() {
                        extra.path = None;
                    }
                }
                key::BLEND => found.mixing = mixing(value.text().unwrap_or("")),
                key::BACKDROP => {
                    tinted_material = None;
                    if let Some(extra) = found.extra.as_deref_mut() {
                        extra.glass = None;
                        extra.backdrop = None;
                    }
                    found.bends_below = fields.input("material")?.text() == Some("displacement");
                    if kind == Kind::Segments && prop.value != Value::Null
                        || fields.input("material")?.text() == Some("glass")
                        || value.text() == Some("glass")
                    {
                        let mut panel = glass(&fields, theme)?;
                        if kind == Kind::Segments {
                            panel.baked = fields.input("look")?.text() == Some("baked");
                            panel.lens = !panel.baked && !panel.force_blur;
                            panel.radius.get_or_insert(999.);
                        }
                        found.extra_mut().glass = Some(Box::new(panel));
                    } else if prop.value != Value::Null {
                        let filter = BackdropFilter::read(&fields, prop.value, theme, limits.blur)?;
                        let tinted = fields.find("tint")?.is_some();
                        if found.bends_below {
                            found.missing = key::BACKDROP;
                        } else if !filter.blurs() && tinted {
                            found.extra_mut().glass = Some(Box::new(glass(&fields, theme)?));
                        } else {
                            if !filter.blurs() {
                                found.missing = key::BACKDROP;
                            }
                            if tinted {
                                match filter.cover {
                                    super::Cover::Plain(_) => found.extra_mut().glass = Some(Box::new(glass(&fields, theme)?)),
                                    super::Cover::Material(_) => tinted_material = Some(fields),
                                    _ => {}
                                }
                            }
                            found.extra_mut().backdrop = Some(Box::new(filter));
                        }
                    }
                }
                key::REPLICATE if prop.value != Value::Null => {
                    let count = fields.length("count")?.or(fields.length("value")?).or(value.double()).unwrap_or(1.);
                    found.extra_mut().replicas = Some(Box::new(Replicas {
                        count: count.max(1.).min(f64::from(limits.replicas)) as u16,
                        offset: [fields.length("x")?.unwrap_or(0.), fields.length("y")?.unwrap_or(0.)],
                        rotation: fields.length("rotation")?.unwrap_or(0.) * std::f64::consts::PI / 180.,
                        scale: fields.length("scale")?.unwrap_or(1.),
                        delay: fields.length("delay")?.unwrap_or(0.),
                        opacity_step: fields.length("opacity")?.or(fields.length("alpha")?).unwrap_or(0.),
                    }));
                }
                key::STROKE => {
                    let t = trim(&fields, value)?;
                    found.extra_mut().line.get_or_insert_default().trim = Some(t);
                }
                key::DASH => {
                    let mut line = found.line().clone();
                    line.dash_set = prop.value != Value::Null;
                    dash(&mut line, &fields)?;
                    if line != DEFAULT_LINE {
                        found.extra_mut().line = Some(Box::new(line));
                    } else if let Some(extra) = found.extra.as_deref_mut() {
                        extra.line = None;
                    }
                }
                key::LINE_CAP => {
                    let cap = value.text().filter(|name| !name.is_empty()).map(|name| match name {
                        "round" => Cap::Round,
                        "square" => Cap::Square,
                        _ => Cap::Butt,
                    });
                    if cap.is_some() || found.extra.as_deref().is_some_and(|e| e.line.is_some()) {
                        found.extra_mut().line.get_or_insert_default().cap = cap;
                    }
                }
                key::LINE_JOIN => {
                    let join = value.text().filter(|name| !name.is_empty()).map(|name| match name {
                        "round" => Join::Round,
                        "bevel" => Join::Bevel,
                        _ => Join::Miter,
                    });
                    if join.is_some() || found.extra.as_deref().is_some_and(|e| e.line.is_some()) {
                        found.extra_mut().line.get_or_insert_default().join = join;
                    }
                }
                key::FILL_RULE => found.even_odd = value.text() == Some("evenOdd"),
                key::CORNERS => bends = Some(prop.value),
                key::BORDER_SIDES if matches!(prop.value, Value::Record(_)) => {
                    let mut sides = [0.0; 4];
                    for (side, name) in sides.iter_mut().zip(["top", "trailing", "bottom", "leading"]) {
                        *side = fields.length(name)?.unwrap_or(0.0).max(0.0);
                    }
                    found.extra_mut().sides = Some(Box::new(sides));
                }
                key::CONTENT_MODE => {
                    found.original_size = value.text() == Some("original");
                    found.is_attached = kind == Kind::Image && value.text().is_some_and(|mode| mode.starts_with("viewport"));
                }
                key::ANCHOR if !matches!(kind, Kind::Scroll | Kind::HScroll) => {
                    found.anchor = Some(anchor(&fields, value)?);
                }
                key::GAME => {
                    let game_art = super::scene::game_art::GameArt::read(&fields).map(Arc::new);
                    let id = props.iter().rev().find(|p| p.key == 48 && p.action.is_none())
                        .map(|p| input(values, p.value)).transpose()?.unwrap_or(Input::Null);
                    let sprite = super::scene::sprite::Sprite::read(&fields, id.text().unwrap_or("")).map(Arc::new);
                    if game_art.is_some() || sprite.is_some() || found.extra.is_some() {
                        let extra = found.extra_mut();
                        extra.game_art = game_art;
                        extra.sprite = sprite;
                    }
                }
                key::PHYSICS => {
                    let extra = found.extra_mut();
                    extra.physics = Some(Box::new(physics::Config::read(&fields)?));
                    extra.camera = super::scene::camera_view::View::read(&fields)?.map(Box::new);
                }
                key::BODY if matches!(prop.value, Value::Record(_)) => {
                    let id = props.iter().rev().find(|p| p.key == 48 && p.action.is_none())
                        .map(|p| input(values, p.value)).transpose()?.unwrap_or(Input::Null);
                    if fields.input("letters")?.truthy() {
                        if kind == Kind::Text && let Some(name) = id.text().filter(|s| !s.is_empty()) {
                            found.extra_mut().letter_body = Some(Arc::new(physics::letters::Spec::read(&fields, name)?));
                        }
                    } else {
                        let extra = found.extra_mut();
                        extra.soft = physics::soft::Spec::read(&fields, id.text().unwrap_or(""))?.map(Arc::new);
                        if extra.soft.is_none() {
                            extra.body = Some(Box::new(physics::Body::read(&fields)?));
                            extra.body_id = id.text().filter(|s| !s.is_empty()).map(Arc::from);
                        }
                    }
                }
                key::JOINT => {
                    if let Some(links) = physics::links::Link::read_all(&fields, theme)?.map(Arc::new) {
                        found.extra_mut().links = Some(links);
                    } else if let Some(extra) = found.extra.as_deref_mut() {
                        extra.links = None;
                    }
                }
                key::ALONG_PATH if matches!((kind, prop.value), (Kind::Text, Value::Record(_))) => {
                    found.extra_mut().text_path = Some(Box::new(super::TextPath::read(&fields)?));
                }
                key::ROLL if matches!((kind, prop.value), (Kind::Text, Value::Record(_))) => {
                    found.extra_mut().text_roll = Some(Box::new(super::text_roll::Spec::read(&fields)?));
                }
                key::PREVENTS_CAPTURE => found.guarded = value.truthy(),
                key::LOADING => found.loading = kind == Kind::SearchField && value.truthy(),
                key::BENDS_BOTTOM => found.bends_bottom = kind == Kind::Scroll && value.truthy(),
                key::BACKFACE => found.one_sided = !value.truthy(),
                key::CUBE if matches!(prop.value, Value::Record(_)) => {
                    found.extra_mut().cube = Some(Box::new(super::cube::Cube::read(&fields)?));
                }
                key::ROW_PIN => is_pinned = limits.draws_pins && prop.value != Value::Null,
                key::SCROLL_PATH => {
                    if let Some(scroll_path) = super::scroll_path::ScrollPath::read(&fields)?.map(Arc::new) {
                        found.extra_mut().scroll_path = Some(scroll_path);
                    } else if let Some(extra) = found.extra.as_deref_mut() {
                        extra.scroll_path = None;
                    }
                }
                key::ROTATION_3D => spin = rotation_3d(&fields)?,
                key::TRANSFORM if kind != Kind::Scene3D => matrix = surface_matrix(&fields)?,
                key::PARTICLES => {
                    let id = props.iter().rev().find(|p| p.key == 48 && p.action.is_none());
                    let seed = match id.map(|p| p.value) {
                        Some(Value::String(i)) => loom_terrain_particles::rules::seed(values.string(i)?.as_bytes()),
                        _ => loom_terrain_particles::rules::seed(&[]),
                    };
                    let image = props.iter().rev().find(|p| kind == Kind::Particles && p.key == 29 && p.action.is_none());
                    let image = image.map(|p| input(values, p.value)).transpose()?;
                    let emitter = super::sparks::Emitter::read(&fields, image.as_ref().and_then(|image| image.text()), seed, theme, limits)?.map(Arc::new);
                    if let Some(emitter) = emitter {
                        found.extra_mut().emitter = Some(emitter);
                    } else {
                        if let Some(extra) = found.extra.as_deref_mut() {
                            extra.emitter = None;
                        }
                        found.missing = prop.key;
                        if let Some(dust) = super::media_dust::MediaDust::read(&fields, (limits.particles < MotionLimits::TRUSTED.particles).then_some(limits.particles as f64))? {
                            found.extra_mut().dust = Some(Box::new(dust));
                        } else if let Some(extra) = found.extra.as_deref_mut() {
                            extra.dust = None;
                        }
                    }
                    found.loses_particles = found.emitter().is_none() && found.dust().is_none();
                }
                key::TIME_OFFSET => found.time_offset = or(value.finite(), 0.0),
                key::SPEED => found.extra_mut().timing.get_or_insert_default().speed = or(value.finite(), 1.0),
                key::BEGIN_TIME => found.extra_mut().timing.get_or_insert_default().begin = or(value.finite(), 0.0),
                key::TRANSFORM => found.missing = prop.key,
                key::ALPHA_MORPHOLOGY if matches!(prop.value, Value::Record(_)) => {
                    let limit = limits.morphology.min(limits.blur);
                    let number = |key| -> Result<Option<f64>> { Ok(fields.find(key)?.and_then(|v| values.double(v))) };
                    let finite = |n: Option<f64>, fallback| n.filter(|x| x.is_finite()).unwrap_or(fallback);
                    let threshold = if let Some(raw) = number("threshold")? {
                        let cutoff = finite(Some(raw), 0.5).clamp(0., 1.);
                        let width = finite(number("softness")?, 1./255.).clamp(1./255., 1.);
                        Some([1./width, 0.5-cutoff/width])
                    } else { None };
                    let ink = fields.input("color")?.text().map_or(Ink::NONE, |s| theme.ink(s, true));
                    found.extra_mut().morphology = Some(Box::new(super::Morphology {
                        radius: finite(number("radius")?, 0.).clamp(-limit, limit),
                        blur: finite(number("blur")?, 0.).clamp(0., limit),
                        threshold, invert: values.truth(fields.find("invert")?.unwrap_or(Value::Null))?,
                        tint: theme.color(ink, "white"),
                        frame: crate::model::Frame::default(),
                    }));
                }
                _ => {}
            }
        }
        if let Some(record) = bends {
            found.corners = corners(&Fields { values, record }, radius)?;
        }
        if matrix.is_some() || spin.is_some() {
            let depth = Depth { matrix, spin: spin.unwrap_or_default() };
            let extra = found.extra_mut();
            (extra.matrix, extra.depth) = (depth.whole().map(Arc::new), Some(Arc::new(depth)));
        }
        if is_pinned && found.scroll_path().is_none() {
            found.extra_mut().scroll_path = Some(Arc::new(super::scroll_path::ScrollPath::still()));
        }
        found.plain_shadow = plain;
        let has_path = found.path().is_some();
        if has_path && let Some(fields) = tinted_material {
            let extra = found.extra_mut();
            extra.backdrop = None;
            extra.glass = Some(Box::new(glass(&fields, theme)?));
        }
        if let Some(shadow) = &mut found.shadow {
            shadow.follows_content |= has_path;
        } else if plain > 0.0 {
            found.shadow = Some(Shadow {
                ink: theme.ink("#000000ff", true),
                radius: plain,
                opacity: 0.18,
                offset: [0.0, plain / 3.0],
                follows_content: false,
            });
        }
        if let Some(motions) = &mut found.motions {
            motions.scrub = scrub;
        }
        if kind == Kind::Segments {
            let segments = Box::new(super::SegmentTitles::read(values, props, theme.compact)?);
            let themed = segments.custom.is_some();
            let extra = found.extra_mut();
            extra.segments = Some(segments);
            if !themed && extra.glass.is_none() && extra.backdrop.is_none() && extra.path.is_none() {
                extra.implicit_segment_panel = true;
                let mut panel = glass(&Fields { values, record: Value::Null }, theme)?;
                panel.radius = Some(999.);
                panel.lens = true;
                extra.glass = Some(Box::new(panel));
            }
        }
        if let Some(extra) = found.extra.as_deref_mut() {
            if extra.line.as_deref() == Some(&DEFAULT_LINE) {
                extra.line = None;
            }
            if *extra == ExtraEffects::default() {
                found.extra = None;
            }
        }
        Ok((!found.is_empty()).then_some(found))
    }

    pub(crate) fn stand_alone(&mut self) {
        (self.blur, self.mixing, self.one_sided) = (0., None, false);
        if let Some(extra) = self.extra.as_deref_mut() {
            (extra.matrix, extra.depth, extra.tilt) = (None, None, None);
            if *extra == ExtraEffects::default() {
                self.extra = None;
            }
        }
    }

    pub(crate) fn spread(&self) -> f64 {
        60.0 + 3.0 * self.blur + self.morphology().map_or(0., |m| m.radius.abs() + 3. * m.blur)
    }

    pub(crate) fn ink_reach(&self) -> f64 {
        let shadow = self.shadow.map_or(0.0, |s| 3.0 * s.radius + s.offset[0].abs().max(s.offset[1].abs()));
        self.spread() - 60.0 + 3.0 * self.plain_shadow + shadow
    }

    pub(crate) fn roams(&self) -> bool {
        self.motions.is_some() || self.strays()
    }

    pub(super) fn strays(&self) -> bool {
        self.extra.as_deref().is_some_and(ExtraEffects::roams)
    }

    #[inline(always)]
    pub(super) fn is_impure(&self) -> bool {
        self.is_attached
            || self.guarded
            || self.bends_below
            || self.mixing.is_some()
            || self.loading_chart.is_some()
            || self.checkmark.is_some()
            || self.extra.as_deref().is_some_and(ExtraEffects::is_impure)
    }

    #[inline(always)]
    pub(super) fn opens_group(&self) -> bool {
        self.mixing.is_some()
            || self.blur > 0.0
            || self.shadow.is_some_and(|shadow| shadow.follows_content)
            || self.extra.as_deref().is_some_and(|ex| {
                ex.morphology.is_some() || ex.shader.is_some() || ex.mask.is_some()
            })
    }

    #[inline(always)]
    pub(super) fn has_surface(&self) -> bool {
        self.shadow.is_some_and(|shadow| !shadow.follows_content)
            || self.gradient.is_some()
            || self.extra.as_deref().is_some_and(|ex| {
                ex.tilt.is_some()
                    || ex.path.is_some()
                    || ex.glass.is_some()
                    || ex.backdrop.is_some()
                    || ex.shader.is_some()
                    || ex.shimmer.is_some()
                    || ex.wallpaper.is_some()
                    || ex.spaced.is_some()
            })
    }

    #[cfg(test)]
    #[inline(always)]
    pub(super) fn is_plain_static(&self) -> bool {
        self.extra.is_none()
            && self.shadow.is_none()
            && self.gradient.is_none()
            && self.mixing.is_none()
            && self.blur == 0.0
            && !self.is_attached
            && !self.guarded
            && !self.bends_below
            && !self.bends_bottom
            && !self.one_sided
            && self.loading_chart.is_none()
            && self.checkmark.is_none()
            && self.missing == 0
            && !self.loses_particles
            && self.plain_shadow == 0.0
    }

    #[inline(always)]
    pub(super) fn is_hint_static(&self) -> bool {
        self.extra.as_deref().is_none_or(ExtraEffects::is_only_sides)
            && self.shadow.is_none()
            && self.mixing.is_none()
            && self.blur == 0.0
            && !self.is_attached
            && !self.guarded
            && !self.bends_below
            && !self.bends_bottom
            && !self.one_sided
            && self.loading_chart.is_none()
            && self.checkmark.is_none()
            && self.missing == 0
            && !self.loses_particles
            && self.plain_shadow == 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_skips_null_and_default_effect_values_but_keeps_motion_keys() {
        for motion in [key::ANIMATION, key::COLOR_ANIMATION, key::KEYFRAMES, key::MATCHED_GEOMETRY] {
            assert!(Effects::triggers(Kind::VStack, motion, Value::Null, Input::Null));
        }
        assert!(!Effects::triggers(Kind::Image, key::CONTENT_MODE, Value::Int(1), Input::Text("fill")));
        assert!(Effects::triggers(Kind::Image, key::CONTENT_MODE, Value::Int(1), Input::Text("original")));
        assert!(!Effects::triggers(Kind::Rect, key::SHADOW, Value::Double(0.0), Input::Double(0.0)));
        assert!(Effects::triggers(Kind::Rect, key::SHADOW, Value::Double(4.0), Input::Double(4.0)));
        assert!(!Effects::triggers(Kind::Rect, key::BLUR, Value::Double(0.0), Input::Double(0.0)));
        assert!(Effects::triggers(Kind::Rect, key::BLUR, Value::Double(2.0), Input::Double(2.0)));
        assert!(!Effects::triggers(Kind::Rect, key::GRADIENT, Value::Null, Input::Null));
        assert!(!Effects::triggers(Kind::Scroll, key::ANCHOR, Value::Int(1), Input::Text("bottom")));
        assert!(Effects::triggers(Kind::Rect, key::ANCHOR, Value::Int(1), Input::Text("bottom")));
        assert!(Effects::triggers(Kind::Scroll, key::BENDS_BOTTOM, Value::Bool(true), Input::Bool(true)));
        assert!(!Effects::triggers(Kind::Scroll, key::BENDS_BOTTOM, Value::Bool(false), Input::Bool(false)));
        assert!(!Effects::triggers(Kind::HScroll, key::BENDS_BOTTOM, Value::Bool(true), Input::Bool(true)));
        assert!(!Effects::triggers(Kind::Rect, key::BACKFACE, Value::Null, Input::Null));
        assert!(!Effects::triggers(Kind::Rect, key::BACKFACE, Value::Bool(true), Input::Bool(true)));
        assert!(Effects::triggers(Kind::Rect, key::BACKFACE, Value::Bool(false), Input::Bool(false)));
    }

    fn tinted_backdrop(material: Option<&str>, path: bool) -> Effects {
        use crate::session::Input;
        let constants = crate::binary::Constants::default();
        let mut arena = crate::values::Arena::default();
        let filter = match material {
            Some(name) => ("material", Input::Text(name)),
            None => ("blur", Input::Double(12.)),
        };
        let backdrop = Input::Record(&[filter, ("tint", Input::Text("#E7458099"))])
            .value(&constants, &mut arena).unwrap();
        let outline = Input::Text("M0 0L4 0L4 4Z").value(&constants, &mut arena).unwrap();
        let props = [
            EvaluatedProperty { key: key::BACKDROP, value: backdrop, action: None, binding: None },
            EvaluatedProperty { key: key::PATH_DATA, value: outline, action: None, binding: None },
        ];
        let values = Values { constants: &constants, arena: &arena };
        Effects::read(values, &mut Theme::standard(false), Kind::Rect, &props[..if path { 2 } else { 1 }], &MotionLimits::TRUSTED).unwrap().unwrap()
    }

    #[test]
    fn a_tinted_plain_blur_keeps_its_filter_and_panel_fallback() {
        let plain = tinted_backdrop(None, false);
        assert_eq!(plain.backdrop().unwrap().blur, 12.);
        assert_eq!(plain.glass().unwrap().tint, Some([231. / 255., 69. / 255., 128. / 255., 0.6]));
    }

    #[test]
    fn an_unknown_tinted_material_uses_the_glass_panel() {
        let panel = tinted_backdrop(Some("other"), false);
        assert!(panel.backdrop().is_none());
        assert_eq!(panel.glass().unwrap().tint, Some([231. / 255., 69. / 255., 128. / 255., 0.6]));
    }

    #[test]
    fn a_tinted_menu_keeps_its_material_on_a_box_and_its_tint_on_a_path() {
        let menu = tinted_backdrop(Some("menu"), false);
        assert!(menu.glass().is_none());
        assert!(menu.backdrop().unwrap().plate().is_some());
        let path = tinted_backdrop(Some("menu"), true);
        assert_eq!(path.glass().unwrap().tint, Some(menu.backdrop().unwrap().tint));
        assert!(path.backdrop().is_none());
    }

    fn glass_with(option: &str, given: f64) -> crate::display::GlassStyle {
        use crate::session::Input;
        let constants = crate::binary::Constants::default();
        let mut arena = crate::values::Arena::default();
        let record = Input::Record(&[("material", Input::Text("glass")), (option, Input::Double(given))])
            .value(&constants, &mut arena).unwrap();
        let props = [EvaluatedProperty { key: key::BACKDROP, value: record, action: None, binding: None }];
        let values = Values { constants: &constants, arena: &arena };
        Effects::read(values, &mut Theme::standard(false), Kind::Rect, &props, &MotionLimits::TRUSTED)
            .unwrap().unwrap().glass().unwrap()
    }

    fn assert_limited(option: &str, limit: f64, read: fn(crate::display::GlassStyle) -> Option<f64>) {
        assert_eq!(read(glass_with("other", 0.5)), None, "{option}");
        for (given, taken) in [
            (0.5, Some(0.5)),
            (-3., Some(0.)),
            (limit + 3., Some(limit)),
            (f64::INFINITY, Some(limit)),
            (f64::NAN, None),
        ] {
            assert_eq!(read(glass_with(option, given)), taken, "{option} {given}");
        }
    }

    #[test]
    fn glass_reads_an_outline_blur_up_to_64() {
        assert_limited("outlineBlur", 64., |style| style.outline_blur);
    }

    #[test]
    fn glass_reads_a_lens_depth_up_to_256() {
        assert_limited("lensDepth", 256., |style| style.lens_depth);
    }

    #[test]
    fn glass_reads_an_elevation_up_to_one() {
        assert_limited("elevation", 1., |style| style.elevation);
    }

    #[test]
    fn glass_reads_a_flatten_share_up_to_one() {
        assert_limited("flatten", 1., |style| style.flatten);
    }

    #[test]
    fn glass_reads_a_clarity_share_up_to_one() {
        assert_limited("clarity", 1., |style| style.clarity);
    }

    #[test]
    fn a_shared_glass_takes_the_largest_option_of_its_members() {
        let quiet = glass_with("other", 0.);
        let low = crate::display::GlassStyle { elevation: Some(0.2), flatten: Some(0.), ..quiet };
        let high = crate::display::GlassStyle { elevation: Some(0.7), clarity: Some(0.4), ..quiet };
        let shared = low.shared(high);
        assert_eq!(
            (shared.outline_blur, shared.lens_depth, shared.elevation, shared.flatten, shared.clarity),
            (None, None, Some(0.7), Some(0.), Some(0.4))
        );
        assert_ne!(quiet.optics(), low.optics());
    }

    #[test]
    fn letters_body_does_not_create_a_rigid_body() {
        let constants = crate::binary::Constants::default();
        let mut arena = crate::values::Arena::default();
        let letters_record = crate::session::Input::Record(&[("letters", crate::session::Input::Bool(true))])
            .value(&constants, &mut arena)
            .unwrap();
        let dynamic_record = crate::session::Input::Record(&[("type", crate::session::Input::Text("dynamic"))])
            .value(&constants, &mut arena)
            .unwrap();
        let values = Values {
            constants: &constants,
            arena: &arena,
        };
        let mut theme = Theme::standard(false);
        let letters_props = [EvaluatedProperty {
            key: key::BODY,
            value: letters_record,
            action: None,
            binding: None,
        }];
        let dynamic_props = [EvaluatedProperty {
            key: key::BODY,
            value: dynamic_record,
            action: None,
            binding: None,
        }];
        assert!(
            Effects::read(values, &mut theme, Kind::Text, &letters_props, &MotionLimits::TRUSTED)
                .unwrap()
                .is_none()
        );
        let rigid = Effects::read(values, &mut theme, Kind::Text, &dynamic_props, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        assert!(rigid.body().is_some());
    }

    #[test]
    fn effects_and_keyframes_stay_compact() {
        assert!(size_of::<Effects>() <= 384, "Effects grew to {}", size_of::<Effects>());
        assert!(size_of::<Keyframes>() <= 256, "Keyframes grew to {}", size_of::<Keyframes>());
        let mut fx = Effects::default();
        assert!(fx.is_empty());
        assert!(fx.only_motions());
        fx.motions = Some(Motions::default());
        assert!(!fx.is_empty());
        assert!(fx.only_motions());
        fx.extra_mut().tilt = None;
        fx.stand_alone();
        assert!(fx.extra.is_none());
        assert!(fx.only_motions());
    }
}
