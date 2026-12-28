use crate::block::{Block, at, put};
use crate::math::{add, at_least, dot, mix, mul, scale, sub, unit, whole, xyz};
use crate::{Filter, Light, Surface, Texture, Wrap, WrapMode};
use std::array::from_fn;
use std::sync::LazyLock;

const CODES: usize = 16_384;
static DECODED: LazyLock<[f32; 256]> = LazyLock::new(|| from_fn(|i| linear(i as f32 / 255.)));
static ENCODED: LazyLock<Box<[u8]>> = LazyLock::new(|| {
    (0..=CODES).map(|i| {
        let step = i as f32 / CODES as f32;
        (encoded(step * step) * 255.).round() as u8
    }).collect()
});

pub(crate) fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub(crate) fn encoded(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1. / 2.4) - 0.055 }
}

#[inline]
pub(crate) fn decode([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    let table = &*DECODED;
    [table[r as usize], table[g as usize], table[b as usize], a as f32 / 255.]
}

pub(crate) fn bytes(rgb: [f32; 3]) -> u32 {
    let table = &*ENCODED;
    let [r, g, b] = rgb.map(|v| table[(v.clamp(0., 1.).sqrt() * CODES as f32 + 0.5) as usize]);
    u32::from_le_bytes([r, g, b, 255])
}

const FIRST: usize = 0x3900;
static THRESHOLDS: LazyLock<Box<[(u8, f32)]>> = LazyLock::new(|| {
    (FIRST..0x3f80).map(|i| {
        let byte = |bits: u32| (encoded(f32::from_bits(bits)).min(1.) * 255. + 0.5) as u8;
        let mut lo = (i as u32) << 16;
        let mut hi = lo + 0xffff;
        let base = byte(lo);
        if byte(hi) == base {
            return (base, f32::INFINITY);
        }
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if byte(mid) > base {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        (base, f32::from_bits(hi))
    }).collect()
});

pub(crate) fn encode(rgb: [f32; 3], alpha: u8) -> [u8; 4] {
    let table = &*THRESHOLDS;
    let [r, g, b] = rgb.map(|v| {
        let index = (v.to_bits() >> 16) as usize;
        if index < FIRST {
            return 0;
        }
        let Some(&(base, next)) = table.get(index - FIRST) else {
            return 255;
        };
        base.saturating_add(u8::from(v >= next))
    });
    [r, g, b, alpha]
}

pub(crate) fn resolve(samples: [u32; 4]) -> u32 {
    if samples == [samples[0]; 4] {
        return samples[0];
    }
    let mut rgb = [0.; 3];
    let mut alpha = 2u16;
    for sample in samples {
        let pixel = sample.to_le_bytes();
        rgb = add(rgb, xyz(decode(pixel)));
        alpha += pixel[3] as u16;
    }
    u32::from_le_bytes(encode(scale(rgb, 0.25), (alpha / 4) as u8))
}

#[derive(Clone, Debug)]
pub struct GlossMap {
    pub texture: Texture,
    pub transform: [f32; 4],
    pub wrap: WrapMode,
    pub filter: Filter,
}

impl GlossMap {
    fn sample(&self, block: &Block, i: usize, decodes: bool) -> [f32; 4] {
        let [u, v, x, y] = self.transform;
        let place = add(mul(at(&block.uv, i), [u, v]), [x, y]);
        let across = mul(at(&block.across, i), [u, v]);
        let down = mul(at(&block.down, i), [u, v]);
        self.texture.filtered(place, across, down, self.wrap, self.filter, decodes)
    }
}

#[derive(Debug, Clone)]
pub struct Gloss {
    pub texture: Option<GlossMap>,
    pub glow: Option<GlossMap>,
    pub emission: f32,
    pub metalness: f32,
    pub roughness: f32,
    pub clearcoat: f32,
    pub coat_roughness: f32,
    pub fill: f32,
    pub lit: bool,
}

impl Default for Gloss {
    fn default() -> Self {
        Self {
            texture: None,
            glow: None,
            emission: 0.,
            metalness: 0.,
            roughness: 0.5,
            clearcoat: 0.,
            coat_roughness: 0.,
            fill: 0.,
            lit: true,
        }
    }
}

impl Gloss {
    pub(crate) fn plain(surface: &Surface) -> Self {
        let metal = surface.kind == 2;
        Self {
            lit: surface.kind != 0,
            metalness: if metal { surface.metalness } else { 0. },
            roughness: if metal { ((1. - surface.gloss) * 255.).round() / 255. } else { 1. },
            ..Self::default()
        }
    }
}

fn encode_rows(block: &mut Block) {
    let table = &*ENCODED;
    let count = block.length();
    for i in 0..count {
        let codes = at(&block.lit, i).map(|v| whole(crate::math::part(v).sqrt() * CODES as f32 + 0.5));
        for (corner, code) in block.corners.iter_mut().zip(codes) {
            corner[i] = code;
        }
    }
    for i in 0..count {
        let [r, g, b] = std::array::from_fn(|k| table[block.corners[k][i] as usize]);
        block.colors[i] = u32::from_le_bytes([r, g, b, 255]);
    }
}

struct Lamp {
    mirror: [f32; 3],
    normal: [f32; 3],
    towards_eye: [f32; 3],
    spread: f32,
    coat: Option<[f32; 2]>,
}

impl Lamp {
    #[inline(always)]
    fn shine(&self, towards: [f32; 3], power: [f32; 3]) -> [[f32; 3]; 2] {
        let lit = dot(self.normal, towards);
        let eyed = at_least(dot(self.normal, self.towards_eye), 1e-4);
        let half = unit(add(towards, self.towards_eye));
        let tilt = dot(self.normal, half).clamp(0., 1.);
        let turn = dot(towards, half).clamp(0., 1.);
        let squared = self.spread * self.spread;
        let rest = 1. - squared;
        let fresnel = graze(turn);
        let away = (eyed * eyed * rest + squared).sqrt();
        let back = (lit * lit * rest + squared).sqrt();
        let shade = 0.5 / (lit * away + eyed * back);
        let mut reflected = scale(mix(self.mirror, [1.; 3], fresnel), peak(tilt, self.spread) * shade);
        if let Some([clearcoat, coat_spread]) = self.coat {
            let layer = (0.04 + 0.96 * fresnel) * clearcoat;
            let left = 1. - layer;
            let shine = layer * peak(tilt, coat_spread) * 0.25 / at_least(turn * turn, 1e-4);
            reflected = add(scale(reflected, left * left), [shine; 3]);
        }
        let given = scale(power, lit);
        let sums = [given, mul(given, reflected)];
        if lit <= 0. { [[0.; 3]; 2] } else { sums }
    }
}

pub(crate) fn shade(light: &Light, eye: [f32; 3], surface: &Surface, block: &mut Block) {
    let count = block.length();
    let Some(gloss) = &surface.linear else {
        block.lit = block.color;
        return encode_rows(block);
    };
    if let Some(map) = &gloss.texture {
        for i in 0..count {
            let texel = xyz(map.sample(block, i, true));
            put(mul(at(&block.color, i), texel), i, &mut block.color);
        }
    } else if let Some(own) = &surface.texture {
        for i in 0..count {
            let [u, v] = at(&block.uv, i);
            let texel = own.filtered([u, 1. - v], [0.; 2], [0.; 2], WrapMode::Repeat, Filter::Linear, true);
            put(mul(at(&block.color, i), xyz(texel)), i, &mut block.color);
        }
    }
    if let Some(map) = &gloss.glow {
        for i in 0..count {
            let sample = map.sample(block, i, false);
            let a = sample[3];
            let glow = if a > 0. {
                let straight = xyz(sample).map(|v| v / a.max(1e-4));
                scale(straight.map(linear), a * gloss.emission)
            } else {
                [0.; 3]
            };
            put(glow, i, &mut block.glow);
        }
    } else {
        for row in &mut block.glow {
            row[..count].fill(0.);
        }
    }
    if !gloss.lit {
        for i in 0..count {
            put(add(at(&block.color, i), at(&block.glow, i)), i, &mut block.lit);
        }
        return encode_rows(block);
    }
    if let Some(texture) = &surface.normal_map {
        texture.sample_rows(block, Wrap::default(), true);
        block.raise(surface.normal_scale);
    }
    if let Some(texture) = &surface.finish_map {
        texture.sample_rows(block, Wrap::default(), true);
    } else {
        for row in &mut block.texel {
            row[..count].fill(1.);
        }
    }
    for i in 0..count {
        put(scale(unit(at(&block.normal, i)), block.side[i]), i, &mut block.normal);
        put([0.; 3], i, &mut block.lit);
        put([0.; 3], i, &mut block.spot);
        let [_, rough, metal, _] = at(&block.texel, i);
        (block.gloss[i], block.metal[i]) = (spread(rough * gloss.roughness), metal * gloss.metalness);
    }
    let coat = (gloss.clearcoat > 0.).then(|| [gloss.clearcoat, spread(gloss.coat_roughness)]);
    let lamp = |block: &Block, i: usize| {
        let (spread, metalness) = (block.gloss[i], block.metal[i]);
        Lamp {
            mirror: mix([0.04; 3], at(&block.color, i), metalness),
            normal: at(&block.normal, i),
            towards_eye: unit(sub(eye, at(&block.world, i))),
            spread,
            coat,
        }
    };
    if light.sun != [0.; 3] {
        for i in 0..count {
            let [diffuse, specular] = lamp(block, i).shine(light.towards_sun, light.sun);
            put(add(at(&block.lit, i), diffuse), i, &mut block.lit);
            put(add(at(&block.spot, i), specular), i, &mut block.spot);
        }
    }
    for point in light.points.iter().take(4) {
        for i in 0..count {
            let offset = sub(point.position, at(&block.world, i));
            let squared = at_least(dot(offset, offset), 1e-4);
            let share = squared / (point.range * point.range);
            let window = 1. - share * share;
            let power = window * window / squared;
            let distance = squared.sqrt();
            let sums = lamp(block, i).shine(offset.map(|v| v / distance), scale(point.color, power));
            let [diffuse, specular] = if share < 1. { sums } else { [[0.; 3]; 2] };
            put(add(at(&block.lit, i), diffuse), i, &mut block.lit);
            put(add(at(&block.spot, i), specular), i, &mut block.spot);
        }
    }
    for i in 0..count {
        let (albedo, open) = (at(&block.color, i), block.texel[0][i]);
        let matte = scale(albedo, 1. - block.metal[i]);
        let direct = add(mul(matte, at(&block.lit, i)), at(&block.spot, i));
        let color = add(add(direct, scale(mul(albedo, light.ambient), open)), at(&block.glow, i));
        put(color, i, &mut block.lit);
    }
    if gloss.fill > 0. {
        for i in 0..count {
            let spread = block.gloss[i];
            let matte = scale(at(&block.color, i), 1. - block.metal[i]);
            let facing = dot(at(&block.normal, i), unit(sub(eye, at(&block.world, i))));
            let rim = 1. - 1.1 * spread;
            let even = 1. - 0.2772 * spread;
            let bounced = mul(matte, add([even; 3], scale(matte, 0.3631 * spread)));
            let level = 1. - graze(facing.clamp(0., 1.)) * rim;
            let filled = scale(bounced, level * gloss.fill * block.texel[0][i]);
            put(add(at(&block.lit, i), filled), i, &mut block.lit);
        }
    }
    encode_rows(block);
}

fn spread(roughness: f32) -> f32 {
    let rough = at_least(roughness, 0.089);
    rough * rough
}

fn graze(facing: f32) -> f32 {
    let part = 1. - facing;
    let squared = part * part;
    squared * squared * part
}

fn peak(facing: f32, spread: f32) -> f32 {
    let squared = spread * spread;
    let part = facing * facing * (squared - 1.) + 1.;
    squared / (part * part)
}
