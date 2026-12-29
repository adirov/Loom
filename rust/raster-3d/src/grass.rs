use crate::cards::{Card, Cards, SAMPLES, Shape};
use crate::math::{add, cross, dot, mul, scale, sub, transform, unit, xyz};
use crate::{Details, Error, Glyph, IDENTITY, LiveGlyphs, Matrix, Surface, View};
use std::f64::consts::TAU;
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub struct Phases {
    pub gust: f64,
    pub wind: f64,
    pub gust_turns: f64,
    pub sway: f64,
    pub direction: [f32; 3],
}

impl Default for Phases {
    fn default() -> Self {
        Self { gust: 1., wind: 1., gust_turns: 0., sway: 0., direction: [0.94, 0., 0.34] }
    }
}

impl Phases {
    fn wave(&self, root: [f32; 3], time: f32) -> f32 {
        let phase = dot(root, self.direction) * 0.8;
        let first = (TAU * 847. / 4096.) as f32;
        let second = (TAU * 1890. / 4096.) as f32;
        let wave = -0.3 / first * (first * time - phase).cos()
            - 0.15 / second * (second * time - phase * 1.7 + root[0] * 0.3).cos();
        (self.wind * self.gust) as f32 * wave
    }
}

impl Details {
    pub(crate) fn gust(&self, world: [f32; 3]) -> f64 {
        self.phases.gust_turns + f64::from(self.phases.wave(world, (self.time % 4096.) as f32))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GrassBlade {
    pub root: [f32; 3],
    pub height: f32,
    pub color: u32,
    pub glyph: u32,
}

#[derive(Clone, Debug)]
pub struct GrassField {
    pub blades: Vec<GrassBlade>,
    pub transform: Matrix,
    pub color: u32,
    pub sway: f32,
    pub weight: u8,
    pub receives: bool,
    pub ascii_style: u8,
    pub ascii_set: u8,
    pub live: LiveGlyphs,
}

impl Default for GrassField {
    fn default() -> Self {
        Self {
            blades: Vec::new(),
            transform: IDENTITY,
            color: u32::MAX,
            sway: 1.,
            weight: 0,
            receives: true,
            ascii_style: 0,
            ascii_set: 0,
            live: LiveGlyphs::default(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Spans {
    ranges: [[f32; 2]; 32],
    pub share: f32,
}

impl Spans {
    fn row(v: f32) -> usize {
        (v * 32.).clamp(0., 31.) as usize
    }

    pub fn new(glyph: &Glyph, level: usize) -> Self {
        let mut ranges = [[f32::INFINITY, f32::NEG_INFINITY]; 32];
        for l in level..=(level + 1).min(6) {
            let w = (40usize >> l).max(1);
            let h = (64usize >> l).max(1);
            let step = (1 << l) as f32;
            let dx = [step / 40., 0.];
            let dy = [0., step / 64.];
            for y in 0..h {
                let ink =
                    |&x: &usize| glyph.ink([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32], dx, dy) > 0.25;
                let Some(first) = (0..w).find(ink) else { continue };
                let Some(last) = (first..w).rfind(ink) else { continue };
                let from = if first == 0 { f32::NEG_INFINITY } else { (first as f32 - 0.51) / w as f32 };
                let to = if last == w - 1 { f32::INFINITY } else { (last as f32 + 1.51) / w as f32 };
                let bottom = if y == h - 1 { 31 } else { Self::row((y as f32 + 1.51) / h as f32) };
                for row in &mut ranges[Self::row((y as f32 - 0.51) / h as f32)..=bottom] {
                    row[0] = row[0].min(from);
                    row[1] = row[1].max(to);
                }
            }
        }
        let share = ranges.iter().map(|r| (r[1].min(1.) - r[0].max(0.)).max(0.)).sum::<f32>() / 32.;
        Self { ranges, share }
    }

    fn span(&self, from: f32, to: f32) -> [f32; 2] {
        let mut row = Self::row(from.min(to));
        let mut span = self.ranges[row];
        let last = Self::row(from.max(to));
        while row < last {
            row += 1;
            span[0] = span[0].min(self.ranges[row][0]);
            span[1] = span[1].max(self.ranges[row][1]);
        }
        span
    }
}

#[derive(Debug)]
pub(crate) struct Rows {
    slack: f32,
    slope: [f32; 4],
    reach: [f32; 4],
}

fn edges([x, y, z, _]: [f32; 4]) -> [f32; 4] {
    [x, z - x, y, z - y]
}

impl Rows {
    pub(crate) fn new(card: &Card, size: [f32; 2]) -> Self {
        let largest = add(
            add(card.base.map(f32::abs), scale(card.dx.map(f32::abs), size[0])),
            scale(card.dy.map(f32::abs), size[1]),
        );
        let slack = largest[0].max(largest[1]).max(largest[2]) * 4e-6;
        let slope = edges(card.dx);
        let down = edges(card.dy);
        let reach = std::array::from_fn(|i| {
            SAMPLES.into_iter().map(|[x, y]| slope[i] * x + down[i] * y).fold(f32::NEG_INFINITY, f32::max) + slack
        });
        Self { slack, slope, reach }
    }

    fn cut<const N: usize>(mut range: [f32; 2], start: [f32; N], slope: [f32; N]) -> [f32; 2] {
        for (s, d) in start.into_iter().zip(slope) {
            let edge = -s / d;
            if d > 0. {
                range[0] = range[0].max(edge - 1.)
            }
            if d < 0. {
                range[1] = range[1].min(edge + 2.)
            }
        }
        range
    }

    pub(crate) fn columns(&self, card: &Card, row: [f32; 4], spans: &Spans) -> Range<usize> {
        let mut range = Self::cut([card.left as f32, card.right as f32], add(edges(row), self.reach), self.slope);
        if range[0] >= range[1] {
            return 0..0;
        }
        let at = add(row, scale(add(card.dx, card.dy), 0.5));
        let a = add(at, scale(card.dx, range[0]));
        let b = add(at, scale(card.dx, range[1]));
        let nearest = a[2].min(b[2]);
        if nearest > self.slack && a[2].max(b[2]).is_finite() {
            let v = a[1] / a[2];
            let w = b[1] / b[2];
            let error = self.slack / nearest;
            let [from, to] = spans.span(v.min(w) - error, v.max(w) + error);
            if from >= to {
                return 0..0;
            }
            let mut start = [1.; 2];
            let mut slope = [0.; 2];
            if from.is_finite() {
                start[0] = at[0] - from * at[2] + self.slack;
                slope[0] = card.dx[0] - from * card.dx[2];
            }
            if to.is_finite() {
                start[1] = to * at[2] - at[0] + self.slack;
                slope[1] = to * card.dx[2] - card.dx[0];
            }
            range = Self::cut(range, start, slope);
            if range[0] >= range[1] {
                return 0..0;
            }
        }
        range[0] as usize..range[1] as usize
    }
}

fn coprime_step(count: usize) -> usize {
    let mut step = ((count as f64 * ((5f64.sqrt() - 1.) / 2.)) as usize).max(1);
    while step > 1 {
        let (mut a, mut b) = (count, step);
        while b != 0 {
            (a, b) = (b, a % b)
        }
        if a == 1 {
            break;
        }
        step -= 1;
    }
    step
}

fn bend(pushers: &[[f32; 3]], root: [f32; 3]) -> [f32; 3] {
    let mut bend = [0.; 3];
    for &[x, z, radius] in pushers.iter().take(4) {
        let dx = root[0] - x;
        let dz = root[2] - z;
        let distance = (dx * dx + dz * dz).sqrt();
        if distance < radius && distance >= 1e-3 {
            let f = 1. - distance / radius;
            bend = add(bend, scale([dx / distance, 1., dz / distance], f * f));
        }
    }
    bend
}

fn rgb(c: u32) -> [f32; 3] {
    xyz(c.to_le_bytes().map(|v| f32::from(v) / 255.))
}

impl Cards {
    pub(crate) fn grass(&mut self, detail: &Details, view: &View, size: [usize; 2]) -> Result<(), Error> {
        let mut remaining = detail.limits.grass.min(250_000);
        let mut fields = 0;
        for field in &detail.grass {
            if field.blades.len() <= remaining {
                fields += 1;
                remaining -= field.blades.len();
            }
        }
        let mut available = (size[0] * size[1] * 16).max(65_536);
        remaining = detail.limits.grass.min(250_000);
        let phases = &detail.phases;
        for field in &detail.grass {
            if field.blades.len() > remaining {
                continue;
            }
            remaining -= field.blades.len();
            let budget = available / fields;
            fields -= 1;
            let mut area = budget;
            let step = coprime_step(field.blades.len());
            let mut index = 0;
            let axis = xyz(field.transform[1]);
            let height = dot(axis, axis).sqrt();
            let color = rgb(field.color);
            let live = field.live;
            let start = self.cards.len();
            let time = (detail.time % 4096.) as f32;
            let clock = detail.time * f64::from(live.rate) * 2. * std::f64::consts::PI
                + phases.gust_turns * f64::from(live.wind) * 1.5;
            let cycle = (clock % TAU) as f32;
            let surface = self.surfaces.len();
            self.surfaces.push(Surface {
                receives: field.receives,
                ascii_style: field.ascii_style & 7,
                ascii_set: field.ascii_set & 7,
                ..Surface::new(1, 0, 0)
            });
            for _ in &field.blades {
                let blade = field.blades[index];
                index += step;
                if index >= field.blades.len() {
                    index -= field.blades.len()
                }
                let key = (blade.glyph & 255) as usize + usize::from(field.weight) * 256;
                let Some(glyph) = detail.mask(key) else { continue };
                let [x, y, z] = blade.root;
                let root = xyz(transform(field.transform, [x, y, z, 1.]));
                let to_eye = sub(view.eye, root);
                let h = blade.height * height;
                let facing = if dot(to_eye, to_eye).sqrt() > 1e-4 { unit(to_eye) } else { [0., 0., 1.] };
                let side = cross([0., 1., 0.], facing);
                let right = if dot(side, side).sqrt() > 1e-3 { unit(side) } else { [1., 0., 0.] };
                let up = unit(cross(facing, right));
                #[allow(clippy::approx_constant)]
                let phase = (blade.glyph >> 24) as f32 / 255. * 6.2831;
                let sway = (phases.sway as f32 + root[0] * 0.7 + root[2] * 0.4 + phase).sin()
                    * 0.12
                    * field.sway
                    * phases.gust as f32;
                let push = bend(&detail.pushers, root);
                let wave = if live.enabled() {
                    let motion = (push[0] * push[0] + push[2] * push[2]).sqrt() + push[1];
                    (cycle + live.wind * 1.5 * phases.wave(root, time) + live.motion * motion * 3. + phase).sin()
                } else {
                    0.
                };
                let bent = [push[0], -push[1].min(1.) * 0.45, push[2]];
                let rise = scale(add(add(scale(up, 1. + 0.08 * wave), scale(right, sway)), bent), h);
                let across = scale(right, 0.625 * h);
                let tint = scale(mul(color, rgb(blade.color)), 1. + 0.12 * wave);
                let shape = Shape {
                    origin: sub(add(root, rise), scale(across, 0.5)),
                    across,
                    down: rise.map(|v| -v),
                    tint,
                    key,
                    surface,
                    share: 1.,
                };
                self.add(shape, glyph, view, size, &mut area)?;
                if area == 0 {
                    break;
                }
            }
            if self.cards.len() > start && (field.sway > 0. || live.rate > 0.) {
                self.animating = true
            }
            available -= budget - area;
        }
        Ok(())
    }
}
