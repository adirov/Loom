use crate::color_matrix::Rows;
use crate::layout::*;
use crate::numbers::Number;
use crate::pyramid::Capture;
use crate::scene::{Element, Foreground, Inputs, Rim, Scene, Tint};
use crate::{Point, Rgba, half_round, swift_max, swift_min};

fn clamp01(x: f64) -> f64 {
    swift_min(1.0, swift_max(0.0, x))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub c: bool,
    pub r: bool,
    pub e: bool,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match (self.c, self.r, self.e) {
            (false, false, false) => "minimal",
            (true, false, false) => "c",
            (false, true, false) => "r",
            (false, false, true) => "e",
            (true, false, true) => "ce",
            (true, true, false) => "cr",
            (false, true, true) => "re",
            (true, true, true) => "all",
        }
    }
}

pub fn shadow_vibrancy_contribution(i: &Inputs) -> f64 {
    shadow_vibrancy(
        i.num(Number::ShadowOpacity),
        i.num(Number::ShadowVibrancyContribution),
    )
}

pub fn shadow_vibrancy(opacity: f64, contribution: f64) -> f64 {
    if opacity <= 0.0 { 0.0 } else { contribution }
}

pub fn blur_fill_opacities(i: &Inputs) -> (f64, f64, f64) {
    normalized_fill(
        i.num(Number::BlurFillLightenOpacity),
        i.num(Number::BlurFillDarkenOpacity),
        i.num(Number::BlurFillNormalOpacity),
    )
}

pub fn normalized_fill(lighten: f64, darken: f64, normal: f64) -> (f64, f64, f64) {
    let mut lighten = clamp01(lighten);
    let mut darken = clamp01(darken);
    let sum = lighten + darken;
    if sum > 1.0 {
        lighten /= sum;
        darken /= sum;
    }
    (lighten, darken, clamp01(normal))
}

fn blur_fill_enabled(i: &Inputs) -> bool {
    let (lighten, darken, normal) = blur_fill_opacities(i);
    lighten > 0.0 || darken > 0.0 || normal > 0.0
}

pub fn flags(i: &Inputs) -> Variant {
    let e = i.num(Number::BleedOpacity) != 0.0
        || i.num(Number::AberrationAmount) != 0.0
        || shadow_vibrancy_contribution(i) != 0.0;
    let ops = [
        i.num(Number::BlurOpacity0),
        i.num(Number::BlurOpacity1),
        i.num(Number::BlurOpacity2),
        i.num(Number::BlurOpacity3),
    ];
    let r = i.num(Number::InnerRefractionAmount) != 0.0
        || i.num(Number::OuterRefractionAmount) != 0.0
        || (i.num(Number::BlurRadius) != 0.0
            && !(ops[0] == ops[1] && ops[1] == ops[2] && ops[2] == ops[3]));
    let c = i.num(Number::RingShadowOpacity) != 0.0
        || blur_fill_enabled(i)
        || i.num(Number::KeyFillHighlightHeight) != 0.0;
    Variant { c, r, e }
}

pub fn hdr_factor(i: &Inputs, headroom: f64) -> f64 {
    hdr_scale(i.num(Number::MaxHeadroom), headroom)
}

pub fn hdr_scale(max: f64, headroom: f64) -> f64 {
    if max.is_nan() || max <= 1.0000001 {
        return 1.0;
    }
    let h = swift_min(headroom, max);
    (if h < 1.0 { 0.0 } else { h - 1.0 }) / (max - 1.0)
}

struct Sdf {
    arg: [f32; 4],
    arg2: [f32; 4],
}

fn sdf(e: &Element) -> Sdf {
    let hw = e.frame.width / 2.0;
    let hh = e.frame.height / 2.0;
    let r = swift_min(swift_max(0.01, e.corner_radius), swift_min(hw, hh));
    let rr = if e.continuous { -r } else { r };
    let sm = |h: f64| {
        if rr < 0.0 {
            clamp01((-1.528665 - h / rr) * -1.8915572)
        } else {
            1.0
        }
    };
    Sdf {
        arg: [hw as f32, hh as f32, 4.0, e.gradient_ovalization as f32],
        arg2: [sm(hw) as f32, sm(hh) as f32, r as f32, 0.0],
    }
}

pub fn sdf_args(e: &Element) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let s = sdf(e);
    (s.arg, [1.0, 0.0, 0.0, 1.0], s.arg2)
}

fn shadow_fill_alpha(i: &Inputs, hdr: f64) -> f64 {
    let a = i.color("ShadowColorMatrixFillColor").map_or(0.0, |c| c.a);
    let sdr = i.num(Number::SdrShadowOpacity);
    if sdr > 0.0 { a + sdr * (1.0 - hdr) } else { a }
}

struct Uniforms<'a>(&'a mut [f32; COUNT]);

impl Uniforms<'_> {
    fn set(&mut self, at: usize, value: f64) {
        self.0[at] = value as f32;
    }

    fn place(&mut self, rows: &Rows, at: usize) {
        for (r, row) in rows.0.iter().take(3).enumerate() {
            for c in 0..4 {
                self.set(at + r * 4 + c, row[if c < 3 { c } else { 4 }]);
            }
        }
    }
}

pub fn pack(scene: &Scene, capture: &Capture) -> [f32; COUNT] {
    let mut out = [0.0; COUNT];
    pack_into(scene, capture, &mut out);
    out
}

pub fn pack_into(scene: &Scene, capture: &Capture, out: &mut [f32; COUNT]) {
    pack_at(scene, capture, scene.origin_px, None, out);
}

pub fn pack_at(
    scene: &Scene,
    capture: &Capture,
    origin_px: Point,
    only: Option<&[usize]>,
    out: &mut [f32; COUNT],
) {
    let only = only.filter(|only| only.iter().all(|&i| i < scene.elements.len()));
    let element_count = only.map_or(scene.elements.len(), <[usize]>::len);
    let element = |i: usize| &scene.elements[only.map_or(i, |only| only[i])];
    let i = &scene.inputs;
    out.fill(0.0);
    let mut u = Uniforms(out);
    let s = capture.texels_per_point;
    let k = s * 1.6;
    let hdr = hdr_factor(i, scene.render_options.headroom);
    let n = |number: Number| i.num(number);

    u.set(DISPLACEMENT_MAT, s / capture.width as f64);
    u.set(DISPLACEMENT_MAT + 1, 0.0);
    u.set(DISPLACEMENT_MAT + 2, 0.0);
    u.set(DISPLACEMENT_MAT + 3, s / capture.height as f64);
    u.set(INNER_REFRACTION_AMOUNT, n(Number::InnerRefractionAmount));
    u.set(
        INNER_REFRACTION_INV_HEIGHT,
        1.0 / n(Number::InnerRefractionHeight),
    );
    u.set(OUTER_REFRACTION_AMOUNT, n(Number::OuterRefractionAmount));
    u.set(
        OUTER_REFRACTION_INV_HEIGHT,
        1.0 / n(Number::OuterRefractionHeight),
    );
    u.set(REFRACTION_THRESHOLD0, n(Number::RefractionDistance0));
    u.set(REFRACTION_THRESHOLD1, n(Number::RefractionDistance1));
    u.set(BLUR_RADIUS, n(Number::BlurRadius) * k);
    let bleed_blur = if n(Number::BleedOpacity) > 0.0 {
        0.5 * n(Number::BleedBlurRadius)
    } else {
        0.0
    };
    u.set(EDGE_BLEED_BLUR_RADIUS, bleed_blur * k);
    u.set(EDGE_BLEED_AMOUNT, n(Number::BleedAmount));
    u.set(EDGE_BLEED_INV_HEIGHT, 1.0 / n(Number::BleedHeight));
    u.set(SHADOW_AMOUNT, n(Number::ShadowAmount));
    u.set(SHADOW_INV_HEIGHT, 1.0 / n(Number::ShadowHeight));
    let offset = i.shadow_offset.unwrap_or(Point::new(0.0, 10.0));
    u.set(SHADOW_OFFSET, -offset.x);
    u.set(SHADOW_OFFSET + 1, -offset.y);
    let vibrancy = shadow_vibrancy_contribution(i);
    let shadow_blur = if n(Number::ShadowOpacity) * vibrancy > 0.0 {
        0.5 * n(Number::ShadowBlurRadius)
    } else {
        0.0
    };
    u.set(SHADOW_BLUR_RADIUS, shadow_blur * k);
    u.set(SHADOW_INV_RADIUS, 1.0 / n(Number::ShadowRadius));

    let matrix = |prefix: &str, white, black, saturation| {
        Rows::composite(n(white), n(black), n(saturation), i.color(prefix))
    };
    u.place(
        &matrix(
            "FaceColorMatrixFillColor",
            Number::FaceColorMatrixWhite,
            Number::FaceColorMatrixBlack,
            Number::FaceColorMatrixSaturation,
        ),
        FACE_CM0,
    );
    u.place(
        &matrix(
            "BleedColorMatrixFillColor",
            Number::BleedColorMatrixWhite,
            Number::BleedColorMatrixBlack,
            Number::BleedColorMatrixSaturation,
        ),
        BLEED_CM0,
    );
    let shade = shadow_fill_alpha(i, hdr);
    let shadow = Rgba {
        a: shade,
        ..i.color("ShadowColorMatrixFillColor").unwrap_or_default()
    };
    u.place(
        &Rows::composite(
            n(Number::ShadowColorMatrixWhite),
            n(Number::ShadowColorMatrixBlack),
            n(Number::ShadowColorMatrixSaturation),
            Some(shadow),
        ),
        SHADOW_CM0,
    );
    u.set(SHADOW_CONTRIBUTION, vibrancy);
    u.set(SHADOW_FACE_OPACITY, shade);
    u.set(BLUR_ALPHA0, n(Number::BlurOpacity0));
    u.set(
        BLUR_ALPHA0 + 1,
        n(Number::BlurOpacity0) - n(Number::BlurOpacity1),
    );
    u.set(
        BLUR_ALPHA0 + 2,
        n(Number::BlurOpacity1) - n(Number::BlurOpacity2),
    );
    u.set(
        BLUR_ALPHA0 + 3,
        n(Number::BlurOpacity2) - n(Number::BlurOpacity3),
    );
    u.set(BLUR_DIST0, n(Number::BlurDistance0));
    u.set(BLUR_DIST0 + 1, n(Number::BlurDistance1));
    u.set(BLUR_DIST0 + 2, n(Number::BlurDistance2));
    u.set(BLUR_DIST0 + 3, n(Number::BlurDistance3));
    u.set(EDGE_BLEED_DIST0, n(Number::BleedDistance0));
    u.set(EDGE_BLEED_DIST1, n(Number::BleedDistance1));
    u.set(EDGE_BLEED_OPACITY, clamp01(n(Number::BleedOpacity)));
    u.set(FACE_OPACITY, clamp01(n(Number::FaceOpacity)));
    let darken = n(Number::BleedDarkenBlend) != 0.0;
    u.set(BLEED_DARKEN, if darken { 1.0 } else { -1.0 });
    u.set(BLEED_DARKEN + 1, if darken { 0.0 } else { 1.0 });
    u.set(SHADOW_DIST_OFFSET, n(Number::ShadowDistanceOffset));
    u.set(BACKDROP_CLARITY, n(Number::BackdropClarity));
    u.set(SHADOW_OPACITY, clamp01(n(Number::ShadowOpacity)));
    u.set(REFRACTION_OPACITY, n(Number::RefractionOpacity));
    u.set(
        HOLDING_TONE_OPACITY,
        if n(Number::SdrHoldingToneEnabled) != 0.0 {
            1.0 - hdr
        } else {
            0.0
        },
    );
    let g0 = n(Number::SdrGradientDistance0);
    let g1 = n(Number::SdrGradientDistance1);
    u.set(SDR_SHADOW_DIST0, g0);
    u.set(
        SDR_SHADOW_INV,
        if (g1 - g0).abs() < 1e-4 {
            10000.0
        } else {
            1.0 / (g1 - g0)
        },
    );
    u.set(RING_SHADOW_OFFSET, 0.0);
    u.set(RING_SHADOW_OFFSET + 1, -n(Number::RingShadowOffset));
    u.set(RING_SHADOW_STROKE_WIDTH, n(Number::RingShadowStrokeWidth));
    u.set(RING_SHADOW_RADIUS, n(Number::RingShadowBlurRadius));
    u.set(RING_SHADOW_OPACITY, clamp01(n(Number::RingShadowOpacity)));
    u.set(RING_SHADOW_MASK, n(Number::RingShadowMask));
    let theta = n(Number::KeyFillHighlightAngle);
    u.set(KEY_FILL_HIGHLIGHT_DIR, theta.sin());
    u.set(KEY_FILL_HIGHLIGHT_DIR + 1, -theta.cos());
    u.set(KEY_FILL_HIGHLIGHT_HEIGHT, n(Number::KeyFillHighlightHeight));
    let sdr_spread = n(Number::KeyFillHighlightSpreadSdr);
    let spread = sdr_spread + (n(Number::KeyFillHighlightSpread) - sdr_spread) * hdr;
    u.set(KEY_FILL_HIGHLIGHT_SPREAD, spread.cos());
    let amount = n(Number::KeyFillHighlightAmount);
    u.set(
        KEY_FILL_HIGHLIGHT_AMOUNT,
        if amount != 0.0 {
            1.0 / amount - 2.0
        } else {
            0.0
        },
    );
    let effect_offset = n(Number::KeyFillHighlightEffectOffset);
    u.set(KEY_FILL_HIGHLIGHT_EFFECT_OFFSET, effect_offset);
    let bias = n(Number::KeyFillHighlightColorBias);
    u.set(KEY_FILL_HIGHLIGHT_COLOR_BIAS, bias);
    let (lighten, darken_fill, normal) = blur_fill_opacities(i);
    let fill_enabled = lighten > 0.0 || darken_fill > 0.0 || normal > 0.0;
    u.set(
        BLUR_FILL_BLUR_RADIUS,
        if fill_enabled {
            n(Number::BlurFillBlurRadius) * k
        } else {
            0.0
        },
    );
    u.set(BLUR_FILL_LIGHTEN_OPACITY, lighten);
    u.set(BLUR_FILL_DARKEN_OPACITY, darken_fill);
    u.set(BLUR_FILL_NORMAL_OPACITY, normal);
    u.set(ABERRATION_AMOUNT, n(Number::AberrationAmount));
    let phi = n(Number::AberrationAngle);
    u.set(ABERRATION_DIR, phi.cos());
    u.set(ABERRATION_DIR + 1, phi.sin());
    u.set(INV_ABERRATION_HEIGHT, 1.0 / n(Number::AberrationHeight));
    u.set(ABERRATION_OFFSET, n(Number::AberrationOffset));
    u.set(SDR_WHITE_VALUE, n(Number::SdrHoldingToneWhite));
    let clamp_in = n(Number::Clamp);
    u.set(
        CLAMP_LIMIT,
        if clamp_in > 0.0 {
            clamp_in.powf(1.0 / scene.render_options.target_gamma)
        } else {
            0.0
        },
    );
    let sdr_luma = n(Number::FaceColorMatrixMaxLumaSdr);
    let max_luma = sdr_luma + (n(Number::FaceColorMatrixMaxLuma) - sdr_luma) * hdr;
    u.set(
        FACE_COLOR_MATRIX_MAX_LUMA_COMPLEMENT,
        1.0 - clamp01(max_luma),
    );
    u.set(
        PRESERVE_HUE,
        if n(Number::ClampPreserveHue) != 0.0 {
            1.0
        } else {
            0.0
        },
    );
    u.set(BLUR_FILL_ENABLED, if fill_enabled { 1.0 } else { 0.0 });
    let height = n(Number::KeyFillHighlightHeight);
    u.set(
        STROKE_MODE,
        if effect_offset < 0.0 && (height + effect_offset).abs() < 0.001 {
            1.0
        } else {
            0.0
        },
    );
    u.set(
        HIGHLIGHT_EXTENSION,
        if effect_offset < 0.0 { 1.0 } else { 0.0 },
    );
    u.set(
        WANTS_HIGHLIGHT_BIAS_CORRECTION,
        if bias != 0.0 { 1.0 } else { 0.0 },
    );

    let variant = flags(i);
    u.set(FLAG_C, if variant.c { 1.0 } else { 0.0 });
    u.set(FLAG_R, if variant.r { 1.0 } else { 0.0 });
    u.set(FLAG_E, if variant.e { 1.0 } else { 0.0 });
    u.set(EDR_SCALE, 1.0);

    let first = element(0);
    let s0 = sdf(first);
    u.0[SDF_ARG..SDF_ARG + 4].copy_from_slice(&s0.arg);
    u.0[SDF_ARG2..SDF_ARG2 + 4].copy_from_slice(&s0.arg2);
    u.set(SDF_TR, 1.0);
    u.set(SDF_TR + 3, 1.0);
    u.set(SHAPE_CENTER, first.frame.mid_x());
    u.set(SHAPE_CENTER + 1, first.frame.mid_y());
    u.set(CAPTURE_ORIGIN, capture.origin_points.x);
    u.set(CAPTURE_ORIGIN + 1, capture.origin_points.y);
    u.set(POINTS_TO_TEXELS, s);
    u.set(DEVICE_SCALE, scene.scale);
    let count = element_count.min(MAX_ELEMENTS);
    if let Some(t) = scene.shape_transform.filter(|t| {
        t.scale.width > 0.0
            && t.scale.height > 0.0
            && (t.scale.width != 1.0 || t.scale.height != 1.0)
    }) {
        u.set(SHAPE_XFORM, t.origin.x);
        u.set(SHAPE_XFORM + 1, t.origin.y);
        u.set(SHAPE_XFORM + 2, t.scale.width);
        u.set(SHAPE_XFORM + 3, t.scale.height);
    }
    u.set(ELEMENT_COUNT, count as f64);
    u.set(SMOOTHNESS, scene.smoothness);
    for index in 0..count {
        let e = element(index);
        let mut rest = e.clone();
        if e.is_stretched() {
            rest.frame.width /= e.stretch.width;
            rest.frame.height /= e.stretch.height;
        }
        let a = sdf(&rest);
        let base = ELEMENTS + index * ELEMENT_STRIDE;
        u.set(base, e.frame.mid_x());
        u.set(base + 1, e.frame.mid_y());
        if e.is_stretched() {
            u.set(base + 2, e.stretch.width);
            u.set(base + 3, e.stretch.height);
        }
        u.0[base + 4..base + 8].copy_from_slice(&a.arg);
        u.0[base + 8..base + 12].copy_from_slice(&a.arg2);
    }
    u.set(CANVAS_SIZE, scene.canvas.width);
    u.set(CANVAS_SIZE + 1, scene.canvas.height);
    u.set(ORIGIN_PX, origin_px.x);
    u.set(ORIGIN_PX + 1, origin_px.y);
    for v in &mut u.0[FACE_CM0..SHADOW_CM0 + 12] {
        *v = half_round(*v);
    }
    for v in &mut u.0[BLUR_ALPHA0..ABERRATION_DIR + 2] {
        *v = half_round(*v);
    }
}

pub fn pack_tint(t: &Tint, gamma: f64, offscreen8: bool) -> [f32; 36] {
    let mut v = [0.0f32; 36];
    for (slot, value) in v.iter_mut().zip(t.matrix) {
        *slot = value as f32;
    }
    v[20] = if t.clamp > 0.0 {
        t.clamp.powf(1.0 / gamma) as f32
    } else {
        0.0
    };
    for k in 0..3 {
        v[22 + k] = t.distances[k] as f32;
        v[25 + k] = t.alphas[k] as f32;
    }
    v[28] = t.fill_offset as f32;
    for k in 0..4 {
        v[29 + k] = t.bezier[k] as f32;
    }
    v[33] = if offscreen8 { 1.0 } else { 0.0 };
    if offscreen8 {
        for x in &mut v[..=20] {
            *x = half_round(*x);
        }
    }
    v
}

pub fn pack_foreground(f: &Foreground, scale: f64, width: i64, height: i64) -> [f32; 22] {
    let mut v = [0.0f32; 22];
    v[0] = (scale / width as f64) as f32;
    v[3] = (scale / height as f64) as f32;
    v[4] = f.refraction_amount as f32;
    v[5] = (1.0 / f.refraction_height) as f32;
    v[6] = f.refraction_offset as f32;
    v[7] = f.aberration_amount as f32;
    v[8] = (1.0 / f.aberration_height) as f32;
    v[9] = f.aberration_offset as f32;
    v[10] = f.aberration_angle.cos() as f32;
    v[11] = f.aberration_angle.sin() as f32;
    v[12] = f.edge_start as f32;
    v[13] = f.edge_end as f32;
    v[14] = clamp01(f.edge_opacity_start) as f32;
    v[15] = clamp01(f.edge_opacity_end) as f32;
    v[16] = f.refraction_angle.cos() as f32;
    v[17] = f.refraction_angle.sin() as f32;
    v
}

pub fn pack_rim(r: &Rim, effect_offset: f64, gamma: f64) -> [f32; 52] {
    let mut v = [0.0f32; 52];
    for (slot, value) in v.iter_mut().zip(r.matrix) {
        *slot = value as f32;
    }
    v[20] = if r.clamp > 0.0 {
        r.clamp.powf(1.0 / gamma) as f32
    } else {
        0.0
    };
    let (key_height, key_spread, key_angle) = (r.key_height, r.key_spread, r.key_angle);
    let (fill_height, fill_spread, fill_angle) = (r.fill_height, r.fill_spread, r.fill_angle);
    let (dh, ds, da) = (
        r.diffuse_height_scale,
        r.diffuse_spread_scale,
        r.diffuse_amount_scale,
    );
    let params = [
        key_height,
        key_spread.cos(),
        1.0 / r.key_amount - 2.0,
        key_angle.sin(),
        -key_angle.cos(),
        fill_height,
        fill_spread.cos(),
        1.0 / r.fill_amount - 2.0,
        fill_angle.sin(),
        -fill_angle.cos(),
        r.curvature,
        effect_offset,
        dh * key_height,
        (ds * key_spread).cos(),
        1.0 / (da * r.key_amount) - 2.0,
        dh * fill_height,
        (ds * fill_spread).cos(),
        1.0 / (da * r.fill_amount) - 2.0,
        1.0,
        0.0,
    ];
    for (slot, value) in v[22..42].iter_mut().zip(params) {
        *slot = value as f32;
    }
    let weighted = |c: Rgba| [c.r * c.a, c.g * c.a, c.b * c.a, c.a];
    for (slot, value) in v[42..46].iter_mut().zip(weighted(r.key_color)) {
        *slot = value as f32;
    }
    for (slot, value) in v[46..50].iter_mut().zip(weighted(r.fill_color)) {
        *slot = value as f32;
    }
    v[50] = r.opacity as f32;
    v
}
