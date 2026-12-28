use super::{
    blend::area,
    stage::{self, corners, rect, soft::{Look, Place, Texels}},
};
use gpui::{
    BackdropEffect, Bounds, Corners, EffectBinding, EffectBlend, EffectFormat, EffectShader, EffectStep, EffectTarget, EffectTexture, Pixels, Window,
};
use safer_ffi::prelude::*;
use std::rc::Rc;

const SHADER: EffectShader = EffectShader { label: "backdrop", source: include_str!("backdrop.wgsl"), half_source: None };
const LEVELS: usize = 32;
pub const MAX_SIGMA: f32 = 400.;
const MIN_SIGMA: f32 = 0.1;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct LoomBackdrop {
    pub blur: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub edge: f32,
    pub opacity: f32,
    pub tone: u32,
    pub darken: u32,
    pub tint: u32,
}

#[derive(Clone, PartialEq)]
pub struct Backdrop {
    pub bounds: Bounds<Pixels>,
    pub(in crate::desktop) radii: Corners<Pixels>,
    look: LoomBackdrop,
    levels: [f32; LEVELS],
}

pub fn step(sigma: f32) -> f32 {
    loom_render::glass::frost_step(sigma)
}

impl Backdrop {
    pub(in crate::desktop) fn place(&mut self, bounds: Bounds<Pixels>, scale: f32, opacity: f32) {
        self.bounds = bounds;
        self.radii *= scale;
        self.look.blur *= scale;
        self.look.edge *= scale;
        self.look.opacity *= opacity;
    }

    fn sigma(&self, scale: f32) -> f32 {
        (self.look.blur * scale).clamp(0.01, MAX_SIGMA)
    }

    fn shrink(&self, sigma: f32) -> f32 {
        step(if self.look.edge == 0. { sigma } else { sigma / 2. })
    }

    fn params(&self, bounds: Bounds<f32>, scale: f32) -> [f32; 28 + LEVELS] {
        let sigma = self.sigma(scale);
        let mut out = [0.; 28 + LEVELS];
        out[..4].copy_from_slice(&[bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height]);
        let radii = [self.radii.top_left, self.radii.top_right, self.radii.bottom_right, self.radii.bottom_left];
        out[4..8].copy_from_slice(&radii.map(|radius| f32::from(radius) * scale));
        out[8..12].copy_from_slice(&[sigma, self.look.saturation, self.look.brightness, self.look.edge * scale]);
        out[12..16].copy_from_slice(&[self.shrink(sigma), 0., 0., self.look.opacity]);
        for (i, color) in [self.look.tint, self.look.tone, self.look.darken].into_iter().enumerate() {
            let start = 16 + i * 4;
            out[start..start + 4].copy_from_slice(&color.to_be_bytes().map(|channel| f32::from(channel) / 255.));
        }
        out[28..].copy_from_slice(&self.levels);
        out
    }

    pub fn paint(&self, window: &mut Window) {
        let scale = window.scale_factor();
        let Some(area) = area(self.bounds, scale) else { return };
        let params = self.params(area.map(|v| v.as_f32()), scale);
        let step = params[12];
        let size = [area.size.width, area.size.height].map(|side| (side.as_f32() / step).ceil().max(1.) as u32);
        let texture = EffectTexture { size, format: EffectFormat::Rgba16Float, mip_levels: 1 };
        let draw = |fragment, source, along: [f32; 2], target| {
            let mut params = params;
            params[13..15].copy_from_slice(&along);
            let frame = matches!(target, EffectTarget::Frame);
            let mut bindings = Vec::with_capacity(if along == [0., 0.] { 3 } else { 2 });
            bindings.push(source);
            bindings.push(EffectBinding::Uniform(params.as_slice().into()));
            if along == [0., 0.] {
                bindings.push(EffectBinding::LinearSampler);
            }
            EffectStep::Draw {
                shader: SHADER,
                vertex: "backdrop_vert",
                fragment,
                bindings,
                target,
                blend: if frame { EffectBlend::SourceOver } else { EffectBlend::Replace },
                vertices: 0..3,
                area: frame.then_some(area),
            }
        };
        let texel = |index| EffectTarget::Texture { index, mip: 0 };
        window.paint_backdrop_effect(Rc::new(BackdropEffect {
            bounds: area,
            textures: vec![texture; 2],
            steps: vec![
                draw("backdrop_shrink", EffectBinding::Frame, [0., 0.], texel(0)),
                draw("backdrop_blur", EffectBinding::Texture(0), [1., 0.], texel(1)),
                draw("backdrop_blur", EffectBinding::Texture(1), [0., 1.], texel(0)),
                draw("backdrop_frag", EffectBinding::Texture(0), [0., 0.], EffectTarget::Frame),
            ],
        }));
    }
}

fn spread<'a>(out: &mut [[f32; 4]], center: &[[f32; 4]], weights: &[f32], sides: impl Fn(usize) -> [&'a [[f32; 4]]; 2]) {
    let dst = out.as_flattened_mut();
    let n = dst.len();
    let w0 = weights[0];
    for (sum, &v) in dst.iter_mut().zip(&center.as_flattened()[..n]) {
        *sum = v * w0;
    }
    let mut i = 1;
    while i + 3 < weights.len() {
        let [w1, w2, w3, w4] = [weights[i], weights[i + 1], weights[i + 2], weights[i + 3]];
        let [l1, r1] = sides(i).map(|side| &side.as_flattened()[..n]);
        let [l2, r2] = sides(i + 1).map(|side| &side.as_flattened()[..n]);
        let [l3, r3] = sides(i + 2).map(|side| &side.as_flattened()[..n]);
        let [l4, r4] = sides(i + 3).map(|side| &side.as_flattened()[..n]);
        for j in 0..n {
            dst[j] += ((l1[j] + r1[j]) * w1 + (l2[j] + r2[j]) * w2)
                + ((l3[j] + r3[j]) * w3 + (l4[j] + r4[j]) * w4);
        }
        i += 4;
    }
    while i < weights.len() {
        let w = weights[i];
        let [l, r] = sides(i).map(|side| &side.as_flattened()[..n]);
        for j in 0..n {
            dst[j] += (l[j] + r[j]) * w;
        }
        i += 1;
    }
}

fn weigh(weights: &mut Vec<f32>, last: &mut f32, sigma: f32) {
    if std::mem::replace(last, sigma) == sigma {
        return;
    }
    let reach = (sigma * 3.).ceil() as usize;
    weights.clear();
    weights.extend((0..=reach).map(|i| (-((i * i) as f32) / (2. * sigma * sigma)).exp()));
    let total = weights[0] + 2. * weights[1..].iter().sum::<f32>();
    weights.iter_mut().for_each(|weight| *weight /= total);
}

fn blurred_rows(texels: &[[f32; 4]], [width, height]: [usize; 2], sigma: f32, level: impl Fn(usize) -> f32, mut finish: impl FnMut(usize, &mut [[f32; 4]])) -> Texels {
    let reach = (sigma * 3.).ceil() as usize;
    let (mut weights, mut last) = (Vec::new(), 0.);
    let mut rows = vec![[0.; 4]; texels.len()];
    let mut wide = vec![[0.; 4]; width + 2 * reach];
    for (y, (out, row)) in rows.chunks_exact_mut(width).zip(texels.chunks_exact(width)).enumerate() {
        weigh(&mut weights, &mut last, (sigma * level(y)).clamp(0.01, sigma));
        wide[..reach].fill(row[0]);
        wide[reach..reach + width].copy_from_slice(row);
        wide[reach + width..].fill(row[width - 1]);
        spread(out, row, &weights, |i| [&wide[reach - i..][..width], &wide[reach + i..][..width]]);
    }
    let mut columns = vec![[0.; 4]; texels.len()];
    let line = |y: usize| &rows[y * width..][..width];
    for (y, out) in columns.chunks_exact_mut(width).enumerate() {
        weigh(&mut weights, &mut last, (sigma * level(y)).clamp(0.01, sigma));
        spread(out, line(y), &weights, |i| [line(y.saturating_sub(i)), line((y + i).min(height - 1))]);
        finish(y, out);
    }
    columns
}

#[cfg(test)]
fn blurred(texels: &[[f32; 4]], size: [usize; 2], sigma: f32) -> Texels {
    blurred_rows(texels, size, sigma, |_| 1., |_, _| {})
}

struct Shade {
    saturation: f32,
    brightness: f32,
    tint: [f32; 4],
    tone: [f32; 4],
    darken: [f32; 4],
}

impl Shade {
    #[inline]
    fn apply(&self, below: [f32; 4], level: f32, shown: f32) -> [f32; 4] {
        let [r, g, b, a] = below;
        let denom = a.max(1e-6);
        let color = [r / denom, g / denom, b / denom];
        self.apply_color(color, a, level, shown)
    }

    #[inline(always)]
    fn apply_color(&self, color: [f32; 3], a: f32, level: f32, shown: f32) -> [f32; 4] {
        let gray = color[0] * 0.2126 + color[1] * 0.7152 + color[2] * 0.0722;
        let al = a * shown;
        let sat = self.saturation;
        let bright = self.brightness;
        let [tr, tg, tb, ta] = self.tint;
        let [or, og, ob, oa] = self.tone;
        let [dr, dg, db, da] = self.darken;
        let shade = |c: f32, o: f32, d: f32, t: f32| {
            let v = (gray + (c - gray) * sat + bright).clamp(0., 1.);
            let v = v + (o - v) * oa;
            let v = v + (v.min(d) - v) * da;
            (c + (v + (t - v) * ta - c) * level) * al
        };
        [shade(color[0], or, dr, tr), shade(color[1], og, dg, tg), shade(color[2], ob, db, tb), al]
    }

    fn apply_row(&self, row: &mut [[f32; 4]], level: f32, shown: f32) {
        if row.iter().all(|texel| texel[3] == 1.) {
            for texel in row {
                let [r, g, b, _] = *texel;
                *texel = self.apply_color([r, g, b], 1., level, shown);
            }
        } else {
            for texel in row {
                *texel = self.apply(*texel, level, shown);
            }
        }
    }
}

impl Backdrop {
    fn level(&self, down: f32, height: f32) -> f32 {
        let edge = self.look.edge;
        if edge == 0. {
            return 1.;
        }
        let left = if edge > 0. { height - down } else { down };
        let at = (1. - left / edge.abs()).clamp(0., 1.) * (LEVELS - 1) as f32;
        let low = (at as usize).min(LEVELS - 2);
        self.levels[low] + (self.levels[low + 1] - self.levels[low]) * (at - low as f32)
    }

    fn colors(&self) -> [[f32; 4]; 3] {
        [self.look.tint, self.look.tone, self.look.darken].map(|color| color.to_be_bytes().map(|v| f32::from(v) / 255.))
    }

    fn shade(&self) -> Shade {
        let [tint, tone, darken] = self.colors();
        Shade { saturation: self.look.saturation, brightness: self.look.brightness, tint, tone, darken }
    }

    #[cfg(test)]
    fn shaded(&self, below: [f32; 4], colors: &[[f32; 4]; 3], level: f32, shown: f32) -> [f32; 4] {
        Shade {
            saturation: self.look.saturation,
            brightness: self.look.brightness,
            tint: colors[0],
            tone: colors[1],
            darken: colors[2],
        }
        .apply(below, level, shown)
    }
}

impl Look for Backdrop {
    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn radii(&self) -> Corners<Pixels> {
        self.radii
    }

    fn opacity(&self) -> f32 {
        self.look.opacity
    }

    fn step(&self, scale: f32) -> Option<f32> {
        Some(self.shrink(self.sigma(scale)))
    }

    fn sign(&self, key: &mut Vec<u32>) {
        let look = &self.look;
        key.extend([look.blur, look.saturation, look.brightness, look.edge].map(f32::to_bits));
        key.extend([look.tone, look.darken, look.tint]);
        if look.edge != 0. {
            key.push(f32::from(self.bounds.size.height).to_bits());
            key.extend(self.levels.map(f32::to_bits));
        }
    }

    fn change(&self, below: Texels, place: &Place) -> Texels {
        let sigma = self.look.blur / place.texel[1];
        let shade = self.shade();
        let height = f32::from(self.bounds.size.height);
        let row_level = |y: usize| self.level(place.start[1] + (y as f32 + 0.5) * place.texel[1], height);
        if sigma < MIN_SIGMA {
            let mut out = below;
            for (y, row) in out.chunks_exact_mut(place.size[0]).enumerate() {
                shade.apply_row(row, row_level(y), row_level(y));
            }
            return out;
        }
        blurred_rows(&below, place.size, sigma.min(MAX_SIGMA), &row_level, |y, row| {
            let level = row_level(y);
            shade.apply_row(row, level, level.max((sigma * level).min(1.)));
        })
    }
}

#[ffi_export]
pub fn loom_backdrop(x: f32, y: f32, w: f32, h: f32, a: f32, b: f32, c: f32, d: f32, look: LoomBackdrop, levels: c_slice::Ref<'_, f32>) -> bool {
    let numbers = [look.blur, look.saturation, look.brightness, look.edge, look.opacity];
    if numbers.iter().chain(levels.iter()).any(|v| !v.is_finite()) {
        return false;
    }
    let mut kept = [1.; LEVELS];
    if look.edge != 0. {
        let Ok(levels) = <[f32; LEVELS]>::try_from(levels.as_slice()) else { return false };
        kept = levels;
    }
    let look = LoomBackdrop { opacity: look.opacity.clamp(0., 1.), ..look };
    stage::backdrop(Backdrop { bounds: rect(x, y, w, h), radii: corners(a, b, c, d), look, levels: kept })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_blur_works_on_fewer_pixels() {
        for (sigma, expected) in [(0.01, 1.), (3.9, 1.), (4., 2.), (30., 8.), (60., 16.), (400., 32.)] {
            assert_eq!(step(sigma), expected, "{sigma}");
        }
    }

    #[test]
    fn blurred_and_shaded_match_reference() {
        fn ref_spread<'a>(out: &mut [[f32; 4]], center: &[[f32; 4]], weights: &[f32], sides: impl Fn(usize) -> [&'a [[f32; 4]]; 2]) {
            for (sum, v) in out.as_flattened_mut().iter_mut().zip(center.as_flattened()) {
                *sum = v * weights[0];
            }
            for (i, weight) in weights.iter().enumerate().skip(1) {
                let [before, after] = sides(i).map(|side| side.as_flattened());
                for (sum, (a, b)) in out.as_flattened_mut().iter_mut().zip(before.iter().zip(after)) {
                    *sum += (a + b) * weight;
                }
            }
        }

        fn ref_blurred(texels: &[[f32; 4]], [width, height]: [usize; 2], sigma: f32, level: impl Fn(usize) -> f32) -> Texels {
            let weights = |y: usize| {
                let sigma = (sigma * level(y)).max(0.01);
                let mut weights: Vec<f32> = (0..=(sigma * 3.).ceil() as usize).map(|i| (-((i * i) as f32) / (2. * sigma * sigma)).exp()).collect();
                let total = weights[0] + 2. * weights[1..].iter().sum::<f32>();
                weights.iter_mut().for_each(|weight| *weight /= total);
                weights
            };
            let reach = (sigma * 3.).ceil() as usize;
            let mut rows = vec![[0.; 4]; texels.len()];
            let mut wide = vec![[0.; 4]; width + 2 * reach];
            for (y, (out, row)) in rows.chunks_exact_mut(width).zip(texels.chunks_exact(width)).enumerate() {
                wide[..reach].fill(row[0]);
                wide[reach..reach + width].copy_from_slice(row);
                wide[reach + width..].fill(row[width - 1]);
                ref_spread(out, row, &weights(y), |i| [&wide[reach - i..][..width], &wide[reach + i..][..width]]);
            }
            let mut columns = vec![[0.; 4]; texels.len()];
            let line = |y: usize| &rows[y * width..][..width];
            for (y, out) in columns.chunks_exact_mut(width).enumerate() {
                ref_spread(out, line(y), &weights(y), |i| [line(y.saturating_sub(i)), line((y + i).min(height - 1))]);
            }
            columns
        }

        fn ref_shaded(backdrop: &Backdrop, below: [f32; 4], [tint, tone, darken]: &[[f32; 4]; 3], level: f32, shown: f32) -> [f32; 4] {
            let [r, g, b, a] = below;
            let color = [r, g, b].map(|v| v / a.max(1e-6));
            let gray = color[0] * 0.2126 + color[1] * 0.7152 + color[2] * 0.0722;
            let mix = |from: f32, to: f32, by: f32| from + (to - from) * by;
            let out = [0, 1, 2].map(|i| {
                let v = (mix(gray, color[i], backdrop.look.saturation) + backdrop.look.brightness).clamp(0., 1.);
                let v = mix(v, tone[i], tone[3]);
                let v = mix(v, v.min(darken[i]), darken[3]);
                mix(color[i], mix(v, tint[i], tint[3]), level) * a * shown
            });
            [out[0], out[1], out[2], a * shown]
        }

        let levels: [f32; LEVELS] = std::array::from_fn(|i| 1. - i as f32 / (LEVELS - 1) as f32);
        for &(w, h) in &[(17, 23), (64, 48)] {
            let texels: Vec<[f32; 4]> = (0..w * h)
                .map(|i| {
                    let x = (i % w) as f32 / w as f32;
                    let y = (i / w) as f32 / h as f32;
                    let a = if i % 5 == 0 { 1.0 } else if i % 7 == 0 { 0.0 } else { 0.5 };
                    [x * a, y * a, ((x + y) * 0.5) * a, a]
                })
                .collect();
            for &sigma in &[0.0, 0.5, 4.0, 12.0] {
                if sigma >= MIN_SIGMA {
                    let expected = ref_blurred(&texels, [w, h], sigma, |_| 1.);
                    let actual = blurred(&texels, [w, h], sigma);
                    let max_diff = expected
                        .iter()
                        .zip(&actual)
                        .flat_map(|(a, b)| (0..4).map(move |i| (a[i] - b[i]).abs()))
                        .fold(0.0f32, f32::max);
                    assert!(max_diff < 2e-6, "blurred {w}x{h} sigma={sigma} max_diff={max_diff}");
                }
                let backdrop = Backdrop {
                    bounds: rect(0., 0., w as f32, h as f32),
                    radii: corners(0., 0., 0., 0.),
                    look: LoomBackdrop {
                        blur: sigma,
                        saturation: 1.3,
                        brightness: -0.05,
                        edge: if sigma > 1. { 16. } else { 0. },
                        opacity: 1.,
                        tone: 0xffffff40,
                        darken: 0x8090a060,
                        tint: 0x20408050,
                    },
                    levels,
                };
                let colors = backdrop.colors();
                for &texel in &[[0.2, 0.4, 0.8, 1.0], [0.1, 0.2, 0.3, 0.5], [0., 0., 0., 0.]] {
                    for &(level, shown) in &[(0., 0.), (0.37, 0.8), (1., 1.)] {
                        let expected = ref_shaded(&backdrop, texel, &colors, level, shown);
                        let actual = backdrop.shaded(texel, &colors, level, shown);
                        for i in 0..4 {
                            assert!((expected[i] - actual[i]).abs() <= 1e-6);
                        }
                    }
                }
                let place = Place { size: [w, h], start: [0., 0.], texel: [1., 1.] };
                let row_level = |y: usize| backdrop.level(place.start[1] + (y as f32 + 0.5) * place.texel[1], h as f32);
                let mut expected = if sigma < MIN_SIGMA { texels.clone() } else { ref_blurred(&texels, [w, h], sigma, row_level) };
                for (y, row) in expected.chunks_exact_mut(w).enumerate() {
                    let level = row_level(y);
                    let shown = if sigma < MIN_SIGMA { level } else { level.max((sigma * level).min(1.)) };
                    for texel in row {
                        *texel = ref_shaded(&backdrop, *texel, &colors, level, shown);
                    }
                }
                let actual = backdrop.change(texels.clone(), &place);
                let max_diff = expected
                    .iter()
                    .zip(&actual)
                    .flat_map(|(a, b)| (0..4).map(move |i| (a[i] - b[i]).abs()))
                    .fold(0.0f32, f32::max);
                assert!(max_diff < 2e-6, "change {w}x{h} sigma={sigma} max_diff={max_diff}");
            }
        }
    }
}

#[cfg(all(test, feature = "capture"))]
mod picture_tests {
    use super::super::{
        blend::capture::{near, quad, shot},
        stage::loom_quad,
    };
    use super::*;

    fn plain() -> LoomBackdrop {
        LoomBackdrop { blur: 4., saturation: 1., opacity: 1., ..Default::default() }
    }

    fn drop(x: f32, y: f32, w: f32, h: f32, radius: f32, look: LoomBackdrop, levels: &[f32]) -> bool {
        loom_backdrop(x, y, w, h, radius, radius, radius, radius, look, levels.into())
    }

    fn halves() {
        quad(0., 0., 64., 0xff0000ff);
        loom_quad(32., 0., 32., 64., 0., 0., 0., 0., 0x0000ffff, 0., 0);
    }

    #[test]
    fn colors_meet_softly_inside_the_bounds_only() {
        let shot = shot("backdrop-soft", 64., || {
            halves();
            assert!(drop(8., 8., 48., 40., 0., plain(), &[]));
        });
        let all = [
            (32., 28., 0x800080),
            (12., 28., 0xff0000),
            (52., 28., 0x0000ff),
            (31., 4., 0xff0000),
            (33., 4., 0x0000ff),
            (31., 56., 0xff0000),
        ]
        .map(|(x, y, color)| near(&shot, x, y, color, 10));
        assert_eq!(all, [const { Ok(()) }; 6]);
    }

    #[test]
    fn nothing_outside_the_bounds_leaks_in() {
        let shot = shot("backdrop-edge", 64., || {
            quad(0., 0., 64., 0xff0000ff);
            quad(16., 16., 32., 0x00ff00ff);
            assert!(drop(16., 16., 32., 32., 0., LoomBackdrop { blur: 12., ..plain() }, &[]));
        });
        for (x, y) in [(17., 17.), (32., 32.), (47., 20.), (20., 47.)] {
            near(&shot, x, y, 0x00ff00, 2).unwrap();
        }
    }

    #[test]
    fn colors_tones_corners_and_opacity_apply() {
        let shot = shot("backdrop-look", 64., || {
            quad(0., 0., 64., 0x804040ff);
            assert!(drop(0., 0., 16., 16., 8., LoomBackdrop { tint: 0x000000ff, ..plain() }, &[]));
            assert!(drop(16., 0., 16., 16., 0., LoomBackdrop { tone: 0xffffff80, darken: 0x909090ff, ..plain() }, &[]));
            assert!(drop(32., 0., 16., 16., 0., LoomBackdrop { saturation: 0., ..plain() }, &[]));
            assert!(drop(48., 0., 16., 16., 0., LoomBackdrop { tint: 0x0000ffff, opacity: 0.5, ..plain() }, &[]));
            assert!(drop(0., 32., 16., 16., 0., LoomBackdrop { brightness: 0.25, ..plain() }, &[]));
        });
        let all = [
            (8., 8., 0x000000),
            (0.5, 0.5, 0x804040),
            (24., 8., 0x909090),
            (40., 8., 0x4e4e4e),
            (56., 8., 0x4020a0),
            (8., 40., 0xc08080),
        ]
        .map(|(x, y, color)| near(&shot, x, y, color, 3));
        assert_eq!(all, [const { Ok(()) }; 6]);
    }

    #[test]
    fn half_way_to_its_edge_a_blur_is_softer_and_leaves_nothing_sharp() {
        let shot = shot("backdrop-soft-edge", 64., || {
            quad(0., 0., 64., 0xffffffff);
            loom_quad(31., 0., 2., 64., 0., 0., 0., 0., 0x000000ff, 0., 0);
            let levels: Vec<f32> = (0..LEVELS).map(|i| 1. - i as f32 / (LEVELS - 1) as f32).collect();
            assert!(drop(0., 0., 64., 64., 0., LoomBackdrop { edge: 64., ..plain() }, &levels));
        });
        near(&shot, 32., 32., 0x9d9d9d, 14).unwrap();
    }

    #[test]
    fn an_edge_fades_toward_its_side() {
        let shot = shot("backdrop-fade", 64., || {
            quad(0., 0., 64., 0xffffffff);
            let levels: Vec<f32> = (0..LEVELS).map(|i| 1. - i as f32 / (LEVELS - 1) as f32).collect();
            let look = LoomBackdrop { tint: 0x000000ff, edge: 32., ..plain() };
            assert!(drop(0., 0., 24., 64., 0., look, &levels));
            assert!(drop(32., 0., 24., 64., 0., LoomBackdrop { edge: -32., ..look }, &levels));
            assert!(!drop(0., 0., 8., 8., 0., look, &levels[1..]));
            assert!(!drop(0., 0., 8., 8., 0., LoomBackdrop { blur: f32::NAN, ..look }, &levels));
        });
        let all = [(12., 16., 0x000000), (12., 48., 0x808080), (12., 63., 0xfafafa), (44., 48., 0x000000), (44., 16., 0x808080), (44., 1., 0xfafafa)]
            .map(|(x, y, color)| near(&shot, x, y, color, 8));
        assert_eq!(all, [const { Ok(()) }; 6]);
    }
}
