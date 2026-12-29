use crate::grass::Spans;
use crate::math::{add, dot, mul, scale, sub, unit};
use crate::{Details, Error, Projected, ShadowMap, Surface, View};
use std::sync::{Arc, OnceLock};

const LEVELS: [(usize, usize, usize); 7] =
    [(40, 64, 0), (20, 32, 2560), (10, 16, 3200), (5, 8, 3360), (2, 4, 3400), (1, 2, 3408), (1, 1, 3410)];

#[derive(Clone, Debug)]
pub struct Glyph(Arc<Mask>);

#[derive(Debug)]
struct Mask {
    texels: Box<[[u8; 4]]>,
    spans: [OnceLock<Spans>; 7],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Filter {
    pub level: usize,
    mix: f32,
    sharpness: f32,
    fade: f32,
}

fn squared(d: [f32; 2]) -> f32 {
    let [x, y] = mul(d, [40., 64.]);
    x * x + y * y
}

impl Filter {
    pub fn new(dx: [f32; 2], dy: [f32; 2]) -> Self {
        let texels = squared(dx).max(squared(dy)).sqrt();
        let lod = texels.max(1.).log2().min(6.);
        Self {
            level: lod as usize,
            mix: lod.fract(),
            sharpness: 1.6 / texels.clamp(0.04, 1.),
            fade: (texels - 1.5).clamp(0., 1.),
        }
    }
}

impl Glyph {
    pub const WIDTH: usize = 40;
    pub const HEIGHT: usize = 64;

    pub const ALPHA_BYTES: usize = 3411;

    fn levels(alpha: &[u8], mut visit: impl FnMut(usize, usize, usize, &[u8])) -> Result<(), Error> {
        let mut pixels: [u8; 2560] = alpha.try_into().map_err(|_| Error::InvalidTexture)?;
        for (w, h, start) in LEVELS {
            visit(w, h, start, &pixels[..w * h]);
            if h == 1 {
                break;
            }
            let down = if h > 1 { w } else { 0 };
            for y in 0..(h / 2).max(1) {
                for x in 0..(w / 2).max(1) {
                    let a = 2 * (y * w + x);
                    let b = a + (w - 1).min(1);
                    let sum = u16::from(pixels[a])
                        + u16::from(pixels[b])
                        + u16::from(pixels[a + down])
                        + u16::from(pixels[b + down]);
                    pixels[y * (w / 2).max(1) + x] = ((sum + 2) / 4) as u8;
                }
            }
        }
        Ok(())
    }

    pub fn alpha_levels(alpha: &[u8], output: &mut [u8]) -> bool {
        output.len() == Self::ALPHA_BYTES
            && Self::levels(alpha, |w, h, start, pixels| {
                output[start..start + w * h].copy_from_slice(pixels);
            })
            .is_ok()
    }

    pub fn new(alpha: &[u8]) -> Result<Self, Error> {
        let mut texels = Vec::with_capacity(Self::ALPHA_BYTES);
        Self::levels(alpha, |w, h, _, pixels| {
            for y in 0..h {
                for x in 0..w {
                    let a = y * w + x;
                    let b = y * w + (x + 1).min(w - 1);
                    let below = if y + 1 < h { w } else { 0 };
                    texels.push([pixels[a], pixels[b], pixels[a + below], pixels[b + below]]);
                }
            }
        })?;
        Ok(Self(Arc::new(Mask { texels: texels.into_boxed_slice(), spans: Default::default() })))
    }

    pub fn card(alpha: &[u8], heavy: bool) -> Option<Self> {
        let mut image: [u8; 2560] = alpha.try_into().ok()?;
        if !image.iter().any(|&a| a != 0) {
            return None;
        }
        if heavy {
            for row in image.as_chunks_mut::<{ Self::WIDTH }>().0 {
                for x in (1..row.len()).rev() {
                    row[x] = row[x].max(row[x - 1]);
                }
            }
        }
        Self::new(&image).ok()
    }

    pub(crate) fn spans(&self, level: usize) -> &Spans {
        self.0.spans[level].get_or_init(|| Spans::new(self, level))
    }

    #[inline]
    fn sample(&self, uv: [f32; 2], level: usize) -> f32 {
        let (w, h, start) = LEVELS[level];
        let x = (uv[0] * w as f32 - 0.5).clamp(0., (w - 1) as f32);
        let y = (uv[1] * h as f32 - 0.5).clamp(0., (h - 1) as f32);
        let i = x as usize;
        let j = y as usize;
        let dx = x - i as f32;
        let dy = y - j as f32;
        let [a, b, c, d] = self.0.texels[start + j * w + i].map(f32::from);
        let upper = a * (1. - dx) + b * dx;
        let lower = c * (1. - dx) + d * dx;
        (upper * (1. - dy) + lower * dy) / 255.
    }

    fn filtered(&self, uv: [f32; 2], level: usize, mix: f32) -> f32 {
        let a = self.sample(uv, level);
        if mix > 0. { a + (self.sample(uv, level + 1) - a) * mix } else { a }
    }

    pub(crate) fn covers(&self, uv: [f32; 2], filter: Filter) -> bool {
        if !uv.into_iter().all(f32::is_finite) {
            return false;
        }
        let a = self.filtered(uv, filter.level, filter.mix);
        let sharp = ((a - 0.45) * filter.sharpness + 0.5).clamp(0., 1.);
        sharp + ((a * 1.25).min(1.) - sharp) * filter.fade >= 0.4
    }

    pub fn ink(&self, uv: [f32; 2], dx: [f32; 2], dy: [f32; 2]) -> f32 {
        let xx = squared(dx);
        let yy = squared(dy);
        if ![uv[0], uv[1], xx, yy].into_iter().all(f32::is_finite) {
            return 0.;
        }
        let texel = xx.max(yy).sqrt();
        let minor = xx.min(yy).sqrt().max(1.);
        let taps = ((texel / minor).min(4.) + 0.5) as usize;
        let taps = taps.max(1);
        let lod = minor.max(texel / taps as f32).log2().min(6.);
        let axis = if xx > yy { dx } else { dy };
        let mut sum = 0.;
        for tap in 0..taps {
            let place = add(uv, scale(axis, (tap as f32 + 0.5) / taps as f32 - 0.5));
            sum += self.filtered(place, lod as usize, lod.fract());
        }
        let a = sum / taps as f32;
        let sharp = ((a - 0.45) * 1.6 / texel.clamp(0.04, 1.) + 0.5).clamp(0., 1.);
        sharp + ((a * 1.25).min(1.) - sharp) * (texel - 1.5).clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LiveGlyphs {
    pub rate: f32,
    pub motion: f32,
    pub wind: f32,
    pub light: f32,
}

impl LiveGlyphs {
    pub(crate) fn enabled(self) -> bool {
        self.rate > 0. || self.motion > 0. || self.wind > 0. || self.light > 0.
    }
}

#[derive(Clone, Debug)]
pub struct GlyphMaterial {
    pub codes: Vec<u8>,
    pub cell: [f32; 2],
    pub fill: f32,
    pub grain: f32,
    pub sparse: f32,
    pub ink: f32,
    pub water: bool,
    pub weight: u8,
    pub ink_floor: f32,
    pub cutout: f32,
    pub live: LiveGlyphs,
}

impl Default for GlyphMaterial {
    fn default() -> Self {
        Self {
            codes: b"##ooo+++::".to_vec(),
            cell: [0.105, 0.15],
            fill: 0.08,
            grain: 0.3,
            sparse: 0.,
            ink: 1.35,
            water: false,
            weight: 0,
            ink_floor: 0.,
            cutout: 0.,
            live: LiveGlyphs::default(),
        }
    }
}

pub(crate) fn hash(x: u32, y: u32) -> u32 {
    let h = x.wrapping_mul(0x8da6_b343).wrapping_add(y.wrapping_mul(0xd816_3841));
    let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    let h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

pub(crate) fn cell_hash([x, y]: [f32; 2]) -> Option<u32> {
    let valid = |c: f32| (-2_147_483_648.0..2_147_483_648.0).contains(&c);
    (valid(x) && valid(y)).then(|| hash(x as i32 as u32, y as i32 as u32))
}

pub(crate) fn pick(hash: u32, slot: u32) -> u32 {
    let x = hash ^ slot.wrapping_mul(0x9e37_79b9);
    let x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x ^ (x >> 15)
}

pub(crate) fn slot(phase: f64) -> Option<u32> {
    (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&phase).then(|| phase.floor() as i64 as u32)
}

pub(crate) struct GlyphTriangle<'a> {
    pub(crate) detail: &'a Details,
    pub(crate) g: &'a GlyphMaterial,
    pub(crate) corners: [&'a Projected; 3],
    surface: &'a Surface,
}

pub(crate) struct GlyphPoint {
    pub shares: [f32; 3],
    pub sum: f32,
    pub wx: [f32; 3],
    pub wy: [f32; 3],
    pub base: [f32; 3],
    pub occlusion: f32,
    pub world: [f32; 3],
    pub normal: [f32; 3],
    pub turned: bool,
}

impl<'a> GlyphTriangle<'a> {
    pub fn new(detail: &'a Details, corners: [&'a Projected; 3], surface: &'a Surface) -> Option<Self> {
        let g = detail.glyphs.get(surface.glyph?)?;
        Some(Self { detail, g, corners, surface })
    }

    pub fn cutout(&self) -> bool {
        !self.g.water && self.g.cutout > 0.
    }

    pub(crate) fn glyph(&self, code: u8) -> Option<&Glyph> {
        if code <= 32 || code == 127 || self.g.weight > 2 {
            return None;
        }
        self.detail.letters.get(usize::from(self.g.weight) * 256 + usize::from(code))?.as_ref()
    }

    pub(crate) fn picked(&self, hash: u32) -> Option<&Glyph> {
        let count = self.g.codes.len().min(16);
        let i = ((hash as usize & 65535) * count) >> 16;
        self.glyph(*self.g.codes.get(i)?)
    }

    pub(crate) fn interpolate(&self, w: [f32; 3], get: impl Fn(&Projected) -> [f32; 3]) -> [f32; 3] {
        let [a, b, c] = self.corners;
        add(add(scale(get(a), w[0]), scale(get(b), w[1])), scale(get(c), w[2]))
    }

    fn turned(
        &self,
        hash: u32,
        world: [f32; 3],
        normal: [f32; 3],
        view: &View,
        shadow: Option<&ShadowMap>,
    ) -> Option<(u32, f32)> {
        let live = self.g.live;
        let idle = self.detail.time * f64::from(live.rate) + f64::from((hash >> 8) & 255) / 255.;
        let mut driven = f64::from((hash >> 12) & 255) / 255. + f64::from(self.surface.motion * live.motion);
        if live.wind > 0. {
            driven += self.detail.gust(world) * f64::from(live.wind)
        }
        if live.light > 0. {
            driven += f64::from(view.light.glyph_level(world, normal, shadow) * live.light)
        }
        let turn = slot(idle)?.wrapping_add(slot(driven)?.wrapping_mul(7919));
        let fade = (live.rate * 0.06).min(0.5);
        let t = (idle - idle.floor()) as f32;
        Some((turn, if t < fade { t / fade } else { 1. }))
    }

    fn marks(
        &self,
        share: [f32; 3],
        dx: [f32; 3],
        dy: [f32; 3],
        light: Option<(&View, Option<&ShadowMap>)>,
        world: [f32; 3],
        normal: [f32; 3],
    ) -> (f32, f32) {
        let point = self.interpolate(share, |v| v.local);
        let n = self.interpolate(share, |v| v.local_normal);
        let card = self.corners[0].card;
        let plane = |v: [f32; 3]| {
            if card != 0 {
                return [v[0], v[1]];
            }
            let [x, y, z] = n.map(f32::abs);
            let [u, w] = if y >= x && y >= z {
                [v[0], if n[1] >= 0. { v[2] } else { -v[2] }]
            } else if x >= z {
                [if n[0] >= 0. { -v[2] } else { v[2] }, -v[1]]
            } else {
                [if n[2] >= 0. { v[0] } else { -v[0] }, -v[1]]
            };
            [u / self.g.cell[0], w / self.g.cell[1]]
        };
        let mut uv = plane(point);
        let mut h = card;
        if card == 0 {
            let corner = uv.map(f32::floor);
            let Some(cell) = cell_hash(corner) else { return (0., 1.) };
            h = cell;
            uv = sub(uv, corner);
        }
        let grain = 1. + ((h >> 24) as f32 / 255. - 0.5) * self.g.grain;
        if card == 0 && ((h >> 16) & 255) as f32 / 255. < self.g.sparse {
            return (0., grain);
        }
        let gradient = |d: [f32; 3]| plane(sub(self.interpolate(d, |v| v.local), scale(point, d[0] + d[1] + d[2])));
        let x = gradient(dx);
        let y = gradient(dy);
        let ink = |choice| self.picked(choice).map_or(0., |letter| letter.ink(uv, x, y));
        if self.g.live.enabled()
            && card == 0
            && let Some((view, shadow)) = light
        {
            let Some((turn, fade)) = self.turned(h, world, normal, view, shadow) else { return (0., grain) };
            let now = ink(pick(h, turn));
            if fade < 1. {
                let old = ink(pick(h, turn.wrapping_sub(1)));
                return (old + (now - old) * fade, grain);
            }
            return (now, grain);
        }
        (ink(h), grain)
    }

    pub fn casts(&self, shares: [f32; 3], dx: [f32; 3], dy: [f32; 3]) -> bool {
        !self.cutout() || self.marks(shares, dx, dy, None, [0.; 3], [0.; 3]).0 >= self.g.cutout
    }

    pub fn covers(
        &self,
        view: &View,
        shadow: Option<&ShadowMap>,
        weight: [f32; 3],
        wx: [f32; 3],
        wy: [f32; 3],
    ) -> bool {
        if !self.cutout() {
            return true;
        }
        let sum = weight[0] + weight[1] + weight[2];
        if sum <= 0. || sum.is_nan() {
            return false;
        }
        let share = weight.map(|v| v / sum);
        let (world, normal) = if self.g.live.wind > 0. || self.g.live.light > 0. {
            (self.interpolate(share, |v| v.world), self.interpolate(share, |v| v.normal))
        } else {
            ([0.; 3], [0.; 3])
        };
        self.marks(share, wx.map(|v| v / sum), wy.map(|v| v / sum), Some((view, shadow)), world, normal).0
            >= self.g.cutout
    }

    pub fn color(&self, view: &View, shadow: Option<&ShadowMap>, p: GlyphPoint) -> [f32; 3] {
        let inverse = if p.sum > 0. { 1. / p.sum } else { 0. };
        let dx = scale(p.wx, inverse);
        let dy = scale(p.wy, inverse);
        if self.g.water {
            return self.water(view, shadow, p.base, p.world, dx, dy);
        }
        let (ink, grain) = self.marks(p.shares, dx, dy, Some((view, shadow)), p.world, p.normal);
        let stroke = scale(p.base, grain);
        let mut albedo = scale(stroke, self.g.fill + (self.g.ink - self.g.fill) * ink);
        let wetness = self.detail.wetness;
        let frost = self.detail.frost;
        if frost > 0. || wetness > 0. {
            let up = (unit(p.normal)[1] * 1.5 - 0.3).clamp(0., 1.);
            albedo = add(albedo, scale(sub([0.92; 3], albedo), frost * up * ink));
            albedo = scale(albedo, 1. - 0.28 * wetness * (0.4 + 0.6 * up));
        }
        let light = &view.light;
        let facing = if p.turned { p.normal.map(|x| -x) } else { p.normal };
        let lit = light.color(view.eye, self.surface, albedo, p.occlusion, p.world, facing, shadow);
        let mut result = light.fogged(view.eye, lit, p.world);
        if wetness > 0. {
            let n = unit(p.normal);
            let eye = unit(sub(view.eye, p.world));
            let reflected = sub(scale(n, 2. * dot(n, eye)), eye);
            let spec = dot(reflected, light.towards_sun).max(0.).powf(40.);
            let sheen = scale(light.sun, spec * 0.3 * wetness * n[1].max(0.));
            for (value, shine) in result.iter_mut().zip(sheen) {
                let cap = shine.min(*value * 0.3);
                let room = (1. - *value).max(0.);
                *value += cap * room / (room + cap).max(1e-3);
            }
        }
        if self.g.ink_floor > 0. && ink > 0. {
            let glow = scale(light.distance_fogged(view.eye, scale(stroke, self.g.ink_floor), p.world), ink);
            for (value, g) in result.iter_mut().zip(glow) {
                *value = value.max(g)
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::Glyph;

    #[test]
    fn glyph_uploads_keep_every_rounded_level_of_the_mask() {
        let source = [0, 255].repeat(Glyph::WIDTH * Glyph::HEIGHT / 2);
        let mut bytes = vec![7; Glyph::ALPHA_BYTES];
        assert!(!Glyph::alpha_levels(&source[1..], &mut bytes));
        assert!(!Glyph::alpha_levels(&source, &mut bytes[1..]));
        assert!(bytes.iter().all(|&v| v == 7));
        assert!(Glyph::alpha_levels(&source, &mut bytes));
        let (full, levels) = bytes.split_at(source.len());
        assert_eq!(full, source);
        assert_eq!(levels.len(), 640 + 160 + 40 + 8 + 2 + 1);
        assert!(levels.iter().all(|&v| v == 128));
        let glyph = Glyph::new(&source).unwrap();
        assert!(bytes.iter().zip(glyph.0.texels.iter()).all(|(&v, pixel)| v == pixel[0]));
    }
}
