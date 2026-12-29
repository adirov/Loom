use crate::numbers::{Number, Numbers};
use crate::{Point, Rect, Rgba, Size, swift_max, swift_min};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Colors {
    pub shadow: Option<Rgba>,
    pub face: Option<Rgba>,
    pub bleed: Option<Rgba>,
}

impl Colors {
    pub fn get(&self, name: &str) -> Option<Rgba> {
        match name {
            "ShadowColorMatrixFillColor" => self.shadow,
            "FaceColorMatrixFillColor" => self.face,
            "BleedColorMatrixFillColor" => self.bleed,
            _ => None,
        }
    }

    pub fn set(&mut self, name: &str, color: Rgba) {
        match name {
            "ShadowColorMatrixFillColor" => self.shadow = Some(color),
            "FaceColorMatrixFillColor" => self.face = Some(color),
            "BleedColorMatrixFillColor" => self.bleed = Some(color),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    pub numbers: Numbers,
    pub colors: Colors,
    pub shadow_offset: Option<Point>,
}

impl Inputs {
    pub fn num(&self, number: Number) -> f64 {
        if let Some(value) = self.numbers.get(number) {
            return value;
        }
        if number == Number::KeyFillHighlightSpreadSdr {
            return self.num(Number::KeyFillHighlightSpread);
        }
        number.server_default()
    }

    pub fn num_named(&self, name: &str) -> f64 {
        Number::from_name(name).map_or(0.0, |number| self.num(number))
    }

    pub fn color(&self, name: &str) -> Option<Rgba> {
        self.colors.get(name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub frame: Rect,
    pub corner_radius: f64,
    pub continuous: bool,
    pub gradient_ovalization: f64,
    pub stretch: Size,
}

impl Element {
    pub fn new(frame: Rect, corner_radius: f64) -> Self {
        Self {
            frame,
            corner_radius,
            continuous: true,
            gradient_ovalization: 0.5,
            stretch: Size::ONE,
        }
    }

    pub fn is_stretched(&self) -> bool {
        self.stretch.width > 0.0 && self.stretch.height > 0.0 && self.stretch != Size::ONE
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rim {
    pub key_angle: f64,
    pub fill_angle: f64,
    pub key_spread: f64,
    pub fill_spread: f64,
    pub key_height: f64,
    pub fill_height: f64,
    pub key_amount: f64,
    pub fill_amount: f64,
    pub curvature: f64,
    pub diffuse_amount_scale: f64,
    pub diffuse_height_scale: f64,
    pub diffuse_spread_scale: f64,
    pub key_color: Rgba,
    pub fill_color: Rgba,
    pub opacity: f64,
    pub matrix: [f64; 20],
    pub clamp: f64,
}

impl Default for Rim {
    fn default() -> Self {
        Self {
            key_angle: 0.0,
            fill_angle: std::f64::consts::PI,
            key_spread: 1.4944381720201447,
            fill_spread: 1.4944381720201447,
            key_height: 1.0,
            fill_height: 1.0,
            key_amount: 0.5,
            fill_amount: 0.5,
            curvature: 0.75,
            diffuse_amount_scale: 0.15,
            diffuse_height_scale: 8.0,
            diffuse_spread_scale: 0.65,
            key_color: Rgba::new(1.0, 1.0, 1.0, 1.0),
            fill_color: Rgba::new(1.0, 1.0, 1.0, 1.0),
            opacity: 1.0,
            matrix: [
                1.1202, -0.1894, -0.019, 0.0, 0.1471, -0.0563, 0.9871, -0.0191, 0.0, 0.1471,
                -0.0563, -0.1893, 1.1574, 0.0, 0.1471, 0.0, 0.0, 0.0, 1.0, 0.0,
            ],
            clamp: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tint {
    pub matrix: [f64; 20],
    pub clamp: f64,
    pub distances: [f64; 3],
    pub alphas: [f64; 3],
    pub fill_offset: f64,
    pub bezier: [f64; 4],
}

impl Tint {
    pub fn new(matrix: [f64; 20]) -> Self {
        Self {
            matrix,
            clamp: 1.2,
            distances: [-1.0, 0.0, 10.0],
            alphas: [1.0, 1.0, 0.0],
            fill_offset: -0.5,
            bezier: [0.60938, 0.00663, 0.47124, 0.99115],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Foreground {
    pub refraction_amount: f64,
    pub refraction_height: f64,
    pub refraction_offset: f64,
    pub refraction_angle: f64,
    pub aberration_amount: f64,
    pub aberration_height: f64,
    pub aberration_offset: f64,
    pub aberration_angle: f64,
    pub edge_start: f64,
    pub edge_end: f64,
    pub edge_opacity_start: f64,
    pub edge_opacity_end: f64,
}

impl Default for Foreground {
    fn default() -> Self {
        Self {
            refraction_amount: -150.0,
            refraction_height: 100.0,
            refraction_offset: -10.0,
            refraction_angle: 0.0,
            aberration_amount: -15.0,
            aberration_height: 20.0,
            aberration_offset: 0.0,
            aberration_angle: 0.0,
            edge_start: -4.5,
            edge_end: -3.0,
            edge_opacity_start: 0.0,
            edge_opacity_end: 1.0,
        }
    }
}

impl Foreground {
    pub fn content_lensing() -> Self {
        Self {
            refraction_amount: -16.0,
            refraction_height: 16.0,
            refraction_offset: -3.3,
            refraction_angle: 0.0,
            aberration_amount: -5.0,
            aberration_height: 6.6,
            aberration_offset: 0.0,
            aberration_angle: std::f64::consts::FRAC_PI_2,
            edge_start: 0.0,
            edge_end: 0.0,
            edge_opacity_start: 0.0,
            edge_opacity_end: 1.0,
        }
    }

    pub fn content_displacement(depth: f64) -> Self {
        Self {
            refraction_amount: -depth,
            refraction_height: swift_max(depth, 0.001),
            refraction_offset: 0.0,
            aberration_amount: 0.0,
            ..Self::content_lensing()
        }
    }

    pub fn none() -> Self {
        Self {
            refraction_amount: 0.0,
            aberration_amount: 0.0,
            edge_start: 0.0,
            edge_end: 0.0,
            edge_opacity_start: 0.0,
            edge_opacity_end: 0.0,
            ..Self::default()
        }
    }

    pub fn content_offscreen(glass_pixels: Rect) -> [i64; 4] {
        let x0 = glass_pixels.x.floor() as i64 - 23;
        let y0 = glass_pixels.y.floor() as i64 - 23;
        let w = glass_pixels.width.ceil() as i64 + 46;
        let h = glass_pixels.height.ceil() as i64 + 46;
        [x0, y0, (w + 63) / 64 * 64, (h + 63) / 64 * 64]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snap {
    None,
    Nearest,
    Down(f64),
}

impl Snap {
    pub fn parse(text: &str) -> Self {
        match text {
            "none" => Snap::None,
            "nearest" => Snap::Nearest,
            _ => Snap::Down(
                text.strip_prefix("down")
                    .and_then(|rest| rest.parse().ok())
                    .unwrap_or(1.0),
            ),
        }
    }

    pub(crate) fn low(self, v: f64) -> f64 {
        match self {
            Snap::None => v,
            Snap::Nearest => v.round(),
            Snap::Down(align) => (v / align).floor() * align,
        }
    }

    pub(crate) fn high(self, v: f64) -> f64 {
        match self {
            Snap::Nearest => v.round(),
            Snap::None | Snap::Down(_) => v.ceil(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFormat {
    Auto,
    Eight,
    Half,
}

impl CaptureFormat {
    pub fn parse(text: &str) -> Self {
        match text {
            "8" => CaptureFormat::Eight,
            "16f" => CaptureFormat::Half,
            _ => CaptureFormat::Auto,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub capture_snap: Snap,
    pub pyramid_apron_k: f64,
    pub pyramid_edge_mode: i64,
    pub pyramid_reach: f64,
    pub pyramid_extra_outset: f64,
    pub pyramid_covers_stretch: bool,
    pub pyramid_y_up: bool,
    pub pyramid_capture_format: CaptureFormat,
    pub pyramid_no_base_mip: i64,
    pub pyramid_lossy: bool,
    pub capture_lossy: bool,
    pub compression_rule: bool,
    pub draw_rim: bool,
    pub draw_glass: bool,
    pub headroom: f64,
    pub target_gamma: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            capture_snap: Snap::Down(1.0),
            pyramid_apron_k: 3.0f64.sqrt(),
            pyramid_edge_mode: 2,
            pyramid_reach: 2.0,
            pyramid_extra_outset: 0.0,
            pyramid_covers_stretch: false,
            pyramid_y_up: true,
            pyramid_capture_format: CaptureFormat::Auto,
            pyramid_no_base_mip: -1,
            pyramid_lossy: true,
            capture_lossy: false,
            compression_rule: true,
            draw_rim: true,
            draw_glass: true,
            headroom: 1.0,
            target_gamma: 2.2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeTransform {
    pub origin: Point,
    pub scale: Size,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub name: Cow<'static, str>,
    pub canvas: Size,
    pub scale: f64,
    pub backdrop_scale: f64,
    pub margin_width: f64,
    pub smoothness: f64,
    pub elements: Vec<Element>,
    pub inputs: Inputs,
    pub rim: Option<Rim>,
    pub tint: Option<Tint>,
    pub foreground: Option<Foreground>,
    pub content_fill: Option<Tint>,
    pub render_options: Options,
    pub shape_transform: Option<ShapeTransform>,
    pub origin_px: Point,
}

impl Scene {
    pub fn new(
        name: impl Into<Cow<'static, str>>,
        margin_width: f64,
        elements: Vec<Element>,
        inputs: Inputs,
    ) -> Self {
        Self {
            name: name.into(),
            canvas: Size::new(400.0, 300.0),
            scale: 2.0,
            backdrop_scale: 0.5,
            margin_width,
            smoothness: 8.0,
            elements,
            inputs,
            rim: Some(Rim::default()),
            tint: None,
            foreground: None,
            content_fill: None,
            render_options: Options::default(),
            shape_transform: None,
            origin_px: Point::default(),
        }
    }

    pub fn shadow_reach(&self) -> f64 {
        if self.inputs.num(Number::ShadowOpacity) <= 0.0 {
            return 0.0;
        }
        let offset = self
            .inputs
            .shadow_offset
            .map_or(0.0, |o| swift_max(o.x.abs(), o.y.abs()));
        2.0 * self.inputs.num(Number::ShadowRadius) + offset
    }

    pub fn flatten(&mut self, share: f64) {
        let black = 0.105;
        let targets = [
            (Number::FaceColorMatrixBlack, black),
            (Number::FaceColorMatrixWhite, black + 0.18),
            (Number::FaceColorMatrixSaturation, 1.0),
        ];
        let cleared = [
            Number::BlurOpacity0,
            Number::BlurOpacity1,
            Number::BlurFillNormalOpacity,
            Number::BlurFillDarkenOpacity,
            Number::BleedOpacity,
            Number::RefractionOpacity,
            Number::InnerRefractionAmount,
        ]
        .map(|number| (number, 0.0));
        for (number, target) in targets.into_iter().chain(cleared) {
            let from = self.inputs.num(number);
            self.inputs
                .numbers
                .set(number, from + (target - from) * share);
        }
        if let Some(rim) = &mut self.rim {
            rim.key_amount *= 1.0 - 0.55 * share;
            rim.fill_amount *= 1.0 - 0.55 * share;
        }
    }

    pub fn union_frame(&self) -> Rect {
        Self::union(self.elements.iter().map(|e| e.frame))
    }

    pub fn union(frames: impl Iterator<Item = Rect>) -> Rect {
        let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
        let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for frame in frames {
            x0 = swift_min(x0, frame.x);
            y0 = swift_min(y0, frame.y);
            x1 = swift_max(x1, frame.max_x());
            y1 = swift_max(y1, frame.max_y());
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn offset(&self, dx: f64, dy: f64, canvas: Size) -> Scene {
        let mut scene = self.clone();
        scene.canvas = canvas;
        for e in &mut scene.elements {
            e.frame = Rect::new(
                e.frame.x - dx,
                e.frame.y - dy,
                e.frame.width,
                e.frame.height,
            );
        }
        if let Some(transform) = &mut scene.shape_transform {
            transform.origin = Point::new(transform.origin.x - dx, transform.origin.y - dy);
        }
        scene
    }
}
