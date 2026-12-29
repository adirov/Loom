use crate::block::{Block, Row, at, put};
use crate::math::floor;
use crate::{Error, gloss};
use std::array::from_fn;
use std::sync::Arc;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum WrapMode {
    #[default]
    Repeat,
    Clamp,
    Mirror,
    Zero,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Wrap {
    pub u: WrapMode,
    pub v: WrapMode,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    #[default]
    Linear,
    Trilinear,
}

fn shader_size(width: usize, height: usize) -> Result<usize, Error> {
    if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) || width * height > 1_048_576 {
        return Err(Error::InvalidTexture);
    }
    Ok(width * height)
}

#[derive(Clone, Debug)]
pub struct ScalarTexture {
    width: usize,
    height: usize,
    values: Arc<[f32]>,
    nearest: bool,
}

impl ScalarTexture {
    pub fn new(width: usize, height: usize, values: Vec<f32>) -> Result<Self, Error> {
        let size = shader_size(width, height)?;
        if size > 65_536 || size != values.len() || !values.iter().all(|x| x.is_finite()) {
            return Err(Error::InvalidTexture);
        }
        Ok(Self { width, height, values: values.into(), nearest: true })
    }

    pub fn noise(width: usize, height: usize, mut seed: u32, filter: Filter) -> Result<Self, Error> {
        let size = shader_size(width, height)?;
        if filter == Filter::Trilinear {
            return Err(Error::InvalidTexture);
        }
        let values = (0..size)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as f32 / 255.
            })
            .collect();
        Ok(Self { width, height, values, nearest: filter == Filter::Nearest })
    }

    pub fn sample(&self, uv: [f32; 2], wrap: WrapMode) -> [f32; 4] {
        if !uv.into_iter().all(f32::is_finite) {
            return [0.; 4];
        }
        let x = Axis::new(uv[0], self.width, wrap);
        let y = Axis::new(uv[1], self.height, wrap);
        let value = |i, j| if i < self.width && j < self.height { self.values[j * self.width + i] } else { 0. };
        let red = if self.nearest {
            value(x.nearest(), y.nearest())
        } else {
            let row = |j| value(x.a, j) * (1. - x.fraction) + value(x.b, j) * x.fraction;
            row(y.a) * (1. - y.fraction) + row(y.b) * y.fraction
        };
        [red, 0., 0., 1.]
    }
}

#[derive(Debug)]
pub(crate) struct Page {
    pub width: usize,
    pub height: usize,
    rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Texture {
    pub(crate) id: u64,
    pages: Arc<[Page]>,
    opaque: bool,
    has_opaque: bool,
}

impl Texture {
    pub fn new(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, Error> {
        Self::build(width, height, rgba, false)
    }

    pub fn sprite(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, Error> {
        shader_size(width, height)?;
        Self::build(width, height, rgba, true)
    }

    fn build(width: usize, height: usize, rgba: Vec<u8>, reduced: bool) -> Result<Self, Error> {
        if width == 0 || height == 0 || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
            return Err(Error::InvalidTexture);
        }
        let mut opaque = true;
        let mut has_opaque = false;
        for pixel in rgba.as_chunks::<4>().0 {
            opaque &= pixel[3] == 255;
            has_opaque |= pixel[3] == 255;
            if !opaque && has_opaque {
                break;
            }
        }
        let mut pages = vec![Page { width, height, rgba }];
        if reduced {
            while let Some(page) = pages.last().filter(|p| p.width > 1 || p.height > 1) {
                pages.push(page.reduced()?);
            }
        }
        Ok(Self { id: crate::metal::next_resource(), pages: pages.into(), opaque, has_opaque })
    }

    pub fn width(&self) -> usize {
        self.pages[0].width
    }

    pub fn height(&self) -> usize {
        self.pages[0].height
    }

    pub fn levels(&self) -> usize {
        self.pages.len()
    }

    pub fn rgba(&self) -> &[u8] {
        &self.pages[0].rgba
    }

    pub fn is_opaque(&self) -> bool {
        self.opaque
    }

    pub fn has_opaque(&self) -> bool {
        self.has_opaque
    }

    pub fn sample(&self, uv: [f32; 2], wrap: Wrap) -> [f32; 4] {
        if !uv.into_iter().all(f32::is_finite) {
            return [1.; 4];
        }
        let page = &self.pages[0];
        let x = Axis::new(uv[0], page.width, wrap.u);
        let y = Axis::new(uv[1], page.height, wrap.v);
        page.bilinear(x, y, |c| c.map(f32::from)).map(|v| v / 255.)
    }

    pub(crate) fn sample_rows(&self, block: &mut Block, wrap: Wrap, upside_down: bool) {
        let page = &self.pages[0];
        let count = block.length();
        let mut places = block.uv;
        if upside_down {
            places[1][..count].iter_mut().for_each(|v| *v = 1. - *v);
        }
        for (i, sound) in block.sound[..count].iter_mut().enumerate() {
            *sound = if at(&places, i).map(|part| part.is_finite()) == [true; 2] { 1. } else { 0. };
        }
        reach_row(&mut places[0], count, page.width, wrap.u);
        reach_row(&mut places[1], count, page.height, wrap.v);
        for i in 0..count {
            let [left, top] = at(&places, i).map(floor);
            let [a, b] = sides(left, page.width, wrap.u);
            let [c, d] = sides(top, page.height, wrap.v);
            for (corners, (x, y)) in block.corners.iter_mut().zip([(a, c), (b, c), (a, d), (b, d)]) {
                corners[i] = u32::from_le_bytes(page.pixel(x, y));
            }
        }
        for i in 0..count {
            let [x, y] = at(&places, i).map(|place| place - floor(place));
            let is_finite = block.sound[i] > 0.;
            let mut texel = [0.; 4];
            for (channel, value) in texel.iter_mut().enumerate() {
                let color = |corner: usize| (block.corners[corner][i] >> (8 * channel) & 255) as i32 as f32;
                let upper = color(0) * (1. - x) + color(1) * x;
                let lower = color(2) * (1. - x) + color(3) * x;
                let mean = (upper * (1. - y) + lower * y) / 255.;
                *value = if is_finite { mean } else { 1. };
            }
            put(texel, i, &mut block.texel);
        }
    }

    pub fn color(&self, uv: [f32; 2], wrap: Wrap) -> [f32; 4] {
        let [r, g, b, a] = self.sample(uv, wrap);
        if a > 0. { [r / a, g / a, b / a, a] } else { [0.; 4] }
    }

    pub(crate) fn page(&self, level: usize) -> &Page {
        &self.pages[level.min(self.pages.len() - 1)]
    }

    pub fn clamped(&self, uv: [f32; 2], level: usize) -> [f32; 4] {
        let page = self.page(level);
        page.clamped(uv, [page.width as f32, page.height as f32])
    }

    pub fn at_extent(&self, uv: [f32; 2], extent: [f32; 2]) -> [f32; 4] {
        self.pages[0].clamped(uv, extent)
    }

    pub fn filtered(
        &self,
        uv: [f32; 2],
        across: [f32; 2],
        down: [f32; 2],
        wrap: WrapMode,
        filter: Filter,
        decodes: bool,
    ) -> [f32; 4] {
        if filter != Filter::Trilinear || self.levels() <= 1 {
            return self.sample_lod(uv, 0., wrap, filter, decodes);
        }
        let spread = |v: [f32; 2]| {
            let x = v[0] * self.width() as f32;
            let y = v[1] * self.height() as f32;
            x * x + y * y
        };
        let x = spread(across);
        let y = spread(down);
        let squared = if x < y { y } else { x };
        let lod = if squared > 1. { 0.5 * squared.log2() } else { 0. };
        self.sample_lod(uv, lod, wrap, filter, decodes)
    }

    pub fn sample_lod(&self, uv: [f32; 2], lod: f32, wrap: WrapMode, filter: Filter, decodes: bool) -> [f32; 4] {
        if !uv.into_iter().all(f32::is_finite) {
            return [0.; 4];
        }
        let sample = |page: &Page| {
            let x = Axis::new(uv[0], page.width, wrap);
            let y = Axis::new(uv[1], page.height, wrap);
            let color = |p: [u8; 4]| if decodes { gloss::decode(p) } else { p.map(|v| v as f32 / 255.) };
            if filter == Filter::Nearest {
                color(page.pixel(x.nearest(), y.nearest()))
            } else {
                page.bilinear(x, y, color)
            }
        };
        if filter != Filter::Trilinear || self.levels() <= 1 || lod.is_nan() || lod <= 0. {
            return sample(&self.pages[0]);
        }
        let lod = lod.min((self.levels() - 1) as f32);
        let level = lod as usize;
        let first = sample(&self.pages[level]);
        if level as f32 == lod {
            return first;
        }
        let second = sample(&self.pages[level + 1]);
        from_fn(|i| first[i] + (second[i] - first[i]) * (lod - level as f32))
    }
}

#[derive(Clone, Copy)]
struct Axis {
    a: usize,
    b: usize,
    fraction: f32,
}

#[inline(always)]
fn reached(part: f32, size: usize, mode: WrapMode, floor: impl Fn(f32) -> f32) -> f32 {
    let folded = match mode {
        WrapMode::Clamp => part.clamp(0., 1.),
        WrapMode::Repeat => part - floor(part),
        WrapMode::Mirror => {
            let rest = part - 2. * floor(part / 2.);
            if rest > 1. { 2. - rest } else { rest }
        }
        WrapMode::Zero => part.clamp(-1., 2.),
    };
    folded * size as f32 - 0.5
}

fn reach_row(row: &mut Row, count: usize, size: usize, mode: WrapMode) {
    fn reach(row: &mut [f32], place: impl Fn(f32) -> f32) {
        row.iter_mut().for_each(|part| *part = place(*part));
    }
    let row = &mut row[..count];
    match mode {
        WrapMode::Clamp => reach(row, |part| reached(part, size, WrapMode::Clamp, floor)),
        WrapMode::Repeat => reach(row, |part| reached(part, size, WrapMode::Repeat, floor)),
        WrapMode::Mirror => reach(row, |part| reached(part, size, WrapMode::Mirror, floor)),
        WrapMode::Zero => reach(row, |part| reached(part, size, WrapMode::Zero, floor)),
    }
}

#[inline(always)]
fn sides(left: f32, size: usize, mode: WrapMode) -> [usize; 2] {
    let first = left as isize;
    let limit = size as isize;
    let index = |i: isize| match mode {
        WrapMode::Clamp | WrapMode::Mirror => i.clamp(0, limit - 1) as usize,
        WrapMode::Repeat => {
            if i < 0 {
                size - 1
            } else if i >= limit {
                0
            } else {
                i as usize
            }
        }
        WrapMode::Zero => i as usize,
    };
    [index(first), index(first + 1)]
}

impl Axis {
    fn new(part: f32, size: usize, mode: WrapMode) -> Self {
        let at = reached(part, size, mode, f32::floor);
        let left = at.floor();
        let [a, b] = sides(left, size, mode);
        Self { a, b, fraction: at - left }
    }

    fn clamped(part: f32, extent: f32, size: usize) -> Self {
        let at = (part * extent - 0.5).clamp(0., (size - 1) as f32);
        let a = (at as usize).min(size - 1);
        Self { a, b: (a + 1).min(size - 1), fraction: at - a as f32 }
    }

    fn nearest(self) -> usize {
        if self.fraction < 0.5 { self.a } else { self.b }
    }
}

impl Page {
    fn reduced(&self) -> Result<Self, Error> {
        let width = (self.width / 2).max(1);
        let height = (self.height / 2).max(1);
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(width * height * 4).map_err(|_| Error::Limit)?;
        for y in 0..height {
            let rows = (y * self.height / height)..((y + 1) * self.height / height);
            for x in 0..width {
                let columns = (x * self.width / width)..((x + 1) * self.width / width);
                let count = (rows.len() * columns.len()) as u32;
                let mut sum = [count / 2; 4];
                for row in rows.clone() {
                    for column in columns.clone() {
                        let pixel = self.pixel(column, row);
                        for i in 0..4 {
                            sum[i] += pixel[i] as u32;
                        }
                    }
                }
                rgba.extend_from_slice(&sum.map(|v| (v / count) as u8));
            }
        }
        Ok(Self { width, height, rgba })
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        self.rgba.as_chunks::<4>().0[y * self.width + x]
    }

    #[inline]
    fn bilinear(&self, x: Axis, y: Axis, color: impl Fn([u8; 4]) -> [f32; 4]) -> [f32; 4] {
        let a = color(self.pixel(x.a, y.a));
        let b = color(self.pixel(x.b, y.a));
        let c = color(self.pixel(x.a, y.b));
        let d = color(self.pixel(x.b, y.b));
        from_fn(|i| {
            let top = a[i] * (1. - x.fraction) + b[i] * x.fraction;
            let bottom = c[i] * (1. - x.fraction) + d[i] * x.fraction;
            top * (1. - y.fraction) + bottom * y.fraction
        })
    }

    fn clamped(&self, uv: [f32; 2], extent: [f32; 2]) -> [f32; 4] {
        if !uv.into_iter().all(f32::is_finite) || !extent.into_iter().all(f32::is_finite) {
            return [0.; 4];
        }
        let x = Axis::clamped(uv[0], extent[0], self.width);
        let y = Axis::clamped(uv[1], extent[1], self.height);
        self.bilinear(x, y, |p| p.map(f32::from)).map(|v| v / 255.)
    }
}
