use super::{
    passes,
    shader::{Arguments, Color, mix, number, positive, premultiplied},
    shader_fill,
    shader_texture::{Inputs, Texture},
    silhouette,
};
use std::{array::from_fn, f32::consts::TAU, ops::Range};

const WHITE: Color = [1.; 4];
const CLEAR: Color = [0.; 4];
const GRAY: [f32; 3] = [0.2126, 0.7152, 0.0722];
const RINGS: usize = 3;
const RAYS: usize = 12;
const FIRST_PROGRAM: u32 = 1 << 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Grayscale,
    Tint,
    Shimmer,
    Noise,
    Wave,
    Ripple,
    Pixellate,
    Mosaic,
    Glow,
    Silhouette,
    Identity,
    Scatter,
    Program(u32),
}

impl Kind {
    const EVERY: [Self; 12] = {
        use Kind::*;
        [Grayscale, Tint, Shimmer, Noise, Wave, Ripple, Pixellate, Mosaic, Glow, Silhouette, Identity, Scatter]
    };

    pub fn new(index: u32) -> Option<Self> {
        match index.checked_sub(FIRST_PROGRAM) {
            Some(program) => Some(Self::Program(program)),
            None => Self::EVERY.get(index as usize).copied(),
        }
    }

    fn index(self) -> u32 {
        match self {
            Self::Program(program) => FIRST_PROGRAM + program,
            kind => Self::EVERY.iter().position(|other| *other == kind).unwrap_or_default() as u32,
        }
    }
}

pub struct Shade<'a> {
    pub kind: Kind,
    pub time: f32,
    pub size: [f32; 2],
    pub arguments: Arguments,
    pub starts: &'a [f32],
    pub columns: usize,
    pub passes: &'a [f32],
    pub inputs: Inputs,
}

pub struct Content<'a> {
    pub pixels: &'a [[u8; 4]],
    pub columns: usize,
    pub rows: usize,
    pub origin: [f32; 2],
    pub density: [f32; 2],
}

fn floor(v: f32) -> f32 {
    let whole = v as i32 as f32;
    if whole > v { whole - 1. } else { whole }
}

fn random(x: f32, y: f32) -> f32 {
    let v = (x * 12.9898 + y * 78.233).sin() * 43_758.547;
    v - floor(v)
}

fn length([x, y]: [f32; 2]) -> f32 {
    (x * x + y * y).sqrt()
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn scatter_hash(n: u32) -> f32 {
    let n = (n << 13) ^ n;
    let n = n.wrapping_mul(n.wrapping_mul(n).wrapping_mul(15731).wrapping_add(789_221)).wrapping_add(1_376_312_589);
    (n & 0x7fff_ffff) as f32 / 0x7fff_ffff as f32
}

fn scatter_noise(x: f32, salt: u32) -> f32 {
    let cell = floor(x);
    let f = x - cell;
    let i = (cell as i32).wrapping_add(4096) as u32;
    let (a, b) = (scatter_hash(i.wrapping_mul(7).wrapping_add(salt)), scatter_hash(i.wrapping_add(1).wrapping_mul(7).wrapping_add(salt)));
    a + (b - a) * (f * f * (3. - 2. * f))
}

struct Piece {
    center: [f32; 2],
    scale: f32,
    alpha: f32,
    glow: f32,
}

struct Scatter {
    grid: [u32; 2],
    block: f32,
    salt: u32,
    time: f32,
    arguments: Arguments,
    direction: [f32; 2],
    far: f32,
}

impl Scatter {
    fn new(shade: &Shade<'_>, grid: [u32; 2], block: f32, salt: u32) -> Self {
        let mut a = shade.arguments;
        for v in &mut a[1][..3] {
            *v = v.max(0.);
        }
        a[3][1] = a[3][1].clamp(0., 1.);
        a[4][2] = a[4][2].clamp(0., 2.);
        a[4][3] = a[4][3].max(0.);
        let low = positive(a[5][0], 0.5);
        a[5] = [low, a[5][1].max(low), a[5][2].clamp(0., 0.99), a[5][3].max(0.)];
        a[6] = [positive(a[6][0], 1.), positive(a[6][1], 1.), a[6][2], positive(a[6][3], 1.)];
        a[7][1] = a[7][1].max(0.001);
        let [x, y, ..] = a[2];
        let given = length([x, y]);
        let direction = if given > 0. { [x / given, y / given] } else { [1., 0.] };
        let [w, h] = shade.size;
        let far = length([x.abs().max((x - w).abs()), y.abs().max((y - h).abs())]).max(1.);
        Self { grid, block, salt, time: shade.time, arguments: a, direction, far }
    }

    fn piece(&self, index: u32, origin: [f32; 2]) -> Option<Piece> {
        let a = &self.arguments;
        let cell = [(index % self.grid[0]) as f32, (index / self.grid[0]) as f32];
        let key = index.wrapping_mul(8).wrapping_add(self.salt);
        let r = |i| scatter_hash(key.wrapping_add(i));
        let [sweep, ragged, jitter, sway] = a[1];
        let [kick, floor_share, ..] = a[3];
        let [_, _, spread, drag] = a[4];
        let [low, high, fade_from, ramp] = a[5];
        let [scale_from, scale_to, glow_amount, glow_until] = a[6];
        let mut center = origin.map(|v| v + 0.5 * self.block);
        let still = || Some(Piece { center, scale: 1., alpha: 1., glow: 0. });
        let age_at = |front: f32, noise: f32, delay: f32| {
            let moment = ((0.64 * front + ragged * noise + jitter * delay) / (0.64 + ragged + jitter)).clamp(0., 1.);
            self.time - sweep * moment
        };
        let settled = |front| {
            if age_at(front, -0.001, 0.) <= 0. {
                return Some(still());
            }
            let latest = age_at(front, 1.001, 1.);
            let life = (low + (high - low)).max(a[7][1] * (0.7 + 0.6));
            (latest >= ramp && latest - ramp * 0.5 >= life).then_some(None)
        };
        let (front, wave, wind, bias) = if a[2][2] > 0. {
            let middle = [a[2][0], a[2][1]];
            let rel: [f32; 2] = from_fn(|i| (cell[i] + 0.5) * self.block - middle[i]);
            let distance = length(rel);
            let front = distance / self.far;
            if let Some(piece) = settled(front) {
                return piece;
            }
            let outward = if distance > 0.001 { rel.map(|v| v / distance) } else { [0., 1.] };
            let turn = rel[1].atan2(rel[0]) / TAU + 0.5;
            let wave = scatter_noise(turn * 11., self.salt.wrapping_add(41)) * 0.6 + scatter_noise(turn * 37. + front * 4., self.salt.wrapping_add(53)) * 0.4 - 0.5;
            (front, wave, outward.map(|v| v * a[4][0]), outward.map(|v| v * a[3][2]))
        } else {
            let direction = self.direction;
            let n: [f32; 2] = from_fn(|i| (cell[i] + 0.5) / self.grid[i] as f32);
            let front = (((n[0] - 0.5) * direction[0] + (n[1] - 0.5) * direction[1]) / (0.5 * (direction[0].abs() + direction[1].abs())) + 1.) * 0.5;
            if let Some(piece) = settled(front) {
                return piece;
            }
            let (across, along) = (1. - front, n[0] * direction[1].abs() + n[1] * direction[0].abs());
            let wave = scatter_noise((along + across * 0.35) * 5., self.salt.wrapping_add(11)) * 0.65 + scatter_noise(along * 19. - across * 3., self.salt.wrapping_add(29)) * 0.35 - 0.5;
            (front, wave, [a[4][0], a[4][1]], [a[3][2], a[3][3]])
        };
        let age = age_at(front, wave + 0.5, r(0));
        let own = if age <= 0. { 0. } else if ramp > 0. && age < ramp { age * age / (2. * ramp) } else { age - ramp * 0.5 };
        if own <= 0. {
            return still();
        }
        let life = r(1);
        if r(6) >= 1. - a[7][0] {
            let progress = own / (a[7][1] * (0.7 + 0.6 * life));
            if progress >= 1. {
                return None;
            }
            let pull = length(wind);
            if pull > 0. {
                for i in 0..2 {
                    center[i] += wind[i] / pull * 4. * progress * progress;
                }
            }
            return Some(Piece { center, scale: 1. - progress * progress, alpha: 1. - progress, glow: (1. - progress) * glow_amount * 0.55 });
        }
        let progress = own / (low + (high - low) * life);
        if progress >= 1. {
            return None;
        }
        let (sin, cos) = (r(2) * TAU).sin_cos();
        let strength = kick * (floor_share + (1. - floor_share) * r(3));
        let push = [cos * strength + bias[0] * kick, sin * strength + bias[1] * kick];
        let pull = wind.map(|v| v * (1. - spread * 0.5 + spread * r(4)));
        let swing = sway * progress * progress;
        let swing = [(own * 5.3 + r(5) * TAU).sin() * swing, (own * 4.1 + life * TAU).cos() * swing];
        for i in 0..2 {
            center[i] += swing[i] + if drag > 0.0001 {
                let terminal = pull[i] / drag;
                terminal * own + (push[i] - terminal) * ((1. - (-drag * own).exp()) / drag)
            } else {
                push[i] * own + 0.5 * pull[i] * own * own
            };
        }
        let scale = scale_from + (scale_to - scale_from) * smoothstep(0., 1., progress);
        Some(Piece { center, scale, alpha: 1. - smoothstep(fade_from, 1., progress), glow: (1. - smoothstep(0., glow_until, progress)) * glow_amount })
    }
}

fn lit([r, g, b, a]: Color, change: impl Fn(usize) -> f32) -> Color {
    let channels = [r, g, b];
    let [r, g, b] = from_fn(|i| (channels[i] + change(i)).max(0.).min(a));
    [r, g, b, a]
}

struct ScatterRow<'a> {
    first: &'a [[u8; 4]],
    second: &'a [[u8; 4]],
    columns: usize,
    above: f32,
    below: f32,
}

impl ScatterRow<'_> {
    fn covered(&self, x: f32) -> bool {
        if !(x > -1. && x < self.columns as f32) {
            return false;
        }
        let left = (x + 1.) as i32 - 1;
        let right = x - left as f32;
        if right >= 0. && right < 1. && self.above > 0. && self.below >= 0.
            && self.first.get(left as usize).is_some_and(|p| p[3] != 0)
        {
            return true;
        }
        self.sample::<1>(x)[0] > 0.
    }

    fn sample<const N: usize>(&self, x: f32) -> [f32; N] {
        if !(x > -1. && x < self.columns as f32) {
            return [0.; N];
        }
        let left = (x + 1.) as i32 - 1;
        let right = x - left as f32;
        let read = |pixel: &[u8; 4], i: usize| f32::from(pixel[4 - N + i]);
        if right == 0. && self.below == 0. {
            return self.first.get(left as usize).map_or([0.; N], |p| from_fn(|i| read(p, i) * self.above));
        }
        let mut color = [0.; N];
        for (row, weight) in [(self.first, self.above), (self.second, self.below)] {
            for (column, share) in [(left, (1. - right) * weight), (left + 1, right * weight)] {
                if let Some(pixel) = row.get(column as usize) {
                    for (i, sum) in color.iter_mut().enumerate() {
                        *sum += read(pixel, i) * share;
                    }
                }
            }
        }
        color
    }
}

impl Content<'_> {
    fn scatter_row(&self, y: f32) -> Option<ScatterRow<'_>> {
        if !(y > -1. && y < self.rows as f32) {
            return None;
        }
        let top = (y + 1.) as i32 - 1;
        let bottom = y - top as f32;
        let row = |i: i32| {
            if i < 0 || i as usize >= self.rows {
                return &self.pixels[..0];
            }
            let start = i as usize * self.columns;
            &self.pixels[start..start + self.columns]
        };
        Some(ScatterRow { first: row(top), second: row(top + 1), columns: self.columns, above: (1. - bottom) / 255., below: bottom / 255. })
    }


    fn texel(&self, x: i32, y: i32) -> Color {
        let inside = x >= 0 && y >= 0 && (x as usize) < self.columns;
        let pixel = if inside { self.pixels.get(y as usize * self.columns + x as usize) } else { None };
        pixel.map_or(CLEAR, |pixel| pixel.map(f32::from))
    }

    pub fn pixel(&self, x: usize, y: usize) -> Color {
        if x < self.columns && y < self.rows { self.texel(x as i32, y as i32).map(|v| v / 255.) } else { CLEAR }
    }

    pub fn sample(&self, position: [f32; 2]) -> Color {
        let x = position[0] * self.density[0] + self.origin[0] - 0.5;
        let y = position[1] * self.density[1] + self.origin[1] - 0.5;
        if !(x > -1. && y > -1. && x < self.columns as f32 && y < self.rows as f32) {
            return CLEAR;
        }
        let (left, top) = ((x + 1.) as i32 - 1, (y + 1.) as i32 - 1);
        let (right, bottom) = (x - left as f32, y - top as f32);
        let (above, below) = ((1. - bottom) / 255., bottom / 255.);
        let mut color = CLEAR;
        for (pixel, share) in [
            (self.texel(left, top), (1. - right) * above),
            (self.texel(left + 1, top), right * above),
            (self.texel(left, top + 1), (1. - right) * below),
            (self.texel(left + 1, top + 1), right * below),
        ] {
            for (sum, v) in color.iter_mut().zip(pixel) {
                *sum += v * share;
            }
        }
        color
    }

    fn covered(&self) -> [Range<i32>; 2] {
        let [mut left, mut top, mut right, mut bottom] = [i32::MAX, i32::MAX, 0, 0];
        for (y, row) in self.pixels.chunks_exact(self.columns).enumerate() {
            let shown = |pixel: &[u8; 4]| pixel[3] > 0;
            if let Some(first) = row.iter().position(shown) {
                let last = row.iter().rposition(shown).unwrap_or(first);
                (left, right) = (left.min(first as i32), right.max(last as i32 + 1));
                (top, bottom) = (top.min(y as i32), y as i32 + 1);
            }
        }
        [left..right, top..bottom]
    }

    fn each(&self, color: impl Fn([f32; 2], Color) -> Color) -> Vec<u8> {
        self.map_pixels(|position, pixel| color(position, pixel.map(|v| f32::from(v) / 255.)).map(|v| (v * 255. + 0.5) as u8))
    }

    fn map_pixels(&self, color: impl Fn([f32; 2], [u8; 4]) -> [u8; 4]) -> Vec<u8> {
        let point = |index: usize, axis: usize| (index as f32 + 0.5 - self.origin[axis]) / self.density[axis];
        let mut out = vec![0; self.pixels.len() * 4];
        let rows = out.as_chunks_mut::<4>().0.chunks_exact_mut(self.columns);
        for (y, (out, row)) in rows.zip(self.pixels.chunks_exact(self.columns)).enumerate() {
            for (x, (out, pixel)) in out.iter_mut().zip(row).enumerate() {
                let [r, g, b, a] = color([point(x, 0), point(y, 1)], *pixel);
                *out = [r.min(a), g.min(a), b.min(a), a];
            }
        }
        out
    }
}

impl Shade<'_> {
    fn number(&self, index: usize, fallback: f32) -> f32 {
        number(self.arguments[index][0], fallback)
    }

    fn tick(&self) -> f32 {
        (self.time * 24.).floor()
    }

    pub fn sign(&self, key: &mut Vec<u32>) {
        let time = if self.kind == Kind::Noise { self.tick() } else { self.time };
        key.extend([self.kind.index(), time.to_bits(), self.columns as u32, self.starts.len() as u32, self.passes.len() as u32]);
        key.extend(self.size.iter().chain(self.arguments.as_flattened()).chain(self.starts).chain(self.passes).map(|v| v.to_bits()));
        key.extend(self.inputs.iter().flat_map(|input| input.as_ref().map_or([0; 3], Texture::sign)));
    }

    pub fn moves(&self) -> bool {
        self.time != 0.
    }

    pub fn moves_in_steps(&self) -> bool {
        self.moves() && self.kind == Kind::Noise
    }

    pub fn finest(&self) -> f32 {
        let blurred = passes::finest(&passes::read(self.passes), self.kind != Kind::Identity);
        match self.kind {
            Kind::Silhouette => silhouette::finest(&self.arguments),
            Kind::Program(program) => blurred.min(shader_fill::finest(program, self.size, self.moves())),
            _ => blurred,
        }
    }

    pub fn draw(&self, content: &Content<'_>) -> Option<Vec<u8>> {
        let usable = content.columns > 0 && content.pixels.len() == content.columns * content.rows;
        if !usable || !content.density.iter().chain(&self.size).all(|v| v.is_finite() && *v > 0.) || !content.origin.iter().all(|v| v.is_finite()) {
            return None;
        }
        let shaded = match self.kind {
            Kind::Grayscale => {
                let amount = self.arguments[0][0].clamp(0., 1.);
                content.each(|_, [r, g, b, a]| {
                    let gray = r * GRAY[0] + g * GRAY[1] + b * GRAY[2];
                    mix([r, g, b, a], [gray, gray, gray, a], amount)
                })
            }
            Kind::Tint => {
                let ([r, g, b, _], amount) = (premultiplied(self.arguments[0], CLEAR), self.number(1, 1.).clamp(0., 1.));
                content.each(|_, color| mix(color, [r * color[3], g * color[3], b * color[3], color[3]], amount))
            }
            Kind::Shimmer => self.shimmer(content),
            Kind::Noise => {
                let (amount, tick) = (self.number(0, 0.08).clamp(0., 1.), self.tick());
                content.each(|position, color| {
                    let [x, y]: [f32; 2] = from_fn(|i| floor(position[i] * content.density[i]) + tick);
                    let grain = (random(x, y) - 0.5) * amount * color[3];
                    lit(color, |_| grain)
                })
            }
            Kind::Wave if content.pixels.len() == 1 => self.wave_pixel(content),
            Kind::Wave if content.rows >= 2 => self.wave_columns(content),
            Kind::Wave => {
                let (height, length, speed) = (self.number(0, 4.), self.number(1, 40.), self.number(2, 2.));
                content.each(|[x, y], _| content.sample([x, y + (x / length * TAU + self.time * speed).sin() * height]))
            }
            Kind::Ripple => self.ripple(content),
            Kind::Pixellate if content.pixels.len() == 1 => {
                let cell = self.number(0, 6.);
                let position = from_fn(|axis| (0.5 - content.origin[axis]) / content.density[axis]);
                let [r, g, b, a] = content.sample(position.map(|v| (floor(v / cell) + 0.5) * cell)).map(|v| (v * 255. + 0.5) as u8);
                vec![r.min(a), g.min(a), b.min(a), a]
            }
            Kind::Pixellate => {
                let cell = self.number(0, 6.);
                if content.columns >= 4 && content.rows >= 4 && cell.is_finite() && cell > 0.
                    && content.density.iter().all(|density| cell * density >= 3.)
                {
                    Self::pixellate_blocks(content, cell)
                } else {
                    content.each(|position, _| content.sample(position.map(|v| (floor(v / cell) + 0.5) * cell)))
                }
            }
            Kind::Mosaic => self.mosaic(content),
            Kind::Glow => self.glow(content),
            Kind::Silhouette => silhouette::draw(content, &self.arguments),
            Kind::Identity => content.pixels.as_flattened().to_vec(),
            Kind::Scatter => self.scatter(content),
            Kind::Program(program) => shader_fill::effect(program, self, content)?,
        };
        let passes = passes::read(self.passes);
        if passes.is_empty() {
            return Some(shaded);
        }
        Some(passes::draw(shaded.as_chunks().0, content.columns, content.origin, content.density, self.size, &passes))
    }

    fn wave_pixel(&self, content: &Content<'_>) -> Vec<u8> {
        let (height, length, speed) = (self.number(0, 4.), self.number(1, 40.), self.number(2, 2.));
        let [x, y] = from_fn(|axis| (0.5 - content.origin[axis]) / content.density[axis]);
        let y = y + (x / length * TAU + self.time * speed).sin() * height;
        let [r, g, b, a] = content.sample([x, y]).map(|v| (v * 255. + 0.5) as u8);
        vec![r.min(a), g.min(a), b.min(a), a]
    }

    fn wave_columns(&self, content: &Content<'_>) -> Vec<u8> {
        let (height, length, speed) = (self.number(0, 4.), self.number(1, 40.), self.number(2, 2.));
        let column = |x: usize| {
            let x = (x as f32 + 0.5 - content.origin[0]) / content.density[0];
            (x, (x / length * TAU + self.time * speed).sin() * height)
        };
        let mut local = [(0., 0.); 64];
        let heap;
        let columns = if content.columns <= local.len() {
            let columns = &mut local[..content.columns];
            for (x, value) in columns.iter_mut().enumerate() {
                *value = column(x);
            }
            &*columns
        } else {
            heap = (0..content.columns).map(column).collect::<Vec<_>>();
            &heap
        };
        let mut out = vec![0; content.pixels.len() * 4];
        for (y, row) in out.as_chunks_mut::<4>().0.chunks_exact_mut(content.columns).enumerate() {
            let y = (y as f32 + 0.5 - content.origin[1]) / content.density[1];
            for (pixel, &(x, dy)) in row.iter_mut().zip(columns) {
                let [r, g, b, a] = content.sample([x, y + dy]).map(|v| (v * 255. + 0.5) as u8);
                *pixel = [r.min(a), g.min(a), b.min(a), a];
            }
        }
        out
    }

    #[inline(never)]
    fn pixellate_blocks(content: &Content<'_>, cell: f32) -> Vec<u8> {
        let center = |v: f32| (floor(v / cell) + 0.5) * cell;
        let at = |index: usize, axis: usize| center((index as f32 + 0.5 - content.origin[axis]) / content.density[axis]);
        let mut out = vec![0; content.pixels.len() * 4];
        let pixels = out.as_chunks_mut::<4>().0;
        let mut previous = None;
        for row in 0..content.rows {
            let y = at(row, 1);
            let start = row * content.columns;
            if previous == Some(y.to_bits()) {
                pixels.copy_within(start - content.columns..start, start);
            } else {
                let line = &mut pixels[start..start + content.columns];
                let mut from = 0;
                while from < line.len() {
                    let x = at(from, 0);
                    let mut to = from + 1;
                    while to < line.len() && at(to, 0).to_bits() == x.to_bits() {
                        to += 1;
                    }
                    let [r, g, b, a] = content.sample([x, y]).map(|v| (v * 255. + 0.5) as u8);
                    line[from..to].fill([r.min(a), g.min(a), b.min(a), a]);
                    from = to;
                }
                previous = Some(y.to_bits());
            }
        }
        out
    }

    fn shimmer(&self, content: &Content<'_>) -> Vec<u8> {
        const SLANT: f32 = 0.3;
        let (light, width, period) = (premultiplied(self.arguments[0], WHITE), self.number(1, 0.35), self.number(2, 1.6));
        let span = (self.size[0] + self.size[1] * SLANT).max(1.);
        let turn = self.time / period;
        let band = (turn - turn.floor()) * (1. + 2. * width) - width;
        const STEP: usize = 16;
        let bounded = width > 0. && light[..3].iter().all(|v| v.is_finite());
        let mut out = vec![0; content.pixels.len() * 4];
        let rows = out.as_chunks_mut::<4>().0.chunks_exact_mut(content.columns);
        for (y, (row, source)) in rows.zip(content.pixels.chunks_exact(content.columns)).enumerate() {
            let y = (y as f32 + 0.5 - content.origin[1]) / content.density[1];
            let offset = |x: usize| {
                let x = (x as f32 + 0.5 - content.origin[0]) / content.density[0];
                (x + y * SLANT) / span - band
            };
            let (mut start, mut end) = (0, content.columns);
            if bounded {
                while start + STEP <= end && offset(start + STEP - 1) <= -width {
                    start += STEP;
                }
                while end >= start + STEP && offset(end - STEP) >= width {
                    end -= STEP;
                }
            }
            for range in [0..start, end..content.columns] {
                for (pixel, &[r, g, b, a]) in row[range.clone()].iter_mut().zip(&source[range]) {
                    *pixel = [r.min(a), g.min(a), b.min(a), a];
                }
            }
            for (x, (pixel, &input)) in row[start..end].iter_mut().zip(&source[start..end]).enumerate() {
                let far = (offset(start + x).abs() / width).clamp(0., 1.);
                let color = input.map(|v| f32::from(v) / 255.);
                let share = (1. - far * far * (3. - 2. * far)) * 0.6 * color[3];
                *pixel = lit(color, |i| light[i] * share).map(|v| (v * 255. + 0.5) as u8);
            }
        }
        out
    }

    fn ripple(&self, content: &Content<'_>) -> Vec<u8> {
        let [x, y, given, _] = self.arguments[0];
        let origin = if given > 0. { [x, y] } else { self.size.map(|v| v / 2.) };
        let (height, frequency, decay) = (self.number(1, 12.), self.number(2, 15.), self.number(3, 8.));
        let (speed, elapsed) = (self.number(4, 1200.), self.time % self.number(5, 1.2));
        content.map_pixels(|position, color| {
            let away: [f32; 2] = from_fn(|i| position[i] - origin[i]);
            let far = length(away);
            let t = elapsed - far / speed;
            if t <= 0. {
                return color;
            }
            let rise = (frequency * t).sin() * (-decay * t).exp();
            let push = if far > 0. { height * rise / far } else { 0. };
            let [r, g, b, a] = content.sample(from_fn(|i| position[i] + away[i] * push));
            let light = 0.3 * rise * a;
            [r + light, g + light, b + light, a].map(|v| (v * 255. + 0.5) as u8)
        })
    }

    fn mosaic(&self, content: &Content<'_>) -> Vec<u8> {
        let grid: [f32; 2] = from_fn(|i| self.arguments[0][i].floor().max(1.));
        let (step, coarse, fine) = (self.number(1, 0.08), positive(self.arguments[2][0], 2.), positive(self.arguments[2][1], 4.));
        let cell: [f32; 2] = from_fn(|i| self.size[i] / grid[i]);
        let rows = self.starts.len().checked_div(self.columns).unwrap_or(0);
        let width = content.columns;
        let point = |index: usize, axis: usize| (index as f32 + 0.5 - content.origin[axis]) / content.density[axis];
        let mut out = vec![0; content.pixels.len() * 4];
        let pixels = out.as_chunks_mut::<4>().0;
        let clamp = |[r, g, b, a]: [u8; 4]| [r.min(a), g.min(a), b.min(a), a];
        let reveal = |line: &mut [[u8; 4]], start: usize| {
            for (pixel, &source) in line.iter_mut().zip(&content.pixels[start..]) {
                *pixel = clamp(source);
            }
        };
        let at = |v: f32, i: usize, count: usize| {
            let index = floor(v / cell[i]).max(0.).min(grid[i] - 1.);
            (((index + 0.5) / grid[i] * count as f32) as usize).min(count - 1)
        };
        let stage = self.time / step;
        let mut runs = Vec::new();
        if rows == 0 {
            if stage < 0. {
                return out;
            }
            if stage >= 2. {
                reveal(pixels, 0);
                return out;
            }
            runs.push((0, width, 0));
        } else {
            let mut from = 0;
            let mut column = at(point(0, 0), 0, self.columns);
            for x in 1..width {
                let next = at(point(x, 0), 0, self.columns);
                if next != column {
                    runs.push((from, x, column));
                    from = x;
                    column = next;
                }
            }
            runs.push((from, width, column));
        }
        let center = |v: f32, i: usize, parts: f32| {
            let block = cell[i] / parts;
            let shift = self.arguments[3][i] * block;
            (floor((v - shift) / block) + 0.5) * block + shift
        };
        let mut centers: [Option<Vec<f32>>; 2] = [None, None];
        let mut previous: Option<(usize, [u32; 2])> = None;
        for y in 0..content.rows {
            let py = point(y, 1);
            let row = if rows == 0 { 0 } else { at(py, 1, rows) };
            let cy = [coarse, fine].map(|parts| center(py, 1, parts));
            for &(from, to, column) in &runs {
                let stage = if rows == 0 { stage } else { (self.time - self.starts[row * self.columns + column]) / step };
                if stage < 0. {
                    continue;
                }
                let start = y * width + from;
                let end = y * width + to;
                if stage >= 2. {
                    reveal(&mut pixels[start..end], start);
                    continue;
                }
                let kind = if stage < 1. { 0 } else { 1 };
                if let Some((last, ys)) = previous && last == row && ys[kind] == cy[kind].to_bits() {
                    pixels.copy_within(start - width..end - width, start);
                } else {
                    let xs = centers[kind].get_or_insert_with(|| {
                        let parts = [coarse, fine][kind];
                        (0..width).map(|x| center(point(x, 0), 0, parts)).collect()
                    });
                    let mut offset = start;
                    for span in xs[from..to].chunk_by(|a, b| a.to_bits() == b.to_bits()) {
                        let sample = content.sample([span[0], cy[kind]]).map(|v| (v * 255. + 0.5) as u8);
                        pixels[offset..offset + span.len()].fill(clamp(sample));
                        offset += span.len();
                    }
                }
            }
            previous = Some((row, cy.map(f32::to_bits)));
        }
        out
    }

    fn scatter(&self, content: &Content<'_>) -> Vec<u8> {
        self.scatter_at_rest(content).unwrap_or_else(|| self.scatter_pieces(content))
    }

    fn scatter_at_rest(&self, content: &Content<'_>) -> Option<Vec<u8>> {
        let &[columns, rows, block, ..] = self.starts else { return None };
        let count = columns.max(0.) as u64 * rows.max(0.) as u64;
        let map = [content.columns, content.rows].map(|side| side as f32);
        let covers = |axis: usize, count: f32| {
            count.floor() * block >= self.size[axis]
                && block * content.density[axis] >= 1.
                && content.origin[axis] == 0.
                && (self.size[axis] * content.density[axis] - map[axis]).abs() < 0.5
        };
        let still = self.time <= 0. && block > 0. && (block * 8.).fract() == 0. && (1..=1 << 22).contains(&count) && covers(0, columns) && covers(1, rows);
        if !still || content.pixels.iter().any(|pixel| pixel[3] != u8::MAX) {
            return None;
        }
        let end = |axis: usize| {
            let last = ((map[axis] / (block * content.density[axis])).ceil() - 1.) * block;
            if (last + 0.25 * block) * content.density[axis] - 0.5 < map[axis] { map[axis] as usize } else { (last * content.density[axis]).round() as usize }
        };
        let (right, bottom) = (end(0), end(1));
        let mut shown = content.pixels.as_flattened().to_vec();
        shown[bottom * content.columns * 4..].fill(0);
        if right < content.columns {
            shown.chunks_exact_mut(content.columns * 4).for_each(|row| row[right * 4..].fill(0));
        }
        Some(shown)
    }

    fn scatter_pieces(&self, content: &Content<'_>) -> Vec<u8> {
        let &[columns, rows, block, ..] = self.starts else { return vec![0; content.pixels.len() * 4] };
        let (columns, rows) = (columns.max(0.).min(4096. * 4096.) as u32, rows.max(0.).min(4096. * 4096.) as u32);
        let count = columns.saturating_mul(rows);
        if count == 0 || count > 1 << 22 || !(block > 0. && block.is_finite()) {
            return vec![0; content.pixels.len() * 4];
        }
        let given = self.arguments[0][1];
        let salt = if given != 0. { given.max(0.) as u32 } else { columns.wrapping_mul(257).wrapping_add(rows.wrapping_mul(131)) % 60_000 };
        let scatter = Scatter::new(self, [columns, rows], block, salt);
        let mut sum = Vec::new();
        let mut horizontal = vec![0.; content.columns];
        let pixels = [content.columns as f32, content.rows as f32];
        let covered = content.covered();
        let near = |count: u32, axis: usize| {
            let (side, Range { start, end }) = (block * content.density[axis], &covered[axis]);
            let (before, after) = (*start as f32 - side - 1., *end as f32 + 1.);
            let inside = |index: &u32| (before..after).contains(&(*index as f32 * side + content.origin[axis]));
            let first = (0..count).find(inside).unwrap_or(count);
            first..(first..count).find(|index| !inside(index)).unwrap_or(count)
        };
        let (near_x, near_y) = (near(columns, 0), near(rows, 1));
        for index in near_y.flat_map(|row| near_x.clone().map(move |column| row * columns + column)) {
            let origin = [(index % columns) as f32 * block, (index / columns) as f32 * block];
            let sample = |axis: usize, offset: f32| (origin[axis] + offset * block) * content.density[axis] + content.origin[axis] - 0.5;
            if !content.scatter_row(sample(1, 0.5)).is_some_and(|row| row.covered(sample(0, 0.5))) {
                let (x0, x1, y0, y1) = (sample(0, 0.25), sample(0, 0.75), sample(1, 0.25), sample(1, 0.75));
                if x1 <= -1. || x0 >= pixels[0] || y1 <= -1. || y0 >= pixels[1] {
                    continue;
                }
                let empty = |y| content.scatter_row(y).is_none_or(|row| row.sample::<1>(x0)[0] <= 0. && row.sample::<1>(x1)[0] <= 0.);
                if empty(y0) && empty(y1) {
                    continue;
                }
            }
            let Some(piece) = scatter.piece(index, origin) else { continue };
            let half = block * piece.scale * 0.5;
            if !(half > 0.) || piece.alpha <= 0. {
                continue;
            }
            let span = |axis: usize| {
                let edge = |v: f32| (v * content.density[axis] + content.origin[axis]).round().clamp(0., pixels[axis]);
                let (from, to) = (edge(piece.center[axis] - half), edge(piece.center[axis] + half));
                (from as usize, (to.max(from + 1.)).min(pixels[axis]) as usize)
            };
            let ((left, right), (top, bottom)) = (span(0), span(1));
            if left == right || top == bottom {
                continue;
            }
            let source = |axis: usize, pixel: usize| {
                let point = (pixel as f32 + 0.5 - content.origin[axis]) / content.density[axis];
                sample(axis, ((point - piece.center[axis] + half) / (2. * half)).clamp(0., 1.))
            };
            let horizontal = &mut horizontal[left..right];
            for (i, value) in horizontal.iter_mut().enumerate() {
                *value = source(0, left + i);
            }
            let plain = piece.alpha == 1. && piece.glow == 0.;
            for y in top..bottom {
                let Some(row) = content.scatter_row(source(1, y)) else { continue };
                if sum.is_empty() {
                    sum.resize(content.pixels.len(), CLEAR);
                }
                let start = y * content.columns + left;
                for (under, &x) in sum[start..].iter_mut().zip(horizontal.iter()) {
                    let mut color = row.sample::<4>(x);
                    let alpha = color[3];
                    if plain {
                        if color == CLEAR {
                            continue;
                        }
                        for v in &mut color[..3] {
                            *v = v.min(alpha);
                        }
                        if alpha == 1. || *under == CLEAR {
                            *under = color;
                            continue;
                        }
                    } else {
                        let glow = piece.glow * alpha;
                        color = from_fn(|i| if i < 3 { (color[i] + glow).min(alpha) * piece.alpha } else { alpha * piece.alpha });
                    }
                    *under = from_fn(|i| color[i] + under[i] * (1. - color[3]));
                }
            }
        }
        let mut out = vec![0; content.pixels.len() * 4];
        for (pixel, color) in out.as_chunks_mut::<4>().0.iter_mut().zip(sum) {
            if color[3] == 0. {
                continue;
            }
            let [r, g, b, a] = color.map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
            *pixel = [r.min(a), g.min(a), b.min(a), a];
        }
        out
    }

    fn glow(&self, content: &Content<'_>) -> Vec<u8> {
        let (light, radius, strength) = (premultiplied(self.arguments[0], WHITE), self.number(1, 6.).clamp(1., 24.), self.number(2, 0.8).clamp(0., 2.));
        let mut taps = Vec::with_capacity(RINGS * RAYS * 4);
        let mut total = 0.;
        for ring in 1..=RINGS {
            let (reach, weight) = (radius * ring as f32 / RINGS as f32, 1. - (ring - 1) as f32 * 0.3);
            for ray in 0..RAYS {
                let (sin, cos) = ((ray as f32 + ring as f32 * 0.5) * TAU / RAYS as f32).sin_cos();
                let (x, y) = (cos * reach * content.density[0], sin * reach * content.density[1]);
                let (left, top) = (floor(x), floor(y));
                let (across, down) = (x - left, y - top);
                for (dx, dy, share) in [(0, 0, (1. - across) * (1. - down)), (1, 0, across * (1. - down)), (0, 1, (1. - across) * down), (1, 1, across * down)] {
                    taps.push((left as isize + dx, top as isize + dy, share * weight));
                }
                total += weight;
            }
        }
        let alphas: Vec<_> = content.pixels.iter().map(|pixel| f32::from(pixel[3])).collect();
        let spans: Vec<_> = alphas.chunks_exact(content.columns).map(|row| {
            let first = row.iter().position(|a| *a != 0.)?;
            let last = row.iter().rposition(|a| *a != 0.)?;
            Some((first as isize, &row[first..=last]))
        }).collect();
        let mut near = vec![0.; content.columns];
        let mut out = Vec::with_capacity(content.pixels.len() * 4);
        for (y, row) in content.pixels.chunks_exact(content.columns).enumerate() {
            near.fill(0.);
            for (dx, dy, share) in &taps {
                let Some(from) = y.checked_add_signed(*dy).filter(|from| *from < content.rows) else { continue };
                let Some((first, source)) = spans[from] else { continue };
                let offset = first - dx;
                let Some(target) = near.get_mut(offset.max(0) as usize..) else { continue };
                let Some(source) = source.get((-offset).max(0) as usize..) else { continue };
                for (sum, alpha) in target.iter_mut().zip(source) {
                    *sum += alpha * share;
                }
            }
            for (pixel, near) in row.iter().zip(&near) {
                let halo = (near / total * strength * 1.5).min(255.) * (1. - f32::from(pixel[3]) / 255.);
                let [r, g, b, a]: [u8; 4] = from_fn(|i| (f32::from(pixel[i]) + light[i] * halo + 0.5) as u8);
                out.extend([r.min(a), g.min(a), b.min(a), a]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [200, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 200, 255];
    const EMPTY: [u8; 4] = [0; 4];

    fn arguments(given: &[[f32; 4]]) -> Arguments {
        from_fn(|i| given.get(i).copied().unwrap_or_default())
    }

    fn draw(kind: Kind, time: f32, given: &[[f32; 4]], starts: &[f32], side: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<[u8; 4]> {
        let pixels: Vec<_> = (0..side * side).map(|i| pixel(i % side, i / side)).collect();
        let content = Content { pixels: &pixels, columns: side, rows: side, origin: [0.; 2], density: [1.; 2] };
        let shade = Shade { kind, time, size: [side as f32; 2], arguments: arguments(given), starts, columns: starts.len(), passes: &[], inputs: Inputs::default() };
        shade.draw(&content).unwrap().as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn a_glow_is_the_same_wherever_its_view_stands() {
        let glow = |side: usize, x: usize, y: usize| {
            let block = |column: usize, row: usize| {
                let (column, row) = (column.wrapping_sub(x), row.wrapping_sub(y));
                if column < 6 && row < 4 && column != row { RED } else { EMPTY }
            };
            draw(Kind::Glow, 0., &[[1.; 4], [8., 0., 0., 0.]], &[], side, block)
        };
        let middle = glow(48, 20, 22);
        assert!(middle[22 * 48 + 14][3] > 0 && middle[22 * 48 + 20][3] > 0);
        for (side, x, y) in [(48, 0, 0), (48, 42, 44), (48, 3, 40), (12, 0, 5), (12, 6, 8), (7, 1, 3)] {
            let moved = glow(side, x, y);
            for row in 0..side {
                for column in 0..side {
                    let from = (row + 22).checked_sub(y).zip((column + 20).checked_sub(x)).filter(|(row, column)| *row < 48 && *column < 48);
                    let expected = from.map_or(EMPTY, |(row, column)| middle[row * 48 + column]);
                    assert_eq!(moved[row * side + column], expected, "{side} {x} {y} {column} {row}");
                }
            }
        }
    }

    #[test]
    fn color_effects_keep_the_coverage() {
        let half = |_, _| [100, 0, 0, 128];
        assert_eq!(draw(Kind::Grayscale, 0., &[[1., 0., 0., 0.]], &[], 2, half), [[21, 21, 21, 128]; 4]);
        assert_eq!(draw(Kind::Grayscale, 0., &[], &[], 2, half), [[100, 0, 0, 128]; 4]);
        assert_eq!(draw(Kind::Tint, 0., &[[0., 0., 1., 1.]], &[], 2, half), [[0, 0, 128, 128]; 4]);
        assert_eq!(draw(Kind::Tint, 0., &[[0., 0., 1., 1.], [0.5, 0., 0., 0.]], &[], 2, half), [[50, 0, 64, 128]; 4]);
        for pixel in draw(Kind::Noise, 0.3, &[[1., 0., 0., 0.]], &[], 16, half) {
            assert!(pixel[3] == 128 && pixel[..3].iter().all(|v| *v <= 128), "{pixel:?}");
        }
        assert_eq!(draw(Kind::Noise, 0.3, &[], &[], 8, |_, _| EMPTY), [EMPTY; 64]);
    }

    #[test]
    fn a_shimmer_crosses_the_view_and_leaves_it() {
        let bright = |time: f32| {
            let row = draw(Kind::Shimmer, time, &[[0.; 4], [0.2, 0., 0., 0.], [1., 0., 0., 0.]], &[], 40, |_, _| RED);
            (0..40).filter(|x| row[*x][1] > 60).collect::<Vec<_>>()
        };
        let (early, late) = (bright(0.4), bright(0.7));
        assert!(!early.is_empty() && !late.is_empty() && early[0] < late[0], "{early:?} {late:?}");
        assert!(bright(0.).is_empty());
        assert_eq!(bright(0.4), bright(5.4));
    }

    #[test]
    fn a_wave_moves_rows_and_shows_nothing_outside_the_content() {
        let given = [[4., 0., 0., 0.], [1e6, 0., 0., 0.], [1., 0., 0., 0.]];
        let row = |_, y| if y == 10 { RED } else { EMPTY };
        let shown = draw(Kind::Wave, TAU / 4., &given, &[], 20, row);
        assert_eq!((shown[6 * 20 + 5], shown[10 * 20 + 5]), (RED, EMPTY));
        let full = draw(Kind::Wave, TAU / 4., &given, &[], 20, |_, _| RED);
        assert_eq!((full[15 * 20 + 5], full[17 * 20 + 5]), (RED, EMPTY));
    }

    #[test]
    fn wave_columns_match_per_pixel_sampling() {
        let mut rng = 43u32;
        for (columns, rows) in [(1, 1), (1, 2), (3, 5), (8, 8), (12, 17), (63, 2), (64, 3), (65, 2), (1024, 1), (16, 16), (1, 300), (127, 51)] {
            let pixels: Vec<_> = (0..columns * rows).map(|_| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let [r, g, b, a] = rng.to_le_bytes();
                [r.min(a), g.min(a), b.min(a), a]
            }).collect();
            for density in [[0.75, 1.25], [1., 1.], [2., 2.], [0.03125, 9.25]] {
                for origin in [[0., 0.], [0.3, -1.7], [73.25, -8.5]] {
                    let content = Content { pixels: &pixels, columns, rows, origin, density };
                    for (height, length, speed, time) in [(4., 40., 2., 0.3), (13., 19., 1.5, 0.8), (-4., -40., -2., 1.5), (1e-38, 1e-38, 1e-38, 1e-38), (1e6, 1e6, 1e6, 1e6)] {
                        let given = [[height, 0., 0., 0.], [length, 0., 0., 0.], [speed, 0., 0., 0.]];
                        let shade = Shade { kind: Kind::Wave, time, size: [columns as f32, rows as f32], arguments: arguments(&given), starts: &[], columns: 0, passes: &[], inputs: Inputs::default() };
                        let expected = content.each(|[x, y], _| content.sample([x, y + (x / length * TAU + time * speed).sin() * height]));
                        assert_eq!(shade.draw(&content).unwrap(), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn shimmer_matches_the_light_of_every_pixel() {
        let mut rng = 47u32;
        for (columns, rows) in [(1, 1), (15, 2), (16, 2), (17, 3), (31, 2), (32, 2), (33, 3), (127, 9), (400, 5)] {
            let pixels: Vec<_> = (0..columns * rows).map(|_| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                rng.to_le_bytes()
            }).collect();
            for (density, origin) in [([1., 1.], [0., 0.]), ([2., 2.], [0.3, -1.7]), ([0.75, 1.25], [73.25, -8.5])] {
                let content = Content { pixels: &pixels, columns, rows, origin, density };
                let size = [columns as f32 / density[0], rows as f32 / density[1]];
                for (light, width, period) in [([1., 1., 1., 0.3], 0.35, 2.), ([1., 0.4, 0., 1.], 0.02, 1.6), ([0.2, 0.9, 1., 0.7], 3., 0.7), ([1., 1., 1., 1.], -0.2, 1.)] {
                    for step in 0..24 {
                        let time = step as f32 * 0.09;
                        let given = [light, [width, 0., 0., 0.], [period, 0., 0., 0.]];
                        let shade = Shade { kind: Kind::Shimmer, time, size, arguments: arguments(&given), starts: &[], columns: 0, passes: &[], inputs: Inputs::default() };
                        let (ink, width, period) = (premultiplied(shade.arguments[0], WHITE), shade.number(1, 0.35), shade.number(2, 1.6));
                        let span = (size[0] + size[1] * 0.3).max(1.);
                        let turn = time / period;
                        let band = (turn - turn.floor()) * (1. + 2. * width) - width;
                        let expected = content.each(|[x, y], color| {
                            let far = (((x + y * 0.3) / span - band).abs() / width).clamp(0., 1.);
                            let share = (1. - far * far * (3. - 2. * far)) * 0.6 * color[3];
                            lit(color, |i| ink[i] * share)
                        });
                        assert_eq!(shade.draw(&content).unwrap(), expected, "{columns}x{rows}, {density:?}, {width}, {time}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_ripple_starts_at_its_origin_and_repeats() {
        let given = [[5.5, 5.5, 1., 0.], [3., 0., 0., 0.], [15., 0., 0., 0.], [1., 0., 0., 0.], [100., 0., 0., 0.], [1., 0., 0., 0.]];
        let shown = |time: f32| draw(Kind::Ripple, time, &given, &[], 40, |_, _| RED);
        assert_eq!(shown(0.), vec![RED; 1600]);
        let early = shown(0.1);
        assert!(early[5 * 40 + 5][1] > 30);
        assert_eq!(early[5 * 40 + 35], RED);
        assert_eq!(early, shown(1.1).iter().zip(&early).map(|(a, b)| if (0..4).all(|i| a[i].abs_diff(b[i]) <= 1) { *b } else { *a }).collect::<Vec<_>>());
    }

    #[test]
    fn blocks_show_the_content_at_their_centre() {
        let halves = |x, _| if x < 2 { RED } else { BLUE };
        let shown = draw(Kind::Pixellate, 0., &[[4., 0., 0., 0.]], &[], 8, halves);
        assert_eq!(shown[0], [100, 0, 100, 255]);
        assert!(shown.iter().enumerate().all(|(i, pixel)| *pixel == if i % 8 < 4 { shown[0] } else { BLUE }));
    }

    #[test]
    fn pixellate_spans_match_per_pixel_sampling() {
        let mut rng = 43u32;
        for (columns, rows) in [(1, 1), (1, 300), (3, 5), (4, 4), (7, 9), (12, 17), (63, 2), (64, 3), (65, 8), (1024, 1), (16, 16), (127, 51)] {
            let pixels: Vec<_> = (0..columns * rows).map(|_| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let [r, g, b, a] = rng.to_le_bytes();
                [r.min(a), g.min(a), b.min(a), a]
            }).collect();
            for density in [[0.75, 1.25], [1., 1.], [2., 2.], [0.03125, 9.25], [f32::MIN_POSITIVE, 2.], [f32::MAX, f32::MAX]] {
                for origin in [[0., 0.], [0.3, -1.7], [73.25, -8.5], [f32::MAX, -f32::MAX]] {
                    let content = Content { pixels: &pixels, columns, rows, origin, density };
                    for given in [0., 0.25, 1., 2., 3., 6., 7.25, 64., -7., f32::MIN_POSITIVE, f32::MAX, f32::INFINITY, f32::NAN] {
                        let shade = Shade { kind: Kind::Pixellate, time: 0., size: [columns as f32, rows as f32], arguments: arguments(&[[given, 0., 0., 0.]]), starts: &[], columns: 0, passes: &[], inputs: Inputs::default() };
                        let cell = shade.number(0, 6.);
                        let expected = content.each(|position, _| content.sample(position.map(|v| (floor(v / cell) + 0.5) * cell)));
                        assert_eq!(shade.draw(&content).unwrap(), expected, "{columns}x{rows}, {origin:?}, {density:?}, {given}");
                    }
                }
            }
        }
    }

    #[test]
    fn pixellate_preserves_following_blur_passes() {
        let (columns, rows) = (32, 24);
        let pixels: Vec<_> = (0..columns * rows).map(|i| {
            let a = (i * 13 + 19) as u8;
            [(i as u8).min(a), ((i * 3) as u8).min(a), ((i * 7) as u8).min(a), a]
        }).collect();
        let content = Content { pixels: &pixels, columns, rows, origin: [0.3, -1.7], density: [1., 2.] };
        let size = [32., 12.];
        let reference = content.each(|position, _| content.sample(position.map(|v| (floor(v / 6.) + 0.5) * 6.)));
        for given in [&[1.2, 0.8, 0., 0., 0., 0., 0.][..], &[2., 1., 3., 0., 0., 0., 0., 1., 2., 4., 1., 1., 20., 8.][..]] {
            let shade = Shade { kind: Kind::Pixellate, time: 0., size, arguments: arguments(&[[6., 0., 0., 0.]]), starts: &[], columns: 0, passes: given, inputs: Inputs::default() };
            let expected = passes::draw(reference.as_chunks().0, columns, content.origin, content.density, size, &passes::read(given));
            assert_eq!(shade.draw(&content).unwrap(), expected);
        }
    }

    #[test]
    fn a_mosaic_reveals_each_cell_from_its_own_start() {
        let given = [[2., 1., 0., 0.], [1., 0., 0., 0.]];
        let stripes = |x, _| if x % 4 < 2 { RED } else { BLUE };
        let shown = |time: f32| draw(Kind::Mosaic, time, &given, &[0., 5.], 16, stripes);
        let first = shown(0.5);
        assert!(first[..4].iter().all(|pixel| *pixel == first[0]) && first[0] != RED);
        assert_eq!(first[8..16], [EMPTY; 8]);
        let sharp = shown(2.);
        assert_eq!((sharp[0], sharp[2], sharp[12]), (RED, BLUE, EMPTY));
        assert_eq!(shown(7.)[8..12], [RED, RED, BLUE, BLUE]);
    }

    fn scatter(time: f32, given: &[[f32; 4]], side: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<[u8; 4]> {
        let block = given.first().map_or(2., |first| first[0]);
        let cells = (side as f32 / block).ceil();
        draw(Kind::Scatter, time, given, &[cells, cells, block], side, pixel)
    }

    #[test]
    fn an_opaque_scatter_that_has_not_started_is_drawn_without_its_blocks() {
        let given = [[2., 0., 480000., 0.], [0.38, 0.16, 0.18, 9.], [-1., 0., 0., 0.], [125., 0.35, -0.3, -0.45], [-1500., -870., 0.8, 3.9], [0.32, 0.6, 0.3, 0.], [1.5, 0.25, 0.22, 0.35], [0.96, 0.09, 0., 0.]];
        for (columns, rows) in [(61, 47), (64, 33), (97, 50), (1, 1)] {
            let pixels: Vec<_> = (0..columns * rows).map(|i| [(i % 251) as u8, (i * 7 % 241) as u8, (i * 13 % 239) as u8, 255]).collect();
            for density in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
                let content = Content { pixels: &pixels, columns, rows, origin: [0.; 2], density: [density; 2] };
                let size = [columns as f32 / density, rows as f32 / density];
                for block in [1., 2., 2.5, 3., 4., 5., 6., 8.] {
                    let starts = [(size[0] / block).ceil(), (size[1] / block).ceil(), block];
                    let shade = Shade { kind: Kind::Scatter, size, time: 0., arguments: arguments(&given), starts: &starts, columns: 0, passes: &[], inputs: Inputs::default() };
                    assert!(shade.scatter_at_rest(&content) == Some(shade.scatter_pieces(&content)), "{columns}x{rows}, density {density}, block {block}");
                }
            }
        }
    }

    #[test]
    fn a_scatter_holds_the_content_before_the_front_reaches_it() {
        let given = [[4., 1., 0., 0.], [1., 0., 0., 0.], [1., 0., 0., 0.], [0.; 4], [0.; 4], [0.1, 0.1, 0., 0.]];
        let halves = |x, _| if x < 16 { RED } else { BLUE };
        assert_eq!(scatter(0., &given, 32, halves), (0..32 * 32).map(|i| halves(i % 32, 0)).collect::<Vec<_>>());
        let early = scatter(0.3, &given, 32, halves);
        assert!(early[..8].iter().all(|pixel| *pixel == EMPTY), "{:?}", &early[..8]);
        assert!(early[24..32].iter().all(|pixel| *pixel == BLUE));
        assert!(scatter(2., &given, 32, halves).iter().all(|pixel| *pixel == EMPTY));
    }

    #[test]
    fn scattered_blocks_fly_with_the_wind_and_fade() {
        let given = [[4., 1., 0., 0.], [0.; 4], [1., 0., 0., 0.], [0.; 4], [0., -40., 0., 0.], [1., 1., 0.2, 0.]];
        let dot = |x: usize, y: usize| if (12..16).contains(&x) && (16..20).contains(&y) { RED } else { EMPTY };
        let shown = scatter(0.5, &given, 32, dot);
        let ink: Vec<_> = (0..32 * 32).filter(|i| shown[*i][3] > 0).collect();
        assert!(!ink.is_empty() && ink.iter().all(|i| i / 32 >= 11 && i / 32 < 15), "{ink:?}");
        assert!(ink.iter().all(|i| shown[*i][3] < 255 && shown[*i][0] <= shown[*i][3]));
    }

    #[test]
    fn a_radial_scatter_leaves_the_centre_first() {
        let given = [[4., 1., 0., 0.], [1., 0., 0., 0.], [16., 16., 1., 0.], [0.; 4], [0.; 4], [0.1, 0.1, 0., 0.]];
        let shown = scatter(0.3, &given, 32, |_, _| RED);
        assert_eq!((shown[16 * 32 + 16], shown[0]), (EMPTY, RED));
    }

    fn scatter_block_by_block(shade: &Shade<'_>, content: &Content<'_>) -> Vec<u8> {
        let &[columns, rows, block, ..] = shade.starts else { return Vec::new() };
        let scatter = Scatter::new(shade, [columns as u32, rows as u32], block, shade.arguments[0][1] as u32);
        let mut sum = vec![CLEAR; content.pixels.len()];
        for index in 0..columns as u32 * rows as u32 {
            let origin = [(index % columns as u32) as f32 * block, (index / columns as u32) as f32 * block];
            let empty = [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].iter().all(|at| content.sample([origin[0] + at[0] * block, origin[1] + at[1] * block])[3] <= 0.);
            let Some(piece) = scatter.piece(index, origin).filter(|piece| !empty && piece.scale > 0. && piece.alpha > 0.) else { continue };
            let half = block * piece.scale * 0.5;
            let span = |axis: usize, most: usize| {
                let edge = |v: f32| ((v * content.density[axis] + content.origin[axis]).round().max(0.) as usize).min(most);
                let from = edge(piece.center[axis] - half);
                from..edge(piece.center[axis] + half).max(from + 1).min(most)
            };
            for y in span(1, content.rows) {
                for x in span(0, content.columns) {
                    let color = content.sample(from_fn(|i| {
                        let point = ([x, y][i] as f32 + 0.5 - content.origin[i]) / content.density[i];
                        origin[i] + ((point - piece.center[i] + half) / (2. * half)).clamp(0., 1.) * block
                    }));
                    let (alpha, under) = (color[3] * piece.alpha, &mut sum[y * content.columns + x]);
                    *under = from_fn(|i| if i < 3 { (color[i] + piece.glow * color[3]).min(color[3]) * piece.alpha } else { alpha } + under[i] * (1. - alpha));
                }
            }
        }
        sum.iter().flat_map(|color| {
            let [r, g, b, a] = color.map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
            [r.min(a), g.min(a), b.min(a), a]
        }).collect()
    }

    #[test]
    fn a_scatter_skips_only_blocks_without_content() {
        let shade = |x: usize, y: usize| [(x * 37 + y * 11) as u8, (x * 5) as u8, (y * 23) as u8, 255];
        let padded = |x: usize, y: usize| if (14..47).contains(&x) && (15..30).contains(&y) { shade(x, y) } else { EMPTY };
        let faint = |x: usize, y: usize| if y == 9 && (5..52).contains(&x) || (9..33).contains(&y) && (28..31).contains(&x) { [1, 0, 1, 1] } else { EMPTY };
        let clear = |_: usize, _: usize| EMPTY;
        let pictures: [(&str, &dyn Fn(usize, usize) -> [u8; 4]); 4] = [("full", &shade), ("padded", &padded), ("faint", &faint), ("clear", &clear)];
        for (name, picture) in pictures {
            let pixels: Vec<_> = (0..61 * 47).map(|i| picture(i % 61, i / 61)).collect();
            for (density, origin) in [([1.; 2], [0.; 2]), ([2.; 2], [0.; 2]), ([1.5, 1.25], [0.3, -1.7]), ([2.9, 0.61], [12.5, 4.])] {
                let content = Content { pixels: &pixels, columns: 61, rows: 47, origin, density };
                let size = [61. / density[0], 47. / density[1]];
                for (block, front) in [(1., [1., 0.3, 0., 0.]), (2., [size[0] / 2., size[1] / 2., 1., 0.]), (7.3, [-0.4, 1., 0., 0.])] {
                    let given = [[block, 9., 0., 0.], [0.8, 0.3, 0.2, 3.], front, [60., 0.5, 0.2, -0.4], [20., -240., 0.8, 1.5], [0.35, 0.75, 0.6, 0.1], [1.2, 0.4, 0.7, 0.5], [0.2, 0.4, 0., 0.]];
                    let starts = [(size[0] / block).ceil(), (size[1] / block).ceil(), block, 0.];
                    for time in [0., 0.2, 0.55, 1.1] {
                        let shade = Shade { kind: Kind::Scatter, time, size, arguments: arguments(&given), starts: &starts, columns: 0, passes: &[], inputs: Inputs::default() };
                        let (shown, expected) = (shade.draw(&content).unwrap(), scatter_block_by_block(&shade, &content));
                        assert!(shown == expected, "{name}, {density:?}, block {block}, {time} s");
                        if time == 0. && block == 1. && density == [1.; 2] {
                            assert_eq!(shown.as_chunks().0, pixels, "{name}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_scatter_without_a_grid_draws_nothing() {
        let shown = draw(Kind::Scatter, 0., &[], &[], 8, |_, _| RED);
        assert_eq!(shown, [EMPTY; 64]);
    }

    #[test]
    fn a_glow_surrounds_the_content() {
        let square = |x: usize, y: usize| if (12..20).contains(&x) && (12..20).contains(&y) { BLUE } else { EMPTY };
        let shown = draw(Kind::Glow, 0., &[[1., 0., 0., 1.], [6., 0., 0., 0.], [1., 0., 0., 0.]], &[], 32, square);
        assert_eq!((shown[16 * 32 + 16], shown[0]), (BLUE, EMPTY));
        let (near, far) = (shown[16 * 32 + 10], shown[16 * 32 + 7]);
        assert!(near[3] > far[3] && far[3] > 0 && near[0] == near[3] && near[2] == 0, "{near:?} {far:?}");
    }

    #[test]
    fn hostile_arguments_are_drawn() {
        for value in [-1e6, -1., 1e-38, 1e6] {
            for index in 0..12 {
                let shown = draw(Kind::new(index).unwrap(), value, &[[value; 4]; 8], &[value], 8, |_, _| RED);
                assert!(shown.iter().all(|[r, g, b, a]| r.max(g).max(b) <= a), "{index} {value}");
            }
        }
        assert!(Kind::new(12).is_none());
    }

    #[test]
    fn unusable_content_is_refused() {
        let pixels = [RED; 4];
        let shade = Shade { kind: Kind::Tint, time: 0., size: [2.; 2], arguments: arguments(&[]), starts: &[], columns: 0, passes: &[], inputs: Inputs::default() };
        let content = |columns, density: f32, origin: f32| Content { pixels: &pixels, columns, rows: 2, origin: [origin; 2], density: [density; 2] };
        assert!(shade.draw(&content(2, 1., 0.)).is_some());
        for (columns, density, origin) in [(0, 1., 0.), (3, 1., 0.), (2, 0., 0.), (2, f32::NAN, 0.), (2, 1., f32::INFINITY)] {
            assert!(shade.draw(&content(columns, density, origin)).is_none());
        }
    }
}
