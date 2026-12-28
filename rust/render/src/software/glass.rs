use super::{PaintError, Painter, corners};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    glass::{Frost, frost_step},
    list::{BoxShape, Error, Glass, Quad},
    picture_layer::{CornerClip, PictureLayer},
};
use loom_pixels::{Area, Blur, Image, blur, bytes, polygon_coverage};

impl Painter<'_> {
    pub(super) fn glass(
        &self,
        image: &mut PictureLayer,
        glass: Glass,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if self.effects && glass.program.count > 0 {
            let bytes = glass.program.slice(self.list.programs).ok_or(Error::Index)?;
            if self.lens(image, bytes, clip)? {
                return Ok(());
            }
        }
        if let Some(shadow) = glass.shadow() {
            self.box_shadow(image, shadow, clip)?;
        }
        if self.effects
            && let Some(frost) = glass.frost
            && self.frost(image, glass.panel.shape, frost, clip)?
        {
            if glass.panel.border > 0. && glass.panel.border_color & 255 != 0 {
                self.quad(image, Quad { color: 0, ..glass.panel }, clip)?;
            }
            return Ok(());
        }
        self.quad(image, glass.panel, clip)
    }

    pub(super) fn screen(&self) -> Option<Edges> {
        let mut behind = self.behind?;
        let mut place = behind.place;
        while let Some(parent) = behind.parent {
            place = place.then(parent.place);
            behind = parent;
        }
        let whole = edges(behind.layer.area()).points(1.);
        let seen = Edges::frame(place.inverse()?.bounds(whole));
        Some(Edges {
            left: seen.left.round(),
            top: seen.top.round(),
            right: seen.right.round(),
            bottom: seen.bottom.round(),
        })
    }

    pub(super) fn below(&self, image: &PictureLayer, box_rect: Edges) -> Result<Option<PictureLayer>, PaintError> {
        let mut chain = Vec::new();
        let mut to_ancestor = Affine::IDENTITY;
        let mut cursor = self.behind;
        while let Some(behind) = cursor {
            to_ancestor = to_ancestor.then(behind.place);
            if !to_ancestor.straight() || to_ancestor.inverse().is_none() {
                return Ok(None);
            }
            chain.push((behind.layer, to_ancestor));
            cursor = behind.parent;
        }
        let mut merged = PictureLayer::covering(box_rect.points(1.))?;
        for (layer, place) in chain.into_iter().rev() {
            if place == Affine::IDENTITY {
                merged.composite(layer, 1.)?;
                continue;
            }
            let Some(inverse) = place.inverse() else {
                return Ok(None);
            };
            let area = layer.area();
            let width = (area.columns.end - area.columns.start) as usize;
            let height = (area.rows.end - area.rows.start) as usize;
            let source = Image::new(layer.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
            let frame = Frame {
                x: area.columns.start as f64,
                y: area.rows.start as f64,
                width: width as f64,
                height: height as f64,
            };
            let nearest = place.a == 1.
                && place.d == 1.
                && place.tx.fract() == 0.
                && place.ty.fract() == 0.;
            merged.draw_pixels(source, frame, inverse, nearest, None, None)?;
        }
        merged.composite(image, 1.)?;
        Ok(Some(merged))
    }

    pub(super) fn frost(
        &self,
        image: &mut PictureLayer,
        shape: BoxShape,
        frost: Frost,
        clip: Edges,
    ) -> Result<bool, PaintError> {
        if self.flat_frost {
            return Ok(false);
        }
        let shape = self.shape(shape)?;
        let mut box_rect = shape.rect.intersect(edges(image.area()));
        if let Some(screen) = self.screen() {
            box_rect = box_rect.intersect(screen);
        }
        let part = clip.intersect(box_rect);
        if !part.positive() {
            return Ok(true);
        }
        let merged;
        let backdrop = if self.behind.is_some() {
            let Some(layer) = self.below(image, box_rect)? else {
                return Ok(false);
            };
            merged = layer;
            &merged
        } else {
            &*image
        };
        let src_area = backdrop.area();
        let left = box_rect.left as i64;
        let top = box_rect.top as i64;
        let width = (box_rect.right as i64 - left) as usize;
        let height = (box_rect.bottom as i64 - top) as usize;
        let stride = (src_area.columns.end - src_area.columns.start) as usize;
        let src = backdrop.bgra().as_chunks::<4>().0;
        let sigma = (frost.blur * self.scale).min(400.) as f32;
        let edge = (frost.edge * self.scale) as f32;
        let step = frost_step(if edge == 0. { sigma } else { sigma / 2. }) as usize;
        let sw = width.div_ceil(step).max(1);
        let sh = height.div_ceil(step).max(1);
        let mut pixels = vec![0.0f32; sw * sh * 4];
        let base_y = (top - src_area.rows.start) as usize;
        let base_x = (left - src_area.columns.start) as usize;
        let inv = 1. / ((step * step) as f32 * 255.);
        for sy in 0..sh {
            let y0 = sy * step;
            for sx in 0..sw {
                let x0 = sx * step;
                let mut sum = [0.0f32; 4];
                for dy in 0..step {
                    let row = (base_y + (y0 + dy).min(height - 1)) * stride + base_x;
                    for dx in 0..step {
                        let p = src[row + (x0 + dx).min(width - 1)];
                        for c in 0..4 {
                            sum[c] += f32::from(p[c]);
                        }
                    }
                }
                let out = (sy * sw + sx) * 4;
                for c in 0..4 {
                    pixels[out + c] = sum[c] * inv;
                }
            }
        }
        let first = (box_rect.top - shape.rect.top) as f32;
        let whole = (shape.rect.bottom - shape.rect.top) as f32;
        let level_at = |sy: usize| {
            crate::glass::fade_level(edge, first + (sy as f32 + 0.5) * step as f32, whole)
        };
        if sigma > 0. {
            if edge == 0. {
                let look = Blur {
                    radius: sigma,
                    radius_y: sigma,
                    within: None,
                    extends_edges: true,
                    linear_light: false,
                    size: [(sw * step) as f64, (sh * step) as f64],
                    scale: 1.,
                };
                if !blur(&mut pixels, sw, sh, &look) {
                    return Err(Error::Geometry.into());
                }
            } else {
                blur_progressive(&mut pixels, sw, sh, sigma / step as f32, level_at);
            }
        }
        let [or, og, ob, oa] = frost.tone.to_be_bytes().map(|v| f32::from(v) / 255.);
        let [dr, dg, db, da] = frost.darken.to_be_bytes().map(|v| f32::from(v) / 255.);
        let [tr, tg, tb, ta] = frost.tint.to_be_bytes().map(|v| f32::from(v) / 255.);
        let sat = frost.saturation as f32;
        let bright = frost.brightness as f32;
        for (sy, row) in pixels.chunks_exact_mut(sw * 4).enumerate() {
            let level = level_at(sy);
            let shown = level.max((sigma / step as f32 * level).min(1.));
            for pixel in row.as_chunks_mut::<4>().0 {
                let denom = pixel[3].max(1e-6);
                let [b, g, r] = [pixel[0] / denom, pixel[1] / denom, pixel[2] / denom];
                let alpha = pixel[3] * shown;
                let gray = r * 0.2126 + g * 0.7152 + b * 0.0722;
                let shade = |c: f32, o: f32, d: f32, t: f32| {
                    let v = (gray + (c - gray) * sat + bright).clamp(0., 1.);
                    let v = v + (o - v) * oa;
                    let v = v + (v.min(d) - v) * da;
                    (c + (v + (t - v) * ta - c) * level) * alpha
                };
                *pixel = [
                    shade(b, ob, db, tb),
                    shade(g, og, dg, tg),
                    shade(r, or, dr, tr),
                    alpha,
                ];
            }
        }
        let shaded = bytes(&pixels);
        let source = Image::new(&shaded, sw, sh, sw * 4).ok_or(Error::Geometry)?;
        let mut layer = PictureLayer::covering(box_rect.points(1.))?;
        let draw_frame = Frame {
            x: box_rect.left,
            y: box_rect.top,
            width: (sw * step) as f64,
            height: (sh * step) as f64,
        };
        layer.draw_pixels(source, draw_frame, Affine::IDENTITY, step == 1, None, None)?;
        let [tl, tr, br, bl] = shape.radii;
        let radii = [tl, tr, bl, br];
        for (i, &radius) in radii.iter().enumerate() {
            if radius > 0. && !radii[..i].contains(&radius) {
                let corners = radii.map(|r| r == radius);
                layer.keep_corners(
                    CornerClip {
                        frame: shape.rect.points(1.),
                        radius,
                        corners,
                        smooth: false,
                    },
                    Affine::IDENTITY,
                )?;
            }
        }
        if part != box_rect {
            let coverage = polygon_coverage(&[corners(part)], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&layer, 1.)?;
        Ok(true)
    }
}

pub(super) fn edges(area: &Area) -> Edges {
    Edges {
        left: area.columns.start as f64,
        top: area.rows.start as f64,
        right: area.columns.end as f64,
        bottom: area.rows.end as f64,
    }
}

fn gaussian_weights(weights: &mut Vec<f32>, last: &mut f32, s: f32) {
    if std::mem::replace(last, s) == s {
        return;
    }
    let reach = (s * 3.).ceil() as usize;
    weights.clear();
    weights.extend((0..=reach).map(|i| (-((i * i) as f32) / (2. * s * s)).exp()));
    let total = weights[0] + 2. * weights[1..].iter().sum::<f32>();
    for w in weights.iter_mut() {
        *w /= total;
    }
}

fn blur_progressive(
    pixels: &mut [f32],
    width: usize,
    height: usize,
    sigma: f32,
    level: impl Fn(usize) -> f32,
) {
    if width == 0 || height == 0 {
        return;
    }
    let max_sigma = sigma.max(0.01);
    let sigmas: Vec<f32> = (0..height)
        .map(|y| (sigma * level(y)).clamp(0.01, max_sigma))
        .collect();
    let max_reach = (max_sigma * 3.).ceil() as usize;
    let window = max_reach.saturating_mul(2).saturating_add(1).min(height);
    let row_len = width * 4;
    let mut ring = vec![0.0f32; window * row_len];
    let mut h_weights = Vec::new();
    let mut h_last = -1.0f32;
    let mut v_weights = Vec::new();
    let mut v_last = -1.0f32;
    let mut produced = 0usize;

    for y in 0..height {
        let s = sigmas[y];
        gaussian_weights(&mut v_weights, &mut v_last, s);
        let need = (y + v_weights.len() - 1).min(height - 1) + 1;
        while produced < need {
            let sy = produced;
            gaussian_weights(&mut h_weights, &mut h_last, sigmas[sy]);
            let src = &pixels[sy * row_len..(sy + 1) * row_len];
            let slot = sy % window;
            let dst = &mut ring[slot * row_len..(slot + 1) * row_len];
            let w0 = h_weights[0];
            for x in 0..width {
                let mut sum = [0.0f32; 4];
                for c in 0..4 {
                    sum[c] = src[x * 4 + c] * w0;
                }
                for (i, &w) in h_weights.iter().enumerate().skip(1) {
                    let l = x.saturating_sub(i) * 4;
                    let r = (x + i).min(width - 1) * 4;
                    for c in 0..4 {
                        sum[c] += (src[l + c] + src[r + c]) * w;
                    }
                }
                dst[x * 4..x * 4 + 4].copy_from_slice(&sum);
            }
            produced += 1;
        }
        let dst = &mut pixels[y * row_len..(y + 1) * row_len];
        let center_slot = y % window;
        let center = &ring[center_slot * row_len..(center_slot + 1) * row_len];
        let w0 = v_weights[0];
        for (out, &v) in dst.iter_mut().zip(center) {
            *out = v * w0;
        }
        for (i, &w) in v_weights.iter().enumerate().skip(1) {
            let up_slot = y.saturating_sub(i) % window;
            let dn_slot = (y + i).min(height - 1) % window;
            let up = &ring[up_slot * row_len..(up_slot + 1) * row_len];
            let dn = &ring[dn_slot * row_len..(dn_slot + 1) * row_len];
            for ((out, &a), &b) in dst.iter_mut().zip(up).zip(dn) {
                *out += (a + b) * w;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blur_progressive_ref(
        pixels: &mut [f32],
        width: usize,
        height: usize,
        sigma: f32,
        level: impl Fn(usize) -> f32,
    ) {
        let max_sigma = sigma.max(0.01);
        let mut weights = Vec::new();
        let mut last = -1.0f32;
        let mut rows = vec![0.0f32; pixels.len()];
        let row_len = width * 4;
        for y in 0..height {
            let s = (sigma * level(y)).clamp(0.01, max_sigma);
            gaussian_weights(&mut weights, &mut last, s);
            let src = &pixels[y * row_len..(y + 1) * row_len];
            let dst = &mut rows[y * row_len..(y + 1) * row_len];
            for x in 0..width {
                let mut sum = [0.0f32; 4];
                let w0 = weights[0];
                for c in 0..4 {
                    sum[c] = src[x * 4 + c] * w0;
                }
                for (i, &w) in weights.iter().enumerate().skip(1) {
                    let l = x.saturating_sub(i) * 4;
                    let r = (x + i).min(width - 1) * 4;
                    for c in 0..4 {
                        sum[c] += (src[l + c] + src[r + c]) * w;
                    }
                }
                dst[x * 4..x * 4 + 4].copy_from_slice(&sum);
            }
        }
        for y in 0..height {
            let s = (sigma * level(y)).clamp(0.01, max_sigma);
            gaussian_weights(&mut weights, &mut last, s);
            let dst = &mut pixels[y * row_len..(y + 1) * row_len];
            let center = &rows[y * row_len..(y + 1) * row_len];
            let w0 = weights[0];
            for (out, &v) in dst.iter_mut().zip(center) {
                *out = v * w0;
            }
            for (i, &w) in weights.iter().enumerate().skip(1) {
                let up = &rows[y.saturating_sub(i) * row_len..(y.saturating_sub(i) + 1) * row_len];
                let dn = &rows[(y + i).min(height - 1) * row_len..((y + i).min(height - 1) + 1) * row_len];
                for ((out, &a), &b) in dst.iter_mut().zip(up).zip(dn) {
                    *out += (a + b) * w;
                }
            }
        }
    }

    #[test]
    fn ring_buffer_matches_full_progressive_blur() {
        for (width, height, sigma) in [(7, 3, 2.0), (11, 13, 2.0), (9, 40, 2.0), (5, 25, 0.5)] {
            let input: Vec<f32> = (0..width * height * 4)
                .map(|i| ((i * 37 + 13) % 251) as f32 / 250.0)
                .collect();
            for profile in 0..3 {
                let level = |y: usize| match profile {
                    0 => y as f32 / (height.max(2) - 1) as f32,
                    1 => {
                        let t = y as f32 / (height.max(2) - 1) as f32;
                        if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 }
                    }
                    _ => 1.0,
                };
                let mut got = input.clone();
                let mut want = input.clone();
                blur_progressive(&mut got, width, height, sigma, level);
                blur_progressive_ref(&mut want, width, height, sigma, level);
                for (i, (a, b)) in got.iter().zip(want.iter()).enumerate() {
                    assert_eq!(
                        a.to_bits(),
                        b.to_bits(),
                        "mismatch at {width}x{height} sigma={sigma} profile={profile} idx={i}: {a} != {b}"
                    );
                }
            }
        }
    }
}
