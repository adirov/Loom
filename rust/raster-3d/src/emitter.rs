use crate::block::{at, put};
use crate::geometry::{INVALID, NEAR, WIDE};
use crate::lane::cover_samples;
use crate::math::{add, at_least, at_most, cross, dot, mul, part, scale, sub, transform, unit, whole, xyz};
use crate::{Error, Frame, Projected, Scene, Surface, Texture, Triangle, View, gloss};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Emitter {
    pub sprite: Texture,
    pub place: [f32; 4],
    pub motion: [f32; 4],
    pub color: [f32; 4],
    pub extra: [f32; 4],
    pub additive: bool,
    pub facing: Option<[f32; 3]>,
}

impl Emitter {
    pub fn corners(&self, view: &View) -> [[f32; 3]; 4] {
        let center = xyz(self.place);
        let trail = xyz(self.motion);
        let mut across = view.right;
        let mut along = view.up;
        let mut tail = [0.; 3];
        if dot(trail, trail) > 1e-12 {
            let back = cross(across, along);
            let axis = self.facing.unwrap_or(trail);
            let side = cross(back, axis);
            across = if dot(side, side) > 1e-6 * dot(axis, axis) { unit(side) } else { view.right.map(|v| -v) };
            along = cross(across, back);
            tail = self.facing.map_or(trail, |n| scale(n, dot(trail, trail).sqrt()));
        } else {
            if let Some(n) = self.facing {
                let reference = if n[2].abs() < 0.999 { [0., 0., -1.] } else { [-1., 0., 0.] };
                along = unit(sub(reference, scale(n, dot(reference, n))));
                across = cross(along, n);
            }
            let (s, c) = self.motion[3].sin_cos();
            (across, along) = (add(scale(across, c), scale(along, s)), sub(scale(along, c), scale(across, s)));
        }
        let dx = scale(across, self.place[3]);
        let dy = scale(along, self.place[3]);
        let lower = sub(center, dy);
        let upper = add(add(center, dy), tail);
        [sub(lower, dx), add(lower, dx), sub(upper, dx), add(upper, dx)]
    }
}

pub struct Emission {
    sprite: Texture,
    sheet: [f32; 2],
    cell: [f32; 2],
    next: [f32; 2],
    share: f32,
    tint: [f32; 3],
    white: [f32; 3],
    alpha: f32,
    additive: bool,
    linear: bool,
}

impl Emission {
    pub fn new(e: &Emitter, linear: bool) -> Option<Self> {
        let [frame, cols, rows, _] = e.extra;
        if ![cols, rows].into_iter().all(|n| (1.0..=64.0).contains(&n) && n.fract() == 0.)
            || !(0.0..cols * rows).contains(&frame)
            || !e.color.into_iter().all(f32::is_finite)
            || e.color[3] <= 0.
        {
            return None;
        }
        let place = |index: f32| {
            let y = (index / cols).floor();
            [index - y * cols, y]
        };
        let next = if frame.floor() + 1. < cols * rows { frame.floor() + 1. } else { 0. };
        let tint = xyz(e.color).map(|c| c.max(0.));
        let white = tint.map(|v| if linear || v == 1. { v } else { gloss::encoded(v) });
        Some(Self {
            sprite: e.sprite.clone(),
            sheet: [cols, rows],
            cell: place(frame.floor()),
            next: place(next),
            share: frame.fract(),
            tint,
            white,
            alpha: e.color[3].min(1.),
            additive: e.additive,
            linear,
        })
    }

    pub fn level(&self, dx: [f32; 2], dy: [f32; 2]) -> usize {
        if !dx.into_iter().chain(dy).all(f32::is_finite) {
            return 0;
        }
        let width = self.sprite.width();
        let height = self.sprite.height();
        let [cols, rows] = self.sheet;
        let size = [width as f32 / cols, height as f32 / rows];
        let square = |s| {
            let [x, y] = mul(s, size);
            x * x + y * y
        };
        let sq = square(dx).max(square(dy));
        if sq <= 1. {
            return 0;
        }
        self.aligned((sq.log2() * 0.5).round() as usize)
    }

    pub fn aligned(&self, requested: usize) -> usize {
        let width = self.sprite.width();
        let height = self.sprite.height();
        let [cols, rows] = self.sheet;
        let mut level = requested.min(self.sprite.levels() - 1);
        while level > 0 {
            let x = cols == 1. || width.is_multiple_of((cols as usize) << level);
            let y = rows == 1. || height.is_multiple_of((rows as usize) << level);
            if x && y {
                break;
            }
            level -= 1;
        }
        level
    }

    pub fn sample(&self, uv: [f32; 2], level: usize) -> [f32; 4] {
        if !uv.into_iter().all(f32::is_finite) {
            return [0.; 4];
        }
        let at = uv.map(part);
        let fetch =
            |cell: [f32; 2]| self.sprite.clamped(std::array::from_fn(|k| (at[k] + cell[k]) / self.sheet[k]), level);
        let first = fetch(self.cell);
        let is_mixed = self.share > 0.;
        let mixed = |next| add(scale(first, 1. - self.share), scale(next, self.share));
        self.shown(if is_mixed { mixed(fetch(self.next)) } else { first })
    }

    fn shown(&self, texel: [f32; 4]) -> [f32; 4] {
        if texel[3] <= 0. {
            return [0.; 4];
        }
        let alpha = (texel[3] * self.alpha).min(1.);
        let straight = xyz(texel).map(|v| v / texel[3].max(1e-4));
        let rgb = if straight.into_iter().all(|v| v >= 1.) {
            self.white.map(|v| (v * alpha).min(1.))
        } else {
            std::array::from_fn(|i| {
                let value = straight[i].min(1.);
                if !self.linear && self.tint[i] == 1. {
                    return value * alpha;
                }
                let light = gloss::linear(value) * self.tint[i];
                let shown = if self.linear { light } else { gloss::encoded(light) };
                (shown * alpha).min(1.)
            })
        };
        [rgb[0], rgb[1], rgb[2], alpha]
    }
}

const SPOTS: usize = 64;
type Row<T = f32> = [T; SPOTS];

pub(crate) struct Spots {
    count: usize,
    place: Row<u32>,
    covered: Row<[bool; 4]>,
    step: [Row; 2],
    uv: [Row; 2],
    alpha: Row<u32>,
    left: [Row<u32>; 2],
    fraction: [[Row; 2]; 2],
    corners: [[Row<u32>; 4]; 2],
    texel: [[Row; 4]; 2],
}

impl Default for Spots {
    #[inline]
    fn default() -> Self {
        const ROW: Row = [0.; SPOTS];
        const WORDS: Row<u32> = [0; SPOTS];
        Self {
            count: 0,
            place: WORDS,
            covered: [[false; 4]; SPOTS],
            step: [ROW; 2],
            uv: [ROW; 2],
            alpha: WORDS,
            left: [WORDS; 2],
            fraction: [[ROW; 2]; 2],
            corners: [[WORDS; 4]; 2],
            texel: [[ROW; 4]; 2],
        }
    }
}

impl Spots {
    pub fn is_full(&self) -> bool {
        self.count == SPOTS
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn push(&mut self, place: usize, covered: [bool; 4], step: [f32; 2]) {
        self.place[self.count] = place as u32;
        self.covered[self.count] = covered;
        put(step, self.count, &mut self.step);
        self.count += 1;
    }

    fn blend_corners(&mut self, turn: usize, size: usize) {
        let size = size.min(SPOTS);
        let ([across, down], [a, b, c, d]) = (&self.fraction[turn], &self.corners[turn]);
        for (channel, texel) in self.texel[turn].iter_mut().enumerate() {
            let color = |corner: u32| (corner >> (8 * channel) & 255) as i32 as f32;
            for i in 0..size {
                let (x, y) = (across[i], down[i]);
                let top = color(a[i]) * (1. - x) + color(b[i]) * x;
                let bottom = color(c[i]) * (1. - x) + color(d[i]) * x;
                texel[i] = (top * (1. - y) + bottom * y) / 255.;
            }
        }
    }
}

pub(crate) struct Brush<'a> {
    emission: &'a Emission,
    weight: [f32; 3],
    steps: [[f32; 3]; 2],
    u: [f32; 3],
    v: [f32; 3],
    level: usize,
}

impl<'a> Brush<'a> {
    pub fn new(emission: &'a Emission, t: &Triangle, frame: &Frame) -> Option<Self> {
        let corners = t.corners(frame);
        let u = corners.map(|v| v.uv[0]);
        let v = corners.map(|v| v.uv[1]);
        let [a, b, c] = corners;
        let center = add(add(a.uv, b.uv), c.uv).map(|v| v / 3.);
        let inverse = (1. / a.screen[3] + 1. / b.screen[3] + 1. / c.screen[3]) / 3.;
        let du = sub(u, [center[0]; 3]);
        let dv = sub(v, [center[1]; 3]);
        let slope = |delta| scale([dot(delta, du), dot(delta, dv)], inverse);
        let level = emission.level(slope(t.weight_x), slope(t.weight_y));
        Some(Self { emission, weight: t.weight, steps: [t.weight_x, t.weight_y], u, v, level })
    }

    pub fn paint(&self, spots: &mut Spots, samples: &mut [[u32; 4]]) {
        let (e, [across, down]) = (self.emission, self.steps);
        let count = std::mem::take(&mut spots.count).min(SPOTS);
        let size = count.next_multiple_of(4).min(SPOTS);
        for i in 0..size {
            let [dx, dy] = at(&spots.step, i);
            let w: [f32; 3] = std::array::from_fn(|k| self.weight[k] + down[k] * dy + across[k] * dx);
            let sum = w[0] + w[1] + w[2];
            let uv = [dot(w, self.u) / sum, dot(w, self.v) / sum];
            let is_sound = (sum > 0.) & uv[0].is_finite() & uv[1].is_finite();
            spots.alpha[i] = 0u32.wrapping_sub(u32::from(is_sound)) & 0xff00_0000;
            put(uv.map(part), i, &mut spots.uv);
        }
        let mut is_clear = self.fetch(spots, e.cell, 0, [count, size]);
        if e.share > 0. {
            is_clear &= self.fetch(spots, e.next, 1, [count, size]);
        }
        if is_clear {
            return;
        }
        spots.blend_corners(0, size);
        if e.share > 0. {
            spots.blend_corners(1, size);
            let [first, next] = &mut spots.texel;
            for (first, next) in first.iter_mut().zip(next) {
                for i in 0..size {
                    first[i] = first[i] * (1. - e.share) + next[i] * e.share;
                }
            }
        }
        for i in 0..count {
            let source = e.shown(at(&spots.texel[0], i));
            if source[3] > 0. {
                let samples = &mut samples[spots.place[i] as usize];
                cover_samples(samples, spots.covered[i], |under| self.blend(source, under));
            }
        }
    }

    fn fetch(&self, spots: &mut Spots, cell: [f32; 2], turn: usize, [count, size]: [usize; 2]) -> bool {
        let page = self.emission.sprite.page(self.level);
        let extent = [page.width, page.height];
        let (count, size) = (count.min(SPOTS), size.min(SPOTS));
        for k in 0..2 {
            let (sheet, last) = (self.emission.sheet[k], (extent[k] - 1) as f32);
            let extent = extent[k] as f32;
            for i in 0..size {
                let at = (spots.uv[k][i] + cell[k]) / sheet * extent - 0.5;
                let at = at_most(at_least(at, 0.), last);
                let left = whole(at);
                spots.left[k][i] = left;
                spots.fraction[turn][k][i] = at - left as i32 as f32;
            }
        }
        let mut alpha = 0;
        for i in 0..count {
            let [x, y] = [spots.left[0][i] as usize, spots.left[1][i] as usize];
            let (right, below) = ((x + 1).min(extent[0] - 1), (y + 1).min(extent[1] - 1));
            for (k, (x, y)) in [(x, y), (right, y), (x, below), (right, below)].into_iter().enumerate() {
                let corner = u32::from_le_bytes(page.pixel(x, y));
                alpha |= corner & spots.alpha[i];
                spots.corners[turn][k][i] = if spots.alpha[i] == 0 { 0 } else { corner };
            }
        }
        alpha == 0
    }

    pub fn blend(&self, source: [f32; 4], over: u32) -> u32 {
        let target = over.to_le_bytes();
        let keep = if self.emission.additive { 1. } else { 1. - source[3] };
        if self.emission.linear {
            let alpha = (source[3] * 255. + f32::from(target[3]) * keep + 0.5) as u8;
            let rgb = add(xyz(source), scale(xyz(gloss::decode(target)), keep));
            u32::from_le_bytes(gloss::encode(rgb, alpha))
        } else {
            u32::from_le_bytes(std::array::from_fn(|i| (source[i] * 255. + f32::from(target[i]) * keep + 0.5) as u8))
        }
    }
}

impl Frame {
    fn sprite_area(&self, base: usize) -> usize {
        let size = [self.width as f32, self.height as f32];
        let mut low = size;
        let mut high = [0f32; 2];
        for v in &self.vertices[base..] {
            if v.code & INVALID != 0 {
                return 0;
            }
            if v.code & (NEAR | WIDE) != 0 {
                return self.width * self.height;
            }
            for i in 0..2 {
                low[i] = low[i].min(v.screen[i]);
                high[i] = high[i].max(v.screen[i]);
            }
        }
        let span = sub([high[0].min(size[0]), high[1].min(size[1])], low.map(|v| v.max(0.)));
        if span[0] > 0. && span[1] > 0. {
            (span[0].min(size[0]) as usize + 2) * (span[1].min(size[1]) as usize + 2)
        } else {
            0
        }
    }

    pub fn add_emitters(&mut self, scene: &Scene) -> Result<(), Error> {
        self.emissions.clear();
        if scene.view.ascii {
            return Ok(());
        }
        let surface = Surface { culls: false, casts: false, ..Surface::new(0, 0, 0) };
        let mut available = (self.width * self.height * 4).max(65_536);
        let limit = scene.detail.limits.emissions.min(8_000);
        self.emissions.try_reserve(scene.detail.emitters.len().min(limit)).map_err(|_| Error::Limit)?;
        for emitter in scene.detail.emitters.iter().take(limit) {
            if emitter.place[3] <= 0.
                || !emitter.place.into_iter().chain(emitter.motion).all(f32::is_finite)
                || emitter.facing.is_some_and(|n| !n.into_iter().all(f32::is_finite))
            {
                continue;
            }
            let Some(emission) = Emission::new(emitter, scene.view.linear) else { continue };
            if emission.sprite.width().max(emission.sprite.height()) > 2048
                || emission.sprite.width() * emission.sprite.height() > 1_048_576
            {
                return Err(Error::InvalidTexture);
            }
            let base = self.vertices.len();
            for (world, uv) in emitter.corners(&scene.view).into_iter().zip([[0., 1.], [1., 1.], [0., 0.], [1., 0.]]) {
                let clip = transform(scene.view.view_proj, [world[0], world[1], world[2], 1.]);
                self.push_vertex(Projected { world, clip, uv, ..Projected::default() })?;
            }
            let area = self.sprite_area(base);
            if area == 0 || area > available {
                self.vertices.truncate(base);
                continue;
            }
            let b = base as u32;
            let index = self.emissions.len() as u32;
            let start = self.triangles.len();
            self.submit([b, b + 1, b + 2], index, &surface)?;
            self.submit([b + 2, b + 1, b + 3], index, &surface)?;
            if self.triangles.len() == start {
                self.vertices.truncate(base);
                continue;
            }
            self.emissions.push(emission);
            available -= area;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub enum SpriteLayer {
    Pixels(Arc<[[f32; 4]]>),
    Sparse(Arc<[(u32, [f32; 4])]>),
}

impl SpriteLayer {
    pub(crate) fn composite(&self, rgba: &mut [u8], front: bool) -> Result<(), Error> {
        let pixels = rgba.as_chunks_mut::<4>().0;
        let mix = |pixel: &mut [u8; 4], source: [f32; 4]| {
            if !source.iter().all(|x| x.is_finite()) {
                return;
            }
            let a = source[3].clamp(0., 1.);
            if a == 0. {
                return;
            }
            let source = source.map(|v| v.min(a));
            let target = pixel.map(|c| c as f32 / 255.);
            let (over, under) = if front { (source, target) } else { (target, source) };
            *pixel = add(over, scale(under, 1. - over[3])).map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
        };
        match self {
            Self::Pixels(layer) if layer.len() == pixels.len() => {
                for (pixel, &value) in pixels.iter_mut().zip(layer.iter()) {
                    mix(pixel, value);
                }
            }
            Self::Sparse(layer) if layer.len() <= pixels.len() => {
                for &(index, value) in layer.iter() {
                    mix(pixels.get_mut(index as usize).ok_or(Error::InvalidSize)?, value);
                }
            }
            _ => return Err(Error::InvalidSize),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_of_a_block_have_the_colors_of_pixels_calculated_alone() {
        let mut seed = 5_u64;
        let mut dice = |low: f32, high: f32| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            low + (high - low) * (seed >> 40) as f32 / 16_777_216.
        };
        let mut shown = 0;
        for turn in 0..600 {
            let [width, height] = [[64, 64], [48, 20], [1, 1]][turn % 3];
            let is_sparse = turn % 2 == 0;
            let rgba = (0..width * height).flat_map(|i| {
                let alpha = if is_sparse && i % width < width * 3 / 4 { 0. } else { dice(0., 256.) };
                [dice(0., alpha), dice(0., alpha), if turn % 5 == 0 { 9. } else { alpha }, alpha].map(|v| v as u8)
            });
            let sheet = if width > 1 { [4., 2.] } else { [1.; 2] };
            let emitter = Emitter {
                sprite: Texture::sprite(width, height, rgba.collect()).expect("sprite"),
                place: [0., 0., 0., 1.],
                motion: [0.; 4],
                color: [1., dice(0., 2.), dice(0., 1.), dice(0.1, 1.2)],
                extra: [if turn % 4 == 0 { 0. } else { dice(0., sheet[0] * sheet[1]) }, sheet[0], sheet[1], 0.],
                additive: turn % 7 < 4,
                facing: None,
            };
            let emission = Emission::new(&emitter, turn % 3 != 1).expect("emission");
            let part = |k: usize| [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]][k];
            let weight = part(0).map(|v| v * dice(0.5, 1.) - if turn % 11 == 0 { 0.8 } else { 0. });
            let across = part(1).map(|v| v * dice(0., 0.1));
            let down = part(2).map(|v| v * if turn == 9 { f32::NAN } else { dice(0., 0.1) });
            let [u, v] = [(); 2].map(|_| [(); 3].map(|_| dice(-0.3, 1.3)));
            let level = emission.aligned(turn % 5);
            let brush = Brush { emission: &emission, weight, steps: [across, down], u, v, level };
            let count = 1 + turn % SPOTS;
            let mut spots = Spots::default();
            let mut samples: Vec<_> = (0..count).map(|i| [0xff10_2030, 0x8020_1000, 0, i as u32]).collect();
            let mut expected = samples.clone();
            for (i, expected) in expected.iter_mut().enumerate() {
                let step = [dice(0., 20.).floor(), dice(0., 20.).floor()];
                let covered = std::array::from_fn(|s| (i + turn) >> s & 1 == 0);
                spots.push(i, covered, step);
                let w: [f32; 3] = std::array::from_fn(|k| weight[k] + down[k] * step[1] + across[k] * step[0]);
                let sum = w[0] + w[1] + w[2];
                let uv = [dot(w, u) / sum, dot(w, v) / sum];
                if sum > 0. {
                    let source = emission.sample(uv, level);
                    if source[3] > 0. {
                        cover_samples(expected, covered, |under| brush.blend(source, under));
                        shown += 1;
                    }
                }
            }
            brush.paint(&mut spots, &mut samples);
            assert_eq!(samples, expected, "{turn}");
            assert!(spots.is_empty());
        }
        assert!(shown > 4000, "{shown}");
    }

    fn byte(value: f32) -> u8 {
        (gloss::encoded(value).min(1.) * 255. + 0.5) as u8
    }

    #[test]
    fn every_byte_starts_at_the_same_light_as_the_curve() {
        let check = |bits| {
            let value = f32::from_bits(bits);
            let code = byte(value);
            assert_eq!(gloss::encode([value; 3], 7), [code, code, code, 7]);
        };
        for code in 1..=255 {
            let (mut low, mut high) = (0, 1f32.to_bits());
            while low + 1 < high {
                let mid = (low + high) / 2;
                if byte(f32::from_bits(mid)) < code {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            for bits in high - 40..=high + 40 {
                check(bits);
            }
        }
        for bits in (0..=4f32.to_bits()).step_by(65_521) {
            check(bits);
        }
        for bits in [f32::MAX.to_bits(), f32::INFINITY.to_bits(), 1] {
            check(bits);
        }
    }

    #[test]
    fn sprite_blends_match_the_channel_formula() {
        let mut state = 7u64;
        let mut random = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state ^ (state >> 29)) as u32
        };
        for additive in [false, true] {
            for linear in [false, true] {
                let emitter = Emitter {
                    sprite: Texture::sprite(1, 1, vec![255; 4]).unwrap(),
                    place: [0.; 4],
                    motion: [0.; 4],
                    color: [1.; 4],
                    extra: [0., 1., 1., 0.],
                    additive,
                    facing: None,
                };
                let brush = Brush {
                    emission: &Emission::new(&emitter, linear).unwrap(),
                    weight: [0.; 3],
                    steps: [[0.; 3]; 2],
                    u: [0.; 3],
                    v: [0.; 3],
                    level: 0,
                };
                for round in 0..4_000 {
                    let alpha = if round % 7 == 0 { 1. } else { random() as f32 / u32::MAX as f32 };
                    let mut source = [alpha; 4];
                    let mut target = [255; 4];
                    if round % 5 != 0 {
                        for c in &mut source[..3] {
                            *c = random() as f32 / u32::MAX as f32;
                        }
                        target = random().to_le_bytes();
                    }
                    let keep = if additive { 1. } else { 1. - alpha };
                    let expected = std::array::from_fn(|i| {
                        let over = f32::from(target[i]);
                        if linear && i < 3 {
                            byte(source[i] + gloss::linear(over / 255.) * keep)
                        } else {
                            (source[i] * 255. + over * keep + 0.5) as u8
                        }
                    });
                    assert_eq!(brush.blend(source, u32::from_le_bytes(target)).to_le_bytes(), expected);
                }
            }
        }
    }
}
