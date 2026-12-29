use crate::numbers::{Number, Numbers};
use crate::scene::{Colors, Element, Inputs, Rim, Scene, Tint};
use crate::{Rect, Rgba, Size, swift_max, swift_min};
use std::borrow::Cow;
use std::f64::consts::{FRAC_PI_2, PI};

const BASE: [(Number, f64); 39] = [
    (Number::BleedDistance0, 1.0),
    (Number::BleedDistance1, 0.0),
    (Number::BlurDistance1, -1.0),
    (Number::BlurDistance2, 0.0),
    (Number::BlurDistance3, 0.0),
    (Number::BlurOpacity2, 0.5),
    (Number::BlurOpacity3, 1.0),
    (Number::BlurRadius, 5.0),
    (Number::BlurFillBlurRadius, 8.0),
    (Number::BlurFillNormalOpacity, 0.5),
    (Number::ClampPreserveHue, 0.0),
    (Number::FaceOpacity, 1.0),
    (Number::KeyFillHighlightAngle, FRAC_PI_2),
    (Number::KeyFillHighlightEffectOffset, -0.5),
    (Number::KeyFillHighlightHeight, 0.5),
    (Number::KeyFillHighlightAmount, 0.4),
    (Number::KeyFillHighlightColorBias, -0.25),
    (Number::MaxHeadroom, 9999.0),
    (Number::RefractionDistance0, -1.0),
    (Number::RefractionDistance1, 0.0),
    (Number::RefractionOpacity, 0.6),
    (Number::RingShadowBlurRadius, 5.0),
    (Number::RingShadowMask, 1.0),
    (Number::RingShadowOffset, 8.0),
    (Number::RingShadowOpacity, 0.06),
    (Number::RingShadowStrokeWidth, 4.0),
    (Number::SdrGradientDistance0, 0.0),
    (Number::SdrGradientDistance1, 0.0),
    (Number::SdrHoldingToneEnabled, 0.0),
    (Number::SdrHoldingToneWhite, 1.0),
    (Number::SdrShadowOpacity, 0.0),
    (Number::ShadowAmount, 0.0),
    (Number::ShadowBlurRadius, 0.0),
    (Number::ShadowColorMatrixBlack, 0.0),
    (Number::ShadowColorMatrixSaturation, 1.0),
    (Number::ShadowColorMatrixWhite, 1.0),
    (Number::ShadowDistanceOffset, 0.0),
    (Number::ShadowHeight, 0.0),
    (Number::ShadowVibrancyContribution, 0.0),
];

const BASE_NUMBERS: Numbers = {
    let mut numbers = Numbers::EMPTY;
    let mut i = 0;
    while i < BASE.len() {
        numbers.put(BASE[i].0, BASE[i].1);
        i += 1;
    }
    numbers
};

const CLEARED: [Number; 16] = [
    Number::BleedAmount,
    Number::BleedHeight,
    Number::BleedBlurRadius,
    Number::BleedOpacity,
    Number::BlurFillBlurRadius,
    Number::BlurFillLightenOpacity,
    Number::BlurFillDarkenOpacity,
    Number::BlurFillNormalOpacity,
    Number::RefractionOpacity,
    Number::RingShadowBlurRadius,
    Number::RingShadowMask,
    Number::RingShadowOffset,
    Number::RingShadowOpacity,
    Number::RingShadowStrokeWidth,
    Number::ShadowOpacity,
    Number::ShadowRadius,
];

const DIMMED: [Number; 10] = [
    Number::BleedBlurRadius,
    Number::BleedOpacity,
    Number::BlurDistance0,
    Number::BlurDistance1,
    Number::OuterRefractionAmount,
    Number::OuterRefractionHeight,
    Number::RefractionOpacity,
    Number::RingShadowOpacity,
    Number::ShadowOpacity,
    Number::ShadowRadius,
];

fn clamp01(x: f64) -> f64 {
    swift_min(1.0, swift_max(0.0, x))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Regular,
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub dark: bool,
    pub style: Style,
    pub key_window: bool,
    pub subdued: bool,
    pub interacting: bool,
    pub tint: Option<Tint>,
    pub smoothness: f64,
    pub elevation: Option<f64>,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            dark: false,
            style: Style::Regular,
            key_window: true,
            subdued: false,
            interacting: false,
            tint: None,
            smoothness: 8.0,
            elevation: None,
        }
    }
}

impl Recipe {
    pub fn rim_spread(m: f64) -> f64 {
        (80.0 + 10.0 * clamp01((m - 96.0) / 96.0)) * PI / 180.0
    }

    pub fn edge_highlight(scale: f64) -> f64 {
        (if scale > 2.0 { 1.6 } else { 1.0 }) / scale
    }

    pub fn backdrop_scale(interior_blur: f64, dark: bool, clear: bool, scale: f64) -> f64 {
        let q = if dark { 0.9661 } else { 0.9181 };
        if clear || interior_blur < 2.0 * q {
            0.5
        } else if interior_blur >= 4.0 * q {
            0.25
        } else if scale >= 3.0 && interior_blur >= 3.0 * q {
            1.0 / 3.0
        } else {
            0.5
        }
    }

    pub fn system_blue_tint(dark: bool, alpha: f64) -> Tint {
        let (matrix, fill_offset) = if dark {
            (
                [
                    0.0434, 0.146, 0.0147, 0.0, -0.0306, 0.0142, 0.0477, 0.0048, 0.0, 0.5586,
                    -0.008, -0.0268, -0.0027, 0.0, 1.0056, 0.0, 0.0, 0.0, alpha, 0.0,
                ],
                0.0,
            )
        } else if alpha < 1.0 {
            (
                [
                    0.0, 0.0, 0.0, 0.0, 0.0, 0.0548, 0.1845, 0.0186, 0.0, 0.3107, 0.085, 0.2861,
                    0.0289, 0.0, 0.6, 0.0, 0.0, 0.0, alpha, 0.0,
                ],
                -0.5,
            )
        } else {
            (
                [
                    0.0, 0.0, 0.0, 0.0, 0.0, 0.0524, 0.1761, 0.0178, 0.0, 0.2871, 0.085, 0.2861,
                    0.0289, 0.0, 0.6, 0.0, 0.0, 0.0, 1.0, 0.0,
                ],
                -0.5,
            )
        };
        Tint {
            fill_offset,
            ..Tint::new(matrix)
        }
    }

    pub fn inputs(&self, m: f64, scale: f64) -> Inputs {
        let mut n = BASE_NUMBERS;
        let mut colors = Colors::default();
        colors.set("ShadowColorMatrixFillColor", Rgba::new(0.0, 0.0, 0.0, 0.3));
        let t = clamp01((m - 64.0) / 96.0);
        n.set(Number::BleedAmount, 0.35 * m);
        n.set(Number::BleedHeight, 0.35 * m);
        n.set(Number::BlurDistance0, -m / 2.0);
        n.set(Number::BlurOpacity0, 0.8 * t);
        n.set(Number::BlurOpacity1, 0.4 * t);
        n.set(Number::InnerRefractionAmount, -swift_min(60.0, m / 2.0));
        n.set(Number::InnerRefractionHeight, swift_min(20.0, m / 4.0));
        n.set(Number::OuterRefractionAmount, swift_max(16.0, m / 4.0));
        n.set(Number::OuterRefractionHeight, swift_max(16.0, m / 5.0));
        let lift = self.elevation.map_or(t, clamp01);
        n.set(Number::ShadowRadius, 4.0 + 20.0 * lift);
        if self.dark {
            n.set(Number::BleedColorMatrixBlack, 0.125);
            n.set(Number::BleedColorMatrixSaturation, 1.0);
            n.set(Number::BleedColorMatrixWhite, 0.5);
            n.set(Number::BleedDarkenBlend, 0.0);
            n.set(Number::BleedOpacity, 0.8 * t);
            n.set(Number::BlurFillDarkenOpacity, 0.9);
            n.set(Number::BlurFillLightenOpacity, 0.0);
            n.set(Number::Clamp, 1.30831);
            n.set(Number::FaceColorMatrixBlack, 0.125);
            n.set(Number::FaceColorMatrixSaturation, 1.3);
            n.set(Number::FaceColorMatrixWhite, 1.125);
            let max_luma = swift_max(0.35, 0.6 - 0.6 * t);
            n.set(Number::FaceColorMatrixMaxLuma, max_luma);
            n.set(Number::FaceColorMatrixMaxLumaSdr, max_luma);
            colors.set("FaceColorMatrixFillColor", Rgba::new(0.0, 0.0, 0.0, 0.0));
            n.set(Number::KeyFillHighlightSpread, 1.309);
            n.set(Number::KeyFillHighlightSpreadSdr, 1.309);
            n.set(Number::ShadowOpacity, 0.04 + 0.56 * lift);
        } else {
            n.set(Number::BleedColorMatrixBlack, 0.9);
            n.set(Number::BleedColorMatrixSaturation, 1.2);
            n.set(Number::BleedColorMatrixWhite, 1.0);
            n.set(Number::BleedDarkenBlend, 1.0);
            n.set(Number::BleedOpacity, 0.5 * t);
            n.set(Number::BlurFillDarkenOpacity, 0.0);
            n.set(Number::BlurFillLightenOpacity, 0.9);
            n.set(Number::Clamp, 1.06961);
            n.set(Number::FaceColorMatrixBlack, 0.4);
            n.set(Number::FaceColorMatrixSaturation, 1.2);
            n.set(Number::FaceColorMatrixWhite, 1.03);
            n.set(Number::FaceColorMatrixMaxLuma, 1.0);
            n.set(Number::FaceColorMatrixMaxLumaSdr, 0.94);
            colors.set("FaceColorMatrixFillColor", Rgba::new(1.0, 1.0, 1.0, 0.2));
            n.set(Number::KeyFillHighlightSpread, 1.67552);
            n.set(Number::KeyFillHighlightSpreadSdr, 1.85005);
            n.set(Number::ShadowOpacity, 0.04 + 0.36 * lift);
        }
        let bleed_blur = if n.get(Number::BleedOpacity).unwrap_or(0.0) > 0.0 {
            swift_min(160.0, 0.35 * m)
        } else {
            0.0
        };
        n.set(Number::BleedBlurRadius, bleed_blur);

        if self.style == Style::Clear {
            for number in CLEARED {
                n.set(number, 0.0);
            }
            n.set(Number::BleedColorMatrixBlack, 0.75);
            n.set(Number::BleedColorMatrixSaturation, 1.2);
            n.set(Number::BleedColorMatrixWhite, 1.0);
            n.set(Number::BleedDarkenBlend, 1.0);
            n.set(Number::BlurOpacity0, 1.0);
            n.set(Number::BlurOpacity1, 0.5);
            n.set(Number::BlurRadius, 0.75);
            n.set(Number::Clamp, 1.19175);
            n.set(Number::FaceColorMatrixBlack, 0.125);
            n.set(Number::FaceColorMatrixSaturation, 1.06);
            n.set(Number::FaceColorMatrixWhite, 1.08);
            n.set(Number::FaceColorMatrixMaxLuma, 1.0);
            n.set(Number::FaceColorMatrixMaxLumaSdr, 1.0);
            colors.set("FaceColorMatrixFillColor", Rgba::new(1.0, 1.0, 1.0, 0.0));
            n.set(Number::KeyFillHighlightSpread, 1.309);
            n.set(Number::KeyFillHighlightSpreadSdr, 1.309);
            n.set(Number::InnerRefractionAmount, -swift_min(60.0, 0.65 * m));
            n.set(Number::InnerRefractionHeight, swift_min(20.0, 0.36 * m));
            n.set(Number::OuterRefractionAmount, m / 5.0);
            n.set(Number::OuterRefractionHeight, m / 8.0);
            n.set(Number::ShadowAmount, swift_min(75.0, 0.625 * m));
            n.set(Number::ShadowHeight, 0.4 * m);
            n.set(Number::ShadowColorMatrixSaturation, 1.2);
            colors.set("ShadowColorMatrixFillColor", Rgba::new(0.0, 0.0, 0.0, 0.1));
        }
        if !self.key_window || self.subdued {
            for number in DIMMED {
                n.set(number, 0.0);
            }
            n.set(Number::SdrGradientDistance0, 1.0);
            n.set(Number::SdrGradientDistance1, 1.0);
            if self.style == Style::Clear {
                n.set(Number::BlurOpacity1, 1.0);
                n.set(Number::BlurOpacity2, 1.0);
                n.set(Number::BlurRadius, 5.0 + 5.0 * clamp01((m - 48.0) / 72.0));
                n.set(Number::Clamp, 1.0);
                n.set(
                    Number::FaceColorMatrixBlack,
                    if self.dark { 0.05 } else { 0.2 },
                );
                n.set(Number::FaceColorMatrixSaturation, 1.0);
                n.set(
                    Number::FaceColorMatrixWhite,
                    if self.dark { 0.8 } else { 0.95 },
                );
                let alpha = if self.dark { 0.05 } else { 0.1 };
                colors.set("FaceColorMatrixFillColor", Rgba::new(1.0, 1.0, 1.0, alpha));
            } else {
                n.set(Number::BlurOpacity0, 0.4 + 0.4 * t);
                n.set(Number::BlurOpacity1, 0.4 + 0.4 * t);
                n.set(Number::BlurOpacity2, 1.0);
                n.set(Number::KeyFillHighlightAmount, 0.5);
                n.set(Number::KeyFillHighlightColorBias, -0.1875);
                n.set(Number::KeyFillHighlightSpread, 2.0944);
                n.set(Number::KeyFillHighlightSpreadSdr, 2.0944);
                if self.dark {
                    n.set(Number::FaceColorMatrixBlack, 0.08);
                } else {
                    n.set(Number::FaceColorMatrixWhite, 0.96);
                    n.set(Number::Clamp, 1.0);
                }
            }
        }
        let edge = Self::edge_highlight(scale);
        n.set(Number::KeyFillHighlightHeight, edge);
        n.set(Number::KeyFillHighlightEffectOffset, -edge);
        if scale > 2.0 {
            let bias = n.get(Number::KeyFillHighlightColorBias).unwrap_or(0.0);
            n.set(Number::KeyFillHighlightColorBias, bias * 1.2);
        }
        Inputs {
            numbers: n,
            colors,
            shadow_offset: Some(crate::Point::new(0.0, 8.0)),
        }
    }

    pub fn scene(
        &self,
        name: impl Into<Cow<'static, str>>,
        canvas: Size,
        scale: f64,
        frames: &[(Rect, f64)],
        layer_scale: f64,
    ) -> Scene {
        self.scene_with(
            name,
            canvas,
            scale,
            frames,
            layer_scale,
            Vec::with_capacity(frames.len()),
        )
    }

    pub fn scene_with(
        &self,
        name: impl Into<Cow<'static, str>>,
        canvas: Size,
        scale: f64,
        frames: &[(Rect, f64)],
        layer_scale: f64,
        mut elements: Vec<Element>,
    ) -> Scene {
        let sizes = frames.iter().map(|(frame, _)| Size::new(frame.width, frame.height));
        let (mut scene, ovalization) = self.prepare(scale, layer_scale, sizes);
        elements.clear();
        elements.extend(frames.iter().map(|&(frame, radius)| Element {
            gradient_ovalization: ovalization,
            ..Element::new(frame, radius)
        }));
        scene.name = name.into();
        scene.canvas = canvas;
        scene.elements = elements;
        scene
    }

    pub fn fill_offset(value: f64, scale: f64) -> f64 {
        if value < 0.0 { -Self::edge_highlight(scale) } else { value }
    }

    pub fn prepare(
        &self,
        scale: f64,
        layer_scale: f64,
        sizes: impl Iterator<Item = Size>,
    ) -> (Scene, f64) {
        let smallest = sizes
            .map(|size| swift_min(size.width, size.height))
            .reduce(|low, v| if v < low { v } else { low });
        let m = smallest.unwrap_or(100.0 * layer_scale) / layer_scale;
        let i = self.inputs(m, scale);
        let clear = self.style == Style::Clear;
        let flat = clear || !self.key_window || self.subdued;
        let ovalization = if flat || m <= 64.0 { 0.0 } else { 0.5 };
        let margin = if self.subdued && self.style == Style::Regular {
            16.0
        } else if flat {
            Self::edge_highlight(scale)
        } else if i.num(Number::BleedOpacity) > 0.0 {
            i.num(Number::BleedAmount)
        } else {
            swift_max(16.0, m / 4.0)
        };
        let mut rim = Rim {
            key_spread: Self::rim_spread(m),
            ..Rim::default()
        };
        rim.fill_spread = rim.key_spread;
        if clear {
            rim.matrix = [
                1.3192, -0.0478, -0.0047, 0.0, 0.2, -0.0142, 1.286, -0.0048, 0.0, 0.2, -0.0142,
                -0.0476, 1.329, 0.0, 0.2, 0.0, 0.0, 0.0, 1.0, 0.0,
            ];
        }
        if !self.key_window || self.subdued {
            rim.opacity = 0.0;
        }
        let bias = if self.dark { 0.9375 } else { -0.25 };
        let alpha = if self.interacting { 0.1 } else { 0.0 };
        let fill = Tint {
            clamp: 0.0,
            alphas: [1.0, 1.0, 1.0],
            fill_offset: 0.0,
            ..Tint::new([
                0.3125, 0.0, 0.0, 0.0, bias, 0.0, 0.3125, 0.0, 0.0, bias, 0.0, 0.0, 0.3125, 0.0,
                bias, 0.0, 0.0, 0.0, alpha, 0.0,
            ])
        };
        let backdrop_scale = Self::backdrop_scale(
            i.num(Number::BlurOpacity0) * i.num(Number::BlurRadius),
            self.dark,
            clear,
            scale,
        );
        let mut s = Scene {
            scale,
            backdrop_scale,
            smoothness: self.smoothness,
            rim: Some(rim),
            tint: self.tint.clone(),
            ..Scene::new("", margin, Vec::new(), i)
        };
        if let Some(tint) = s.tint.as_mut() {
            tint.fill_offset = Self::fill_offset(tint.fill_offset, scale);
        }
        s.content_fill = self.interacting.then_some(fill);
        s.margin_width = swift_max(s.margin_width, s.shadow_reach());
        (s, ovalization)
    }
}
