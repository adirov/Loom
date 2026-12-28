use super::{Shape, Stop, corners, keep_thin, media, rect, replay::Pictures, snapped, stage};
use crate::{
    desktop::image_cache::{FrameBuckets, mix_word, straight},
    gradient::{self, Eval, Sampler, SamplerBuilder},
};
use gpui::{Bounds, RenderImage, Rgba, point};
use safer_ffi::prelude::*;
use std::{f32::consts::TAU, sync::Arc};

const MAX_SIDE: f32 = 2048.;
const MAX_IMAGE_PIXELS: u32 = 1 << 20;
const FRAME_PIXELS: u32 = 4 << 20;
const FRAME_IMAGES: usize = 128;
const CENTER_CODES_PER_TEXEL: f32 = 2.;
const CODES_PER_TEXEL: f32 = 4.;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomConic {
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    tx: f32,
    ty: f32,
    width: f32,
    height: f32,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
    clip_tl: f32,
    clip_tr: f32,
    clip_br: f32,
    clip_bl: f32,
    transformed: bool,
    opacity: f32,
}

#[cfg(feature = "desktop")]
pub(super) fn placed(p: loom_render::geometry::GradientPlacement) -> bool {
    let [cx, cy] = p.center;
    let [rx, ry] = p.radius;
    let [a, b, c, d, tx, ty] = p.local;
    let [width, height] = p.size;
    let [tl, tr, br, bl] = p.corners;
    let [clip_tl, clip_tr, clip_br, clip_bl] = p.clip;
    let r = p.area;
    loom_conic(r.x as f32, r.y as f32, r.width as f32, r.height as f32, LoomConic {
        cx, cy, rx, ry, a, b, c, d, tx, ty, width, height, tl, tr, br, bl,
        clip_tl, clip_tr, clip_br, clip_bl, opacity: p.opacity, transformed: p.transformed,
    })
}

fn texels_per_radius(stops: &[Stop]) -> f32 {
    let (mut texels, mut last) = (0_f32, None::<(f32, [f32; 4])>);
    for &(at, color) in stops {
        let color = u32::from(Rgba::from(color)).to_be_bytes().map(f32::from);
        let (from, low) = last.unwrap_or((at.clamp(0., 1.), color));
        let to = at.clamp(from, 1.);
        let opacity = low[3].max(color[3]) / 255.;
        let change = (0..3).fold((color[3] - low[3]).abs(), |most, i| most.max((color[i] - low[i]).abs() * opacity));
        if change > 0. {
            let codes = if from == 0. && to > 0. { CENTER_CODES_PER_TEXEL } else { CODES_PER_TEXEL };
            texels = texels.max(change / (to - from) / codes);
        }
        last = Some((to, color));
    }
    texels
}

fn dimensions(w: f32, h: f32) -> Option<[u32; 2]> {
    if !(w > 0. && h > 0. && w.is_finite() && h.is_finite()) {
        return None;
    }
    let scale = 1_f32
        .min(MAX_SIDE / w.max(h))
        .min((MAX_IMAGE_PIXELS as f32 / (w * h)).sqrt());
    Some([w, h].map(|side| (side * scale).floor().max(1.) as u32))
}

fn hash_conic(size: [u32; 2], geometry: [u32; 17], transformed: bool, stops: &[Stop]) -> u64 {
    let mut h = ((u64::from(size[0]) << 32) | u64::from(size[1])).wrapping_mul(0x517c_c1b7_2722_0a95);
    h = mix_word(h, u64::from(transformed));
    for word in geometry {
        h = mix_word(h, u64::from(word));
    }
    let mut previous = 0_f32;
    for &(at, color) in stops {
        previous = at.clamp(previous, 1.);
        h = mix_word(h, (u64::from(previous.to_bits()) << 32) | u64::from(u32::from(Rgba::from(color))));
    }
    h = mix_word(h, stops.len() as u64);
    h ^ (h >> 32)
}

#[derive(Eq, PartialEq)]
struct Key {
    size: [u32; 2],
    geometry: [u32; 17],
    transformed: bool,
    stops: Vec<(u32, u32)>,
}

impl Key {
    fn matches(&self, size: [u32; 2], geometry: [u32; 17], transformed: bool, stops: &[Stop]) -> bool {
        if self.size != size || self.geometry != geometry || self.transformed != transformed || self.stops.len() != stops.len() {
            return false;
        }
        let mut previous = 0_f32;
        self.stops.iter().zip(stops).all(|(&(kat, kcolor), &(at, color))| {
            previous = at.clamp(previous, 1.);
            kat == previous.to_bits() && kcolor == u32::from(Rgba::from(color))
        })
    }
}

impl LoomConic {
    fn is_radial(self) -> bool {
        self.rx > 0. && self.ry > 0.
    }

    fn texels(self, size: [u32; 2], stops: &[Stop]) -> [u32; 2] {
        if !self.is_radial() || self.transformed {
            return size;
        }
        let texels = texels_per_radius(stops);
        let radii = [self.rx / self.a.abs(), self.ry / self.d.abs()];
        std::array::from_fn(|i| size[i].min(((texels / radii[i]).ceil() as u32).saturating_add(1).max(2)))
    }

    fn stretched(self, size: [u32; 2], texels: [u32; 2]) -> (Self, [f32; 2]) {
        let [across, down] = std::array::from_fn(|i| if texels[i] < size[i] { 1. / (texels[i] - 1) as f32 } else { 0. });
        let fill = Self {
            a: self.a * (1. + across),
            tx: self.tx - 0.5 * self.a * across,
            d: self.d * (1. + down),
            ty: self.ty - 0.5 * self.d * down,
            ..self
        };
        (fill, [across, down])
    }

    fn geometry(self, angle: f32) -> [u32; 17] {
        let [width, height] = if self.transformed { [self.width, self.height] } else { [0.; 2] };
        [
            self.cx,
            self.cy,
            self.rx,
            self.ry,
            angle,
            self.a,
            self.b,
            self.c,
            self.d,
            self.tx,
            self.ty,
            width,
            height,
            self.tl,
            self.tr,
            self.br,
            self.bl,
        ]
        .map(f32::to_bits)
    }

    fn key(self, size: [u32; 2], angle: f32, stops: &[Stop]) -> Key {
        let geometry = self.geometry(angle);
        let mut previous = 0_f32;
        let stops = stops
            .iter()
            .map(|&(at, color)| {
                previous = at.clamp(previous, 1.);
                (previous.to_bits(), u32::from(Rgba::from(color)))
            })
            .collect();
        Key {
            size,
            geometry,
            transformed: self.transformed,
            stops,
        }
    }

    #[inline(always)]
    fn coverage(self, u: f32, v: f32, dx: f32, dy: f32) -> f32 {
        let r = match (u < 0.5, v < 0.5) {
            (true, true) => self.tl,
            (false, true) => self.tr,
            (false, false) => self.br,
            (true, false) => self.bl,
        };
        let x = ((u - 0.5).abs() - 0.5) * self.width + r;
        let y = ((v - 0.5).abs() - 0.5) * self.height + r;
        let distance = if x > 0. && y > 0. {
            let length = x.hypot(y);
            (length - r) * length / (x * dx).hypot(y * dy)
        } else if x > y {
            (x - r) / dx
        } else {
            (y - r) / dy
        };
        (0.5 - distance).clamp(0., 1.)
    }

    #[inline(always)]
    fn pack_covered8(
        self,
        dst: &mut [[u8; 4]; 8],
        rgba: [[f32; 8]; 4],
        u: [f32; 8],
        v: [f32; 8],
        dx: f32,
        dy: f32,
        uniform_r: bool,
        lim_x: f32,
        lim_y: f32,
    ) {
        let mut r = [self.tl; 8];
        if !uniform_r {
            for k in 0..8 {
                let top = if u[k] < 0.5 { self.tl } else { self.tr };
                let bottom = if u[k] < 0.5 { self.bl } else { self.br };
                r[k] = if v[k] < 0.5 { top } else { bottom };
            }
        }
        let mut x = [0f32; 8];
        let mut y = [0f32; 8];
        let mut solid = true;
        let mut has_corner = false;
        for k in 0..8 {
            let ex = ((u[k] - 0.5).abs() - 0.5) * self.width;
            let ey = ((v[k] - 0.5).abs() - 0.5) * self.height;
            x[k] = ex + r[k];
            y[k] = ey + r[k];
            solid &= x[k] <= 0. && y[k] <= 0. && ex <= lim_x && ey <= lim_y;
            has_corner |= x[k] > 0. && y[k] > 0.;
        }
        let alpha = if solid {
            rgba[3]
        } else {
            let cover = if has_corner {
                self.coverage8_corner(x, y, r, dx, dy)
            } else {
                let mut out = [0f32; 8];
                for k in 0..8 {
                    let distance = if x[k] > y[k] {
                        (x[k] - r[k]) / dx
                    } else {
                        (y[k] - r[k]) / dy
                    };
                    out[k] = clamp01(0.5 - distance);
                }
                out
            };
            let mut a = [0f32; 8];
            for k in 0..8 {
                a[k] = rgba[3][k] * cover[k];
            }
            a
        };
        pack_bgra8_solid(dst, [rgba[0], rgba[1], rgba[2], alpha]);
    }

    #[cold]
    #[inline(never)]
    fn coverage8_corner(self, x: [f32; 8], y: [f32; 8], r: [f32; 8], dx: f32, dy: f32) -> [f32; 8] {
        let mut out = [0f32; 8];
        for k in 0..8 {
            let distance = if x[k] > 0. && y[k] > 0. {
                let length = x[k].hypot(y[k]);
                (length - r[k]) * length / (x[k] * dx).hypot(y[k] * dy)
            } else if x[k] > y[k] {
                (x[k] - r[k]) / dx
            } else {
                (y[k] - r[k]) / dy
            };
            out[k] = clamp01(0.5 - distance);
        }
        out
    }

    fn raster(self, key: &Key, angle: f32) -> Option<Arc<RenderImage>> {
        let [width, height] = key.size;
        let mut builder = SamplerBuilder::default();
        for &(at, color) in &key.stops {
            builder.push(gradient::Stop {
                location: f32::from_bits(at),
                color: color.to_be_bytes().map(f32::from),
            });
        }
        let data = match builder.finish()? {
            Sampler::Constant(color) => self.fill_constant(key.size, color),
            Sampler::Step(eval) => self.raster_eval(key.size, angle, eval),
            Sampler::Unit(eval) => self.raster_eval(key.size, angle, eval),
            Sampler::Single(eval) => self.raster_eval(key.size, angle, eval),
            Sampler::Many(eval) => self.raster_eval(key.size, angle, eval),
        };
        straight(width, height, data)
    }

    fn fill_constant(self, size: [u32; 2], color: [f32; 4]) -> Vec<u8> {
        let [width, height] = size;
        let mut data = vec![0u8; (width * height * 4) as usize];
        if !self.transformed {
            data.as_chunks_mut::<4>().0.fill(pack_bgra(color, 1.));
            return data;
        }
        let (w, h) = (width as f32, height as f32);
        let dx = (self.a / w).hypot(self.c / h) * self.width;
        let dy = (self.b / w).hypot(self.d / h) * self.height;
        let uniform_r = self.tl == self.tr && self.tl == self.br && self.tl == self.bl;
        let (lim_x, lim_y) = coverage_limits(dx, dy);
        let rgba = [[color[0]; 8], [color[1]; 8], [color[2]; 8], [color[3]; 8]];
        let b = super::soft::round_channel(color[2]);
        let g = super::soft::round_channel(color[1]);
        let r = super::soft::round_channel(color[0]);
        let alpha = color[3];
        let rows = data.as_chunks_mut::<4>().0.chunks_exact_mut(width as usize);
        for (y, row) in rows.enumerate() {
            let sy = (y as f32 + 0.5) / h;
            let base_u = self.c * sy + self.tx;
            let base_v = self.d * sy + self.ty;
            let (chunks, rest) = row.as_chunks_mut::<8>();
            let whole = chunks.len() * 8;
            let mut x0 = 0.5_f32;
            for chunk in chunks.iter_mut() {
                let mut u = [0f32; 8];
                let mut v = [0f32; 8];
                for k in 0..8 {
                    let sx = (x0 + OFFSETS[k]) / w;
                    u[k] = self.a * sx + base_u;
                    v[k] = self.b * sx + base_v;
                }
                self.pack_covered8(chunk, rgba, u, v, dx, dy, uniform_r, lim_x, lim_y);
                x0 += 8.;
            }
            for (i, pixel) in rest.iter_mut().enumerate() {
                let sx = ((whole + i) as f32 + 0.5) / w;
                let u = self.a * sx + base_u;
                let v = self.b * sx + base_v;
                *pixel = [b, g, r, super::soft::round_channel(alpha * self.coverage(u, v, dx, dy))];
            }
        }
        data
    }

    #[cfg(test)]
    fn raster_pixels(self, size: [u32; 2], angle: f32, colors: impl FnMut(f32) -> [f32; 4]) -> Vec<u8> {
        struct FnEval<F>(F);
        impl<F: FnMut(f32) -> [f32; 4]> Eval for FnEval<F> {
            #[inline(always)]
            fn sample(&mut self, t: f32) -> [f32; 4] {
                (self.0)(t)
            }
        }
        self.raster_eval(size, angle, FnEval(colors))
    }

    fn raster_eval(self, size: [u32; 2], angle: f32, eval: impl Eval) -> Vec<u8> {
        if self.is_radial() {
            if self.transformed {
                self.fill_radial::<true>(size, eval)
            } else if self.b == 0. && self.c == 0. {
                self.fill_radial_aligned(size, eval)
            } else {
                self.fill_radial::<false>(size, eval)
            }
        } else if self.transformed {
            self.fill_conic::<true>(size, angle, eval)
        } else {
            self.fill_conic::<false>(size, angle, eval)
        }
    }

    #[inline(never)]
    fn fill_radial_aligned(
        self,
        size: [u32; 2],
        mut eval: impl Eval,
    ) -> Vec<u8> {
        let [width, height] = size;
        let (w, h) = (width as f32, height as f32);
        let inv_rx = 1. / self.rx;
        let inv_ry = 1. / self.ry;
        let step_u = (self.a / w) * inv_rx;
        let start_u = (self.a * (0.5 / w) + self.tx - self.cx) * inv_rx;
        let edge = pack_bgra(eval.sample(1.), 1.);
        let mut data = vec![0u8; (width * height * 4) as usize];
        let rows = data.as_chunks_mut::<4>().0.chunks_exact_mut(width as usize);
        let finite_step = step_u != 0. && step_u.is_finite() && start_u.is_finite();
        for (y, row) in rows.enumerate() {
            let v = self.d * ((y as f32 + 0.5) / h) + self.ty;
            let dv = (v - self.cy) * inv_ry;
            let dv2 = dv * dv;
            if dv2 >= 1. {
                row.fill(edge);
                continue;
            }
            if finite_step && dv2 < 1. {
                let max_du = (1. - dv2).sqrt();
                let t0 = (-max_du - start_u) / step_u;
                let t1 = (max_du - start_u) / step_u;
                let (f_lo, f_hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
                let lo = (f_lo.floor() - 1.).clamp(0., w) as usize;
                let hi = (f_hi.ceil() + 1.).clamp(lo as f32, w) as usize;
                row[..lo].fill(edge);
                row[hi..].fill(edge);
                let (chunks, rest) = row[lo..hi].as_chunks_mut::<8>();
                let whole = chunks.len() * 8;
                let mut x0 = lo as f32;
                for chunk in chunks.iter_mut() {
                    let mut ts = [0f32; 8];
                    for k in 0..8 {
                        let du = start_u + (x0 + OFFSETS[k]) * step_u;
                        let d2 = du * du + dv2;
                        ts[k] = if d2 >= 1. { 1. } else { d2.sqrt() };
                    }
                    pack_bgra8_solid(chunk, eval.sample8(ts));
                    x0 += 8.;
                }
                for (offset, pixel) in rest.iter_mut().enumerate() {
                    let du = start_u + (lo + whole + offset) as f32 * step_u;
                    let d2 = du * du + dv2;
                    let t = if d2 >= 1. { 1. } else { d2.sqrt() };
                    *pixel = pack_bgra(eval.sample(t), 1.);
                }
            } else {
                let (chunks, rest) = row.as_chunks_mut::<8>();
                let whole = chunks.len() * 8;
                let mut x0 = 0.5_f32;
                for chunk in chunks.iter_mut() {
                    let mut ts = [0f32; 8];
                    for k in 0..8 {
                        let sx = (x0 + OFFSETS[k]) / w;
                        let du = (self.a * sx + self.tx - self.cx) * inv_rx;
                        ts[k] = (du * du + dv2).sqrt().min(1.);
                    }
                    pack_bgra8_solid(chunk, eval.sample8(ts));
                    x0 += 8.;
                }
                for (i, pixel) in rest.iter_mut().enumerate() {
                    let sx = ((whole + i) as f32 + 0.5) / w;
                    let du = (self.a * sx + self.tx - self.cx) * inv_rx;
                    let t = (du * du + dv2).sqrt().min(1.);
                    *pixel = pack_bgra(eval.sample(t), 1.);
                }
            }
        }
        data
    }

    #[inline(never)]
    fn fill_radial<const TRANSFORMED: bool>(
        self,
        size: [u32; 2],
        mut eval: impl Eval,
    ) -> Vec<u8> {
        let [width, height] = size;
        let (w, h) = (width as f32, height as f32);
        let (dx, dy) = if TRANSFORMED {
            (
                (self.a / w).hypot(self.c / h) * self.width,
                (self.b / w).hypot(self.d / h) * self.height,
            )
        } else {
            (0., 0.)
        };
        let uniform_r = self.tl == self.tr && self.tl == self.br && self.tl == self.bl;
        let (lim_x, lim_y) = coverage_limits(dx, dy);
        let inv_rx = 1. / self.rx;
        let inv_ry = 1. / self.ry;
        let mut data = vec![0u8; (width * height * 4) as usize];
        let rows = data.as_chunks_mut::<4>().0.chunks_exact_mut(width as usize);
        for (y, row) in rows.enumerate() {
            let sy = (y as f32 + 0.5) / h;
            let base_u = self.c * sy + self.tx;
            let base_v = self.d * sy + self.ty;
            let (chunks, rest) = row.as_chunks_mut::<8>();
            let whole = chunks.len() * 8;
            let mut x0 = 0.5_f32;
            for chunk in chunks.iter_mut() {
                let mut u = [0f32; 8];
                let mut v = [0f32; 8];
                let mut ts = [0f32; 8];
                for k in 0..8 {
                    let sx = (x0 + OFFSETS[k]) / w;
                    u[k] = self.a * sx + base_u;
                    v[k] = self.b * sx + base_v;
                    let du = (u[k] - self.cx) * inv_rx;
                    let dv = (v[k] - self.cy) * inv_ry;
                    let d2 = du * du + dv * dv;
                    ts[k] = if d2 < 1. { d2.sqrt() } else { 1. };
                }
                let rgba = eval.sample8(ts);
                if TRANSFORMED {
                    self.pack_covered8(chunk, rgba, u, v, dx, dy, uniform_r, lim_x, lim_y);
                } else {
                    pack_bgra8_solid(chunk, rgba);
                }
                x0 += 8.;
            }
            for (i, pixel) in rest.iter_mut().enumerate() {
                let sx = ((whole + i) as f32 + 0.5) / w;
                let u = self.a * sx + base_u;
                let v = self.b * sx + base_v;
                let du = (u - self.cx) * inv_rx;
                let dv = (v - self.cy) * inv_ry;
                let d2 = du * du + dv * dv;
                let t = if d2 < 1. { d2.sqrt() } else { 1. };
                let cover = if TRANSFORMED { self.coverage(u, v, dx, dy) } else { 1. };
                *pixel = pack_bgra(eval.sample(t), cover);
            }
        }
        data
    }

    fn fill_conic<const TRANSFORMED: bool>(
        self,
        size: [u32; 2],
        angle: f32,
        eval: impl Eval,
    ) -> Vec<u8> {
        let angle_turns = angle / TAU;
        if angle_turns.abs() < 4_194_300. {
            self.fill_conic_inner::<TRANSFORMED, true>(size, angle_turns, eval)
        } else {
            self.fill_conic_inner::<TRANSFORMED, false>(size, angle_turns, eval)
        }
    }

    #[inline(never)]
    fn fill_conic_inner<const TRANSFORMED: bool, const SMALL_ANGLE: bool>(
        self,
        size: [u32; 2],
        angle_turns: f32,
        mut eval: impl Eval,
    ) -> Vec<u8> {
        let [width, height] = size;
        let (w, h) = (width as f32, height as f32);
        let (dx, dy) = if TRANSFORMED {
            (
                (self.a / w).hypot(self.c / h) * self.width,
                (self.b / w).hypot(self.d / h) * self.height,
            )
        } else {
            (0., 0.)
        };
        let uniform_r = self.tl == self.tr && self.tl == self.br && self.tl == self.bl;
        let (lim_x, lim_y) = coverage_limits(dx, dy);
        let zero_b = self.b.to_bits() == 0;
        let mut data = vec![0u8; (width * height * 4) as usize];
        let rows = data.as_chunks_mut::<4>().0.chunks_exact_mut(width as usize);
        for (y, row) in rows.enumerate() {
            let sy = (y as f32 + 0.5) / h;
            let base_u = self.c * sy + self.tx;
            let base_v = self.d * sy + self.ty;
            let (chunks, rest) = row.as_chunks_mut::<8>();
            let whole = chunks.len() * 8;
            let mut x0 = 0.5_f32;
            if !TRANSFORMED {
                if zero_b {
                    let y_off = (base_v + 0.) - self.cy;
                    for chunk in chunks.iter_mut() {
                        let mut turns = [0f32; 8];
                        for k in 0..8 {
                            let sx = (x0 + OFFSETS[k]) / w;
                            turns[k] = atan2_turns::<SMALL_ANGLE>(
                                y_off,
                                self.a * sx + base_u - self.cx,
                                angle_turns,
                            );
                        }
                        pack_bgra8_solid(chunk, eval.sample8(turns));
                        x0 += 8.;
                    }
                } else {
                    for chunk in chunks.iter_mut() {
                        let mut turns = [0f32; 8];
                        for k in 0..8 {
                            let sx = (x0 + OFFSETS[k]) / w;
                            turns[k] = atan2_turns::<SMALL_ANGLE>(
                                self.b * sx + base_v - self.cy,
                                self.a * sx + base_u - self.cx,
                                angle_turns,
                            );
                        }
                        pack_bgra8_solid(chunk, eval.sample8(turns));
                        x0 += 8.;
                    }
                }
                for (i, pixel) in rest.iter_mut().enumerate() {
                    let sx = ((whole + i) as f32 + 0.5) / w;
                    let t = atan2_turns::<SMALL_ANGLE>(
                        self.b * sx + base_v - self.cy,
                        self.a * sx + base_u - self.cx,
                        angle_turns,
                    );
                    *pixel = pack_bgra(eval.sample(t), 1.);
                }
            } else {
                for chunk in chunks.iter_mut() {
                    let mut u = [0f32; 8];
                    let mut v = [0f32; 8];
                    let mut turns = [0f32; 8];
                    for k in 0..8 {
                        let sx = (x0 + OFFSETS[k]) / w;
                        u[k] = self.a * sx + base_u;
                        v[k] = self.b * sx + base_v;
                        turns[k] = atan2_turns::<SMALL_ANGLE>(v[k] - self.cy, u[k] - self.cx, angle_turns);
                    }
                    let rgba = eval.sample8(turns);
                    self.pack_covered8(chunk, rgba, u, v, dx, dy, uniform_r, lim_x, lim_y);
                    x0 += 8.;
                }
                for (i, pixel) in rest.iter_mut().enumerate() {
                    let sx = ((whole + i) as f32 + 0.5) / w;
                    let u = self.a * sx + base_u;
                    let v = self.b * sx + base_v;
                    let t = atan2_turns::<SMALL_ANGLE>(v - self.cy, u - self.cx, angle_turns);
                    *pixel = pack_bgra(eval.sample(t), self.coverage(u, v, dx, dy));
                }
            }
        }
        data
    }
}

const OFFSETS: [f32; 8] = [0., 1., 2., 3., 4., 5., 6., 7.];

#[inline(always)]
fn coverage_limits(dx: f32, dy: f32) -> (f32, f32) {
    if dx > 0. && dy > 0. && dx.is_finite() && dy.is_finite() {
        (-0.6 * dx, -0.6 * dy)
    } else {
        (f32::NEG_INFINITY, f32::NEG_INFINITY)
    }
}

#[inline(always)]
fn clamp01(value: f32) -> f32 {
    let v = if value >= 0. { value } else { 0. };
    if v <= 1. { v } else { 1. }
}

#[inline(always)]
fn round_u32(x: f32) -> u32 {
    const MAGIC: f32 = 8_388_608.;
    let y = x + MAGIC;
    let n = y - MAGIC;
    (y.to_bits() & 0xff) + u32::from(x - n >= 0.5)
}

#[inline(always)]
fn pack_bgra([r, g, b, a]: [f32; 4], cover: f32) -> [u8; 4] {
    [
        super::soft::round_channel(b),
        super::soft::round_channel(g),
        super::soft::round_channel(r),
        super::soft::round_channel(a * cover),
    ]
}

#[inline(always)]
fn pack_bgra8_solid(dst: &mut [[u8; 4]; 8], [r, g, b, a]: [[f32; 8]; 4]) {
    let mut out = [0u32; 8];
    for i in 0..8 {
        out[i] = round_u32(b[i])
            | (round_u32(g[i]) << 8)
            | (round_u32(r[i]) << 16)
            | (round_u32(a[i]) << 24);
    }
    for i in 0..8 {
        dst[i] = out[i].to_le_bytes();
    }
}

#[inline(always)]
fn floor_f32<const SMALL: bool>(x: f32) -> f32 {
    if cfg!(target_arch = "aarch64") {
        return x.floor();
    }
    if SMALL {
        const BIAS: f32 = 12_582_912.;
        let near = (x + BIAS) - BIAS;
        return near - if near > x { 1. } else { 0. };
    }
    const WHOLE: f32 = 8_388_608.;
    let near = ((x.abs() + WHOLE) - WHOLE).copysign(x);
    let down = near - if near > x { 1. } else { 0. };
    if x.abs() < WHOLE { down } else { x }
}

#[inline(always)]
fn atan2_turns<const SMALL_ANGLE: bool>(y: f32, x: f32, angle_turns: f32) -> f32 {
    let ax = x.abs();
    let ay = y.abs();
    let swap = ay > ax;
    let hi = if swap { ay } else { ax };
    let lo = if swap { ax } else { ay };
    let z = if hi > 0. { lo / hi } else { 0. };
    let u = z * z;
    let p = (((((1.217_273_3e-3_f32 * u - 5.786_942_3e-3_f32) * u + 1.322_998_6e-2_f32) * u
        - 2.140_294e-2_f32)
        * u
        + 3.162_733_4e-2_f32)
        * u
        - 5.303_946_4e-2_f32)
        * u
        + 1.591_548_2e-1_f32;
    let mut a = z * p;
    if swap {
        a = 0.25 - a;
    }
    if x < 0. {
        a = 0.5 - a;
    }
    if y < 0. {
        a = -a;
    }
    let t = a - angle_turns;
    t - floor_f32::<SMALL_ANGLE>(t)
}

struct Entry {
    key: Key,
    image: Arc<RenderImage>,
}

#[derive(Default)]
pub(super) struct Cache {
    entries: FrameBuckets<Entry>,
    current_len: usize,
    pixels: u32,
}

impl Cache {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    fn get(
        &mut self,
        fill: LoomConic,
        size: [u32; 2],
        angle: f32,
        stops: &[Stop],
    ) -> Option<Arc<RenderImage>> {
        let geometry = fill.geometry(angle);
        let hash = hash_conic(size, geometry, fill.transformed, stops);
        let pixels = size[0] * size[1];
        if let Some((entry, painted)) = self
            .entries
            .find_mut(hash, |entry| entry.key.matches(size, geometry, fill.transformed, stops))
        {
            if !*painted {
                if self.current_len >= FRAME_IMAGES || self.pixels + pixels > FRAME_PIXELS {
                    return None;
                }
                *painted = true;
                self.current_len += 1;
                self.pixels += pixels;
            }
            return Some(entry.image.clone());
        }
        if self.current_len >= FRAME_IMAGES || self.pixels + pixels > FRAME_PIXELS {
            return None;
        }
        let key = fill.key(size, angle, stops);
        let image = fill.raster(&key, angle)?;
        self.entries.insert(hash, Entry { key, image: image.clone() });
        self.current_len += 1;
        self.pixels += pixels;
        Some(image)
    }

    pub(super) fn holds(&self, data: &Arc<RenderImage>) -> bool {
        self.entries.any_painted(|entry| Arc::ptr_eq(&entry.image, data))
    }

    pub(super) fn keep(&mut self, pictures: &Pictures) {
        self.entries.keep(|entry| pictures.contains(&entry.image.id));
    }

    pub(super) fn sweep(&mut self, mut retire: impl FnMut(Arc<RenderImage>)) {
        self.entries.sweep(|removed| retire(removed.image));
        self.current_len = 0;
        self.pixels = 0;
    }
}

#[ffi_export]
pub fn loom_conic(x: f32, y: f32, w: f32, h: f32, fill: LoomConic) -> bool {
    stage(|s| {
        let bounds = keep_thin(rect(x, y, w, h), s.scale);
        let width = snapped(bounds.right(), s.scale) - snapped(bounds.left(), s.scale);
        let height = snapped(bounds.bottom(), s.scale) - snapped(bounds.top(), s.scale);
        let count = s.stops.len();
        let mut drawn = true;
        if s.visible_clip(Some(bounds)).is_some()
            && count > 0
            && let Some(size) = dimensions(width, height)
        {
            let texels = fill.texels(size, &s.stops);
            let (shown, [across, down]) = fill.stretched(size, texels);
            if let Some(data) = s.conics.get(shown, texels, s.angle, &s.stops) {
                let radii = corners(fill.clip_tl, fill.clip_tr, fill.clip_br, fill.clip_bl);
                let (x, y) = (bounds.size.width * across, bounds.size.height * down);
                let draw = media::Draw {
                    image: Bounds::new(point(bounds.left() - x * 0.5, bounds.top() - y * 0.5), gpui::size(bounds.size.width + x, bounds.size.height + y)),
                    opacity: fill.opacity.clamp(0., 1.),
                    ..media::Draw::fitted(bounds, radii.clamp_radii_for_quad_size(bounds.size), data)
                };
                s.push(Some(bounds), Shape::Image(draw));
            } else {
                drawn = false;
            }
        }
        s.clear_stops(count);
        drawn
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::stage::{
        begin, end, loom_clip_push, loom_gradient, loom_gradient_stop, reset,
    };
    use gpui::rgba;
    use std::f32::consts::FRAC_PI_2;

    fn centered() -> LoomConic {
        LoomConic {
            cx: 0.5,
            cy: 0.5,
            a: 1.,
            d: 1.,
            width: 5.,
            height: 3.,
            opacity: 1.,
            ..Default::default()
        }
    }

    fn stops() -> [Stop; 2] {
        [(0., rgba(0xff000080).into()), (1., rgba(0x0000ff80).into())]
    }

    #[test]
    fn rounds_bgra_channels_at_half_boundaries() {
        let rgba = [0.5_f32.next_down(), 0.5, 254.5, 127.5];
        let bytes = centered().raster_pixels([1, 1], 0., |_| rgba);
        assert_eq!(bytes, [255, 1, 0, 128]);
    }

    #[test]
    fn two_endpoint_gradients_match_general_interpolation() {
        let stops = [
            (0., rgba(0xff00177f).into()),
            (1., rgba(0x24f5b0d1).into()),
        ];
        for size in [[1, 1], [17, 15], [37, 19], [73, 61]] {
            let mut fill = centered();
            for transformed in [false, true] {
                fill.transformed = transformed;
                if transformed {
                    fill.a = -0.75;
                    fill.b = 0.25;
                    fill.c = 0.3;
                    fill.d = 0.85;
                    fill.tx = 0.9;
                    fill.tl = 3.;
                    fill.br = 5.;
                    fill.width = size[0] as f32;
                    fill.height = size[1] as f32;
                }
                for angle in [0., FRAC_PI_2, -FRAC_PI_2, TAU, -TAU, 27., f32::NAN] {
                    let key = fill.key(size, angle, &stops);
                    let colors: Vec<_> = key.stops.iter().map(|&(at, color)| gradient::Stop {
                        location: f32::from_bits(at),
                        color: color.to_be_bytes().map(f32::from),
                    }).collect();
                    let expected = fill.raster_pixels(size, angle, |t| gradient::reference_interpolate(&colors, t));
                    let image = fill.raster(&key, angle).unwrap();
                    assert_eq!(image.as_bytes(0).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn multiple_stops_match_general_interpolation_across_turns_and_hard_edges() {
        let red = rgba(0xff00007f).into();
        let blue = rgba(0x0000ffff).into();
        let clear = rgba(0x43210000).into();
        let size = [37, 25];
        for stops in [
            &[(0., red), (0.5, clear), (1., blue)][..],
            &[(0.125, red), (0.5, blue), (0.5, clear), (0.875, red)],
            &[(0., clear), (0., blue), (0.25, red), (1., blue), (1., clear)],
        ] {
            for angle in [0., FRAC_PI_2, -FRAC_PI_2, 27., f32::NAN] {
                let fill = centered();
                let key = fill.key(size, angle, stops);
                let colors: Vec<_> = key.stops.iter().map(|&(at, color)| gradient::Stop {
                    location: f32::from_bits(at),
                    color: color.to_be_bytes().map(f32::from),
                }).collect();
                let expected = fill.raster_pixels(size, angle, |t| gradient::reference_interpolate(&colors, t));
                let image = fill.raster(&key, angle).unwrap();
                assert_eq!(image.as_bytes(0).unwrap(), expected);
            }
        }
    }

    #[test]
    fn starts_on_the_right_and_turns_clockwise_in_unit_coordinates() {
        let mut cache = Cache::default();
        let image = cache.get(centered(), [5, 3], 0., &stops()).unwrap();
        let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
        assert_eq!(pixels[9], [0, 0, 255, 128]);
        assert_eq!(pixels[12], [64, 0, 191, 128]);
        assert_eq!(pixels[5], [128, 0, 128, 128]);
        assert_eq!(pixels[2], [191, 0, 64, 128]);
        assert_eq!(pixels[14], [28, 0, 227, 128]);
        assert!(pixels.iter().all(|p| p[3] == 128));
        let turned = cache.get(centered(), [5, 3], FRAC_PI_2, &stops()).unwrap();
        assert_eq!(&turned.as_bytes(0).unwrap()[48..52], &pixels[9]);
    }

    #[test]
    fn a_radial_fill_grows_from_its_center_and_ends_at_its_radii() {
        let mut cache = Cache::default();
        let mut fill = centered();
        (fill.rx, fill.ry) = (0.5, 1. / 3.);
        let image = cache.get(fill, [5, 3], 0., &stops()).unwrap();
        let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
        assert_eq!(pixels[7], [0, 0, 255, 128]);
        assert_eq!(pixels[6], [102, 0, 153, 128]);
        assert_eq!(pixels[8], pixels[6]);
        for edge in [0, 2, 4, 10, 12, 14] {
            assert_eq!(pixels[edge], [255, 0, 0, 128]);
        }
        assert_eq!(cache.current_len, 1);
        cache.get(centered(), [5, 3], 0., &stops()).unwrap();
        assert_eq!(cache.current_len, 2);
    }

    #[test]
    fn transformed_fill_keeps_its_own_corners_and_hard_stops() {
        let mut cache = Cache::default();
        let mut fill = centered();
        fill.a = -1.;
        fill.tx = 1.;
        fill.tl = 6.;
        fill.width = 15.;
        fill.height = 15.;
        fill.transformed = true;
        let [(a, red), (b, blue)] = stops();
        let stops = [(a, red), (0.5, red), (0.5, blue), (b, blue)];
        let image = cache.get(fill, [15, 15], 0., &stops).unwrap();
        let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
        assert_eq!(pixels[14][3], 0);
        assert_eq!(pixels[0], [255, 0, 0, 128]);
        assert_eq!(pixels[7 * 15], [0, 0, 255, 128]);
        assert_eq!(pixels[7 * 15 + 14], [255, 0, 0, 128]);
    }

    #[test]
    fn a_quarter_turn_keeps_the_parent_clip_in_screen_coordinates() {
        reset();
        let bounds = rect(0., 0., 100., 100.);
        begin(bounds, 1.);
        let mut fill = LoomConic {
            a: 0.,
            b: -1.,
            c: 1.,
            d: 0.,
            ty: 1.,
            width: 100.,
            height: 100.,
            transformed: true,
            ..centered()
        };
        for radius in [0., 24.] {
            fill.clip_tl = radius;
            fill.clip_tr = radius;
            fill.clip_br = radius;
            fill.clip_bl = radius;
            loom_gradient(0.);
            loom_gradient_stop(0., 0xff0000ff);
            loom_gradient_stop(1., 0x0000ffff);
            assert!(loom_conic(0., 0., 100., 100., fill));
        }
        let scene = end();
        stage(|s| {
            assert_eq!(s.conics.current_len, 1);
            let data = &s.conics.entries.first().unwrap().image;
            assert_eq!(data.as_bytes(0).unwrap()[3], 255);
            let clip = corners(24., 24., 24., 24.);
            assert!(
                scene.items()[1].shape
                    == Shape::Image(media::Draw::fitted(bounds, clip, data.clone()))
            );
            assert!(scene.items()[0].shape != scene.items()[1].shape);
        });
        reset();
    }

    #[test]
    fn clipped_draws_keep_their_scale_and_only_live_tiles_are_retained() {
        let frame = |x: f32, scale| {
            begin(rect(0., 0., 80., 60.), scale);
            loom_clip_push(0., 0., 20., 10.);
            loom_gradient(0.);
            for (at, color) in stops() {
                loom_gradient_stop(at, u32::from(Rgba::from(color)));
            }
            assert!(loom_conic(x, 0., 40., 20., centered()));
            let scene = end();
            let mut dropped = 0;
            stage(|s| {
                assert!(s.stops.is_empty());
                s.conics.sweep(|_| dropped += 1);
            });
            (scene, dropped)
        };
        reset();
        let (first, _) = frame(0., 1.25);
        assert_eq!(first.len(), 1);
        assert_eq!(first.items()[0].clip, rect(0., 0., 20., 10.));
        stage(|s| assert_eq!(s.conics.entries.first().unwrap().key.size, [50, 25]));
        assert!(frame(0., 1.25).0 == first);
        let (second, dropped) = frame(0., 2.);
        assert!(first != second);
        assert_eq!(dropped, 1);
        let (none, dropped) = frame(35., 2.);
        assert_eq!(none.len(), 0);
        assert_eq!(dropped, 1);
        drop(frame(0., 1.));
        let image = stage(|s| Arc::downgrade(&s.conics.entries.first().unwrap().image));
        reset();
        assert!(image.upgrade().is_none());
    }

    #[test]
    fn bounds_work_even_when_the_frame_contains_many_distinct_fills() {
        assert_eq!(dimensions(1e6, 1e6), Some([1024, 1024]));
        assert_eq!(dimensions(1e6, 1.), Some([2048, 1]));
        assert_eq!(dimensions(f32::INFINITY, 1.), None);
        assert_eq!(dimensions(1., 0.), None);
        let mut cache = Cache {
            pixels: FRAME_PIXELS - 15,
            ..Default::default()
        };
        let entry = |cache: &mut Cache, fill| cache.get(fill, [5, 3], 0., &stops());
        let first = entry(&mut cache, centered()).unwrap();
        assert!(Arc::ptr_eq(&first, &entry(&mut cache, centered()).unwrap()));
        assert!(
            entry(
                &mut cache,
                LoomConic {
                    cy: 0.,
                    ..centered()
                }
            )
            .is_none()
        );
        assert!(
            cache
                .get(centered(), [5, 3], 0., &[stops()[0]; 2])
                .is_none()
        );
    }

    fn ref_fill(
        fill: LoomConic,
        size: [u32; 2],
        angle: f32,
        stops: &[gradient::Stop],
    ) -> Vec<u8> {
        let [width, height] = size;
        let (w, h) = (width as f32, height as f32);
        let dx = (fill.a / w).hypot(fill.c / h) * fill.width;
        let dy = (fill.b / w).hypot(fill.d / h) * fill.height;
        let mut data = Vec::with_capacity((width * height * 4) as usize);
        let radial = fill.rx > 0. && fill.ry > 0.;
        for y in 0..height {
            let sy = (y as f32 + 0.5) / h;
            for x in 0..width {
                let sx = (x as f32 + 0.5) / w;
                let u = fill.a * sx + fill.c * sy + fill.tx;
                let v = fill.b * sx + fill.d * sy + fill.ty;
                let t = if radial {
                    ((u - fill.cx) / fill.rx).hypot((v - fill.cy) / fill.ry).min(1.)
                } else {
                    let direction = f64::from(v - fill.cy).atan2(f64::from(u - fill.cx)) as f32;
                    (direction - angle).rem_euclid(TAU) / TAU
                };
                let [r, g, b, a] = gradient::reference_interpolate(stops, t);
                let cover = if fill.transformed { fill.coverage(u, v, dx, dy) } else { 1. };
                data.extend_from_slice(&[b, g, r, a * cover].map(super::super::soft::round_channel));
            }
        }
        data
    }

    #[test]
    fn conic_and_radial_match_exact_reference() {
        let multi = [
            (0., rgba(0xff2244cc).into()),
            (0.35, rgba(0x22cc88ff).into()),
            (0.7, rgba(0x3366ffff).into()),
            (1., rgba(0xffcc00aa).into()),
        ];
        for size in [[64, 48], [97, 73]] {
            for (rx, ry) in [(0., 0.), (0.4, 0.35)] {
                for transformed in [false, true] {
                    let mut fill = centered();
                    fill.rx = rx;
                    fill.ry = ry;
                    fill.transformed = transformed;
                    if transformed {
                        fill.a = 0.8;
                        fill.b = -0.3;
                        fill.c = 0.25;
                        fill.d = 0.9;
                        fill.tx = 0.05;
                        fill.ty = 0.1;
                        fill.tl = 8.;
                        fill.br = 12.;
                        fill.width = size[0] as f32;
                        fill.height = size[1] as f32;
                    }
                    for angle in [0., 0.7, -1.2, 2.5] {
                        let key = fill.key(size, angle, &multi);
                        let colors: Vec<_> = key
                            .stops
                            .iter()
                            .map(|&(at, color)| gradient::Stop {
                                location: f32::from_bits(at),
                                color: color.to_be_bytes().map(f32::from),
                            })
                            .collect();
                        let got = fill.raster(&key, angle).unwrap();
                        let expected = ref_fill(fill, size, angle, &colors);
                        let max_diff = got
                            .as_bytes(0)
                            .unwrap()
                            .iter()
                            .zip(&expected)
                            .map(|(&a, &b)| a.abs_diff(b))
                            .max()
                            .unwrap_or(0);
                        assert!(max_diff <= 1, "max_diff={max_diff} size={size:?} rx={rx} transformed={transformed} angle={angle}");
                    }
                }
            }
        }
    }

    fn gap(fill: LoomConic, size: [u32; 2], angle: f32, stops: &[Stop]) -> u8 {
        let key = fill.key(size, angle, stops);
        let colors: Vec<_> = key
            .stops
            .iter()
            .map(|&(at, color)| gradient::Stop { location: f32::from_bits(at), color: color.to_be_bytes().map(f32::from) })
            .collect();
        let drawn = fill.raster(&key, angle).unwrap();
        drawn.as_bytes(0).unwrap().iter().zip(&ref_fill(fill, size, angle, &colors)).map(|(&a, &b)| a.abs_diff(b)).max().unwrap()
    }

    #[test]
    fn hard_edges_through_the_center_stay_on_their_pixel() {
        let (red, blue) = (rgba(0xff0000ff).into(), rgba(0x0000ffff).into());
        let quarters = [(0., red), (0.25, red), (0.25, blue), (0.5, blue), (0.5, red), (0.75, red), (0.75, blue), (1., blue)];
        for size in [[33, 33], [255, 101], [1021, 511]] {
            assert_eq!(gap(centered(), size, 0., &quarters), 0, "{size:?}");
        }
    }

    #[test]
    fn a_radius_far_beyond_the_picture_keeps_the_first_color() {
        let stops = [(0., rgba(0xff0000ff).into()), (0.5, rgba(0x00ff00ff).into()), (1., rgba(0x0000ffff).into())];
        for rx in [1e10, 1e20, 1e30, f32::MAX] {
            let fill = LoomConic { rx, ry: 1e6, ..centered() };
            assert_eq!(gap(fill, [40, 24], 0., &stops), 0, "{rx}");
        }
    }

    fn glow() -> LoomConic {
        LoomConic { rx: 0.5, ry: 0.5, ..centered() }
    }

    fn fades() -> Vec<Vec<Stop>> {
        let fade = |stops: &[(f32, u32)]| stops.iter().map(|&(at, color)| (at, rgba(color).into())).collect();
        vec![
            fade(&[(0., 0xffffffff), (1., 0x000000ff)]),
            fade(&[(0., 0xffffffff), (1., 0x00000000)]),
            fade(&[(0., 0xffffffff), (0.78, 0xffffffff), (1., 0x00000000)]),
            fade(&[(0., 0xff0000ff), (0.45, 0x00ff00ff), (1., 0x0000ffc0)]),
            fade(&[(0.2, 0x7b66ff40), (1., 0x36228cff)]),
        ]
    }

    fn premultiplied(bytes: &[u8]) -> Vec<[f32; 4]> {
        bytes.as_chunks::<4>().0.iter().map(|pixel| pixel.map(f32::from)).collect()
    }

    fn enlarged(texels: &[[f32; 4]], [across, down]: [u32; 2], size: [u32; 2]) -> Vec<[f32; 4]> {
        let place = |at: u32, side: u32, texels: u32| {
            let at = (at as f32 + 0.5) / side as f32 * (texels - 1) as f32;
            (at as u32, at.fract())
        };
        let mut pixels = Vec::new();
        for y in 0..size[1] {
            let (row, low) = place(y, size[1], down);
            for x in 0..size[0] {
                let (column, right) = place(x, size[0], across);
                let texel = |x: u32, y: u32| texels[(y.min(down - 1) * across + x.min(across - 1)) as usize];
                let corners = [texel(column, row), texel(column + 1, row), texel(column, row + 1), texel(column + 1, row + 1)];
                pixels.push(std::array::from_fn(|i| {
                    let [a, b, c, d] = corners.map(|corner| corner[i]);
                    (a + (b - a) * right) * (1. - low) + (c + (d - c) * right) * low
                }));
            }
        }
        pixels
    }

    #[test]
    fn a_large_soft_gradient_needs_few_texels_and_keeps_its_colors() {
        let size = [900, 640];
        for (index, stops) in fades().iter().enumerate() {
            for fill in [glow(), LoomConic { cx: 0.1, cy: 0.2, rx: 0.8, ry: 0.7, ..glow() }] {
                let texels = fill.texels(size, stops);
                assert!(texels[0] < size[0] && texels[0] * texels[1] * 3 < size[0] * size[1] * 2, "{index} {texels:?}");
                let (shown, _) = fill.stretched(size, texels);
                let small = shown.raster(&shown.key(texels, 0., stops), 0.).unwrap();
                let whole = fill.raster(&fill.key(size, 0., stops), 0.).unwrap();
                let drawn = enlarged(&premultiplied(small.as_bytes(0).unwrap()), texels, size);
                let exact = premultiplied(whole.as_bytes(0).unwrap());
                let furthest = drawn.iter().flatten().zip(exact.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
                assert!(furthest <= 3., "{index}: {furthest}");
            }
        }
    }

    #[test]
    fn small_turned_and_hard_edged_gradients_keep_every_pixel() {
        let soft = &fades()[0];
        assert_eq!(glow().texels([120, 90], soft), [120, 90]);
        assert_eq!(LoomConic { transformed: true, ..glow() }.texels([900, 640], soft), [900, 640]);
        assert_eq!(centered().texels([900, 640], soft), [900, 640]);
        let (red, blue) = (rgba(0xff0000ff).into(), rgba(0x0000ffff).into());
        assert_eq!(glow().texels([900, 640], &[(0., red), (0.5, red), (0.5, blue), (1., blue)]), [900, 640]);
        assert_eq!(glow().texels([900, 640], &[(0., red), (1., red)]), [2, 2]);
        assert_eq!(glow().stretched([900, 640], [900, 640]).1, [0., 0.]);
    }

    #[test]
    fn one_picture_serves_a_gradient_that_moves_grows_and_fades() {
        reset();
        let frame = |x: f32, side: f32, opacity: f32| {
            begin(rect(0., 0., 2000., 2000.), 2.);
            loom_gradient(0.);
            loom_gradient_stop(0., 0xffffffff);
            loom_gradient_stop(1., 0x1060c0ff);
            assert!(loom_conic(x, 10., side, side * 0.7, LoomConic { width: side, height: side * 0.7, opacity, ..glow() }));
            let scene = end();
            stage(|s| s.conics.sweep(|_| {}));
            let Shape::Image(draw) = &scene.items()[0].shape else { panic!() };
            (draw.data.clone(), draw.bounds, draw.image, draw.opacity)
        };
        let (first, ..) = frame(0., 400., 1.);
        let [across, down] = [first.size(0).width.0, first.size(0).height.0];
        assert!(across * down < 1 << 16, "{across} {down}");
        for step in 1..30 {
            let (step, side) = (step as f32, 400. + step as f32 * 11.3);
            let (data, bounds, image, opacity) = frame(step * 3.7, side, 1. / step);
            assert!(Arc::ptr_eq(&first, &data), "{step}");
            assert_eq!((bounds, opacity), (rect(step * 3.7, 10., side, side * 0.7), 1. / step));
            assert!((f32::from(image.size.width) - side * across as f32 / (across - 1) as f32).abs() < 0.01);
            assert!((f32::from(bounds.left() - image.left()) - side * 0.5 / (across - 1) as f32).abs() < 0.01);
        }
        reset();
    }

    fn old_round_channel(value: f32) -> u8 {
        if value < 0.5 { 0 } else { (value + 0.5) as u8 }
    }

    fn old_pack_bgra([r, g, b, a]: [f32; 4], cover: f32) -> [u8; 4] {
        [b, g, r, a * cover].map(old_round_channel)
    }

    fn old_atan2_turns(y: f32, x: f32, angle_turns: f32) -> f32 {
        let ax = x.abs();
        let ay = y.abs();
        let hi = ax.max(ay);
        let lo = ax.min(ay);
        let z = if hi > 0. { lo / hi } else { 0. };
        let u = z * z;
        let p = (((((1.217_273_3e-3_f32 * u - 5.786_942_3e-3_f32) * u + 1.322_998_6e-2_f32) * u
            - 2.140_294e-2_f32)
            * u
            + 3.162_733_4e-2_f32)
            * u
            - 5.303_946_4e-2_f32)
            * u
            + 1.591_548_2e-1_f32;
        let mut a = z * p;
        if ay > ax {
            a = 0.25 - a;
        }
        if x < 0. {
            a = 0.5 - a;
        }
        if y < 0. {
            a = -a;
        }
        let t = a - angle_turns;
        t - t.floor()
    }

    fn old_raster_bytes(fill: LoomConic, size: [u32; 2], angle: f32, stops: &[gradient::Stop]) -> Vec<u8> {
        let [width, height] = size;
        let (w, h) = (width as f32, height as f32);
        let dx = (fill.a / w).hypot(fill.c / h) * fill.width;
        let dy = (fill.b / w).hypot(fill.d / h) * fill.height;
        let mut data = vec![0u8; (width * height * 4) as usize];
        let rows = data.as_chunks_mut::<4>().0.chunks_exact_mut(width as usize);
        if fill.is_radial() {
            let inv_rx = 1. / fill.rx;
            let inv_ry = 1. / fill.ry;
            if !fill.transformed && fill.b == 0. && fill.c == 0. {
                let step_u = (fill.a / w) * inv_rx;
                let start_u = (fill.a * (0.5 / w) + fill.tx - fill.cx) * inv_rx;
                let edge = old_pack_bgra(gradient::reference_interpolate(stops, 1.), 1.);
                let finite_step = step_u != 0. && step_u.is_finite() && start_u.is_finite();
                for (y, row) in rows.enumerate() {
                    let v = fill.d * ((y as f32 + 0.5) / h) + fill.ty;
                    let dv = (v - fill.cy) * inv_ry;
                    let dv2 = dv * dv;
                    if dv2 >= 1. {
                        row.fill(edge);
                        continue;
                    }
                    if finite_step {
                        let max_du = (1. - dv2).sqrt();
                        let t0 = (-max_du - start_u) / step_u;
                        let t1 = (max_du - start_u) / step_u;
                        let (f_lo, f_hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
                        let lo = (f_lo.floor() - 1.).clamp(0., w) as usize;
                        let hi = (f_hi.ceil() + 1.).clamp(lo as f32, w) as usize;
                        row[..lo].fill(edge);
                        row[hi..].fill(edge);
                        for (offset, pixel) in row[lo..hi].iter_mut().enumerate() {
                            let du = start_u + (lo + offset) as f32 * step_u;
                            let d2 = du * du + dv2;
                            let t = if d2 >= 1. { 1. } else { d2.sqrt() };
                            *pixel = old_pack_bgra(gradient::reference_interpolate(stops, t), 1.);
                        }
                    } else {
                        for (x, pixel) in row.iter_mut().enumerate() {
                            let sx = (x as f32 + 0.5) / w;
                            let du = (fill.a * sx + fill.tx - fill.cx) * inv_rx;
                            let t = (du * du + dv2).sqrt().min(1.);
                            *pixel = old_pack_bgra(gradient::reference_interpolate(stops, t), 1.);
                        }
                    }
                }
            } else {
                for (y, row) in rows.enumerate() {
                    let sy = (y as f32 + 0.5) / h;
                    let base_u = fill.c * sy + fill.tx;
                    let base_v = fill.d * sy + fill.ty;
                    for (x, pixel) in row.iter_mut().enumerate() {
                        let sx = (x as f32 + 0.5) / w;
                        let u = fill.a * sx + base_u;
                        let v = fill.b * sx + base_v;
                        let du = (u - fill.cx) * inv_rx;
                        let dv = (v - fill.cy) * inv_ry;
                        let d2 = du * du + dv * dv;
                        let t = if d2 < 1. { d2.sqrt() } else { 1. };
                        let cover = if fill.transformed { fill.coverage(u, v, dx, dy) } else { 1. };
                        *pixel = old_pack_bgra(gradient::reference_interpolate(stops, t), cover);
                    }
                }
            }
        } else {
            let angle_turns = angle / TAU;
            for (y, row) in rows.enumerate() {
                let sy = (y as f32 + 0.5) / h;
                let base_u = fill.c * sy + fill.tx;
                let base_v = fill.d * sy + fill.ty;
                for (x, pixel) in row.iter_mut().enumerate() {
                    let sx = (x as f32 + 0.5) / w;
                    let u = fill.a * sx + base_u;
                    let v = fill.b * sx + base_v;
                    let t = old_atan2_turns(v - fill.cy, u - fill.cx, angle_turns);
                    let cover = if fill.transformed { fill.coverage(u, v, dx, dy) } else { 1. };
                    *pixel = old_pack_bgra(gradient::reference_interpolate(stops, t), cover);
                }
            }
        }
        data
    }

    #[test]
    fn round_u32_matches_round_channel_at_every_half_boundary() {
        for channel in 0..=254 {
            let half = channel as f32 + 0.5;
            for offset in -64..=64 {
                let value = f32::from_bits(half.to_bits().wrapping_add_signed(offset));
                assert_eq!(round_u32(value), u32::from(super::super::soft::round_channel(value)));
                assert_eq!(round_u32(value), u32::from(old_round_channel(value)));
            }
        }
        for value in [0., -0., f32::from_bits(1), f32::MIN_POSITIVE, 255.0_f32.next_down(), 255.] {
            assert_eq!(round_u32(value), u32::from(super::super::soft::round_channel(value)));
            assert_eq!(round_u32(value), u32::from(old_round_channel(value)));
        }
    }

    #[test]
    fn floor_f32_matches_standard_floor_bit_for_bit() {
        let edges = [
            0., 0.5, 1., 1.5, 2.5, 4_194_303., 4_194_303.5, 4_194_304., 8_388_607.5, 8_388_608.,
            8_388_609., 1e30, f32::INFINITY, f32::MIN_POSITIVE, f32::from_bits(1),
        ];
        let near = edges
            .iter()
            .flat_map(|x: &f32| [x.to_bits().saturating_sub(1), x.to_bits(), x.to_bits() + 1]);
        for bits in near
            .chain((0..1u32 << 31).step_by(262_139))
            .flat_map(|b| [b, b | (1 << 31)])
        {
            let x = f32::from_bits(bits);
            let want = x.floor();
            let got = floor_f32::<false>(x);
            assert!(
                got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(),
                "general {x:e}: got={got:e} want={want:e}"
            );
            if x.is_finite() && x.abs() <= 4_194_303.5 {
                let small = floor_f32::<true>(x);
                assert_eq!(small, want, "small {x:e}: got={small:e} want={want:e}");
            }
        }
    }

    #[test]
    fn raster_matches_old_scalar_computation_bit_for_bit() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn unit(&mut self) -> f32 {
                (self.next() & 0xffff) as f32 / 65535.
            }
        }
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let sizes = [[1, 1], [7, 5], [8, 8], [9, 13], [17, 15], [33, 29], [64, 48], [97, 73]];
        let angles = [0., -FRAC_PI_2, FRAC_PI_2, 0.73, -2.19, 27., -123.456, 3e7, f32::NAN];
        for case in 0..48 {
            let size = sizes[case % sizes.len()];
            let angle = angles[case % angles.len()];
            let radial = case % 3 == 0;
            let transformed = case % 2 == 1;
            let stop_count = [1, 2, 2, 3, 5, 8][case % 6];
            let mut raw_stops = Vec::with_capacity(stop_count);
            if stop_count == 5 && case % 12 < 6 {
                for i in 0..5 {
                    let c = rng.next() as u32;
                    raw_stops.push((i as f32 * 0.25, rgba(c).into()));
                }
            } else if stop_count == 2 && case % 4 == 0 {
                raw_stops.push((0.5, rgba(rng.next() as u32).into()));
                raw_stops.push((0.5, rgba(rng.next() as u32).into()));
            } else {
                let mut locs: Vec<f32> = (0..stop_count).map(|_| rng.unit()).collect();
                locs.sort_by(f32::total_cmp);
                if stop_count >= 2 && case % 5 == 0 {
                    locs[0] = 0.;
                    locs[stop_count - 1] = 1.;
                }
                if stop_count >= 4 && case % 7 == 0 {
                    locs[2] = locs[1];
                }
                let same_color = case % 16 == 0;
                let base_color = rng.next() as u32;
                for loc in locs {
                    let c = if same_color { base_color } else { rng.next() as u32 };
                    raw_stops.push((loc, rgba(c).into()));
                }
            }
            let theta = rng.unit() * TAU;
            let (s, c) = theta.sin_cos();
            let mut fill = LoomConic {
                cx: 0.1 + rng.unit() * 0.8,
                cy: 0.1 + rng.unit() * 0.8,
                rx: if radial { 0.15 + rng.unit() * 0.7 } else { 0. },
                ry: if radial { 0.15 + rng.unit() * 0.7 } else { 0. },
                a: if transformed { c * (0.7 + rng.unit() * 0.6) } else { 1. },
                b: if transformed { s * (0.7 + rng.unit() * 0.6) } else if case % 9 == 0 { 0.2 } else { 0. },
                c: if transformed { -s * (0.7 + rng.unit() * 0.6) } else if case % 9 == 0 { -0.15 } else { 0. },
                d: if transformed { c * (0.7 + rng.unit() * 0.6) } else { 1. },
                tx: if transformed { rng.unit() - 0.5 } else { 0. },
                ty: if transformed { rng.unit() - 0.5 } else { 0. },
                width: size[0] as f32,
                height: size[1] as f32,
                tl: if transformed && case % 4 == 1 { rng.unit() * 12. } else { 0. },
                tr: if transformed && case % 4 == 1 { rng.unit() * 12. } else { 0. },
                br: if transformed && case % 4 == 1 { rng.unit() * 12. } else { 0. },
                bl: if transformed && case % 4 == 1 { rng.unit() * 12. } else { 0. },
                transformed,
                opacity: 1.,
                ..Default::default()
            };
            if radial && !transformed && case % 18 == 0 {
                fill.rx = 1e30;
            }
            let key = fill.key(size, angle, &raw_stops);
            let colors: Vec<_> = key
                .stops
                .iter()
                .map(|&(at, color)| gradient::Stop {
                    location: f32::from_bits(at),
                    color: color.to_be_bytes().map(f32::from),
                })
                .collect();
            let got = fill.raster(&key, angle).unwrap();
            let expected = old_raster_bytes(fill, size, angle, &colors);
            assert_eq!(
                got.as_bytes(0).unwrap(),
                expected.as_slice(),
                "case={case} size={size:?} radial={radial} transformed={transformed} angle={angle} stops={stop_count}"
            );
        }
    }
}
