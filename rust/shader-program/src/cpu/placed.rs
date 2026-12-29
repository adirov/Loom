use super::*;

const TILE: usize = 32;
const MAX_SIDE: usize = 16_384;
type Pixel = [f32; 4];

pub struct PlacedLayer {
    width: usize,
    height: usize,
    tiles: Vec<Option<Box<[Pixel]>>>,
    touched: Vec<usize>,
    allocated: usize,
}

fn dimensions(w: usize, h: usize) -> bool {
    (1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h)
}

impl PlacedLayer {
    pub fn new(width: usize, height: usize) -> Option<Self> {
        dimensions(width, height).then(|| Self { width, height, tiles: Vec::new(), touched: Vec::new(), allocated: 0 })
    }
    pub fn allocated_pixels(&self) -> usize {
        self.allocated
    }
    pub fn for_each_pixel(&self, mut visit: impl FnMut(usize, Pixel)) {
        for n in 0..self.touched.len() {
            let Some((start, w, data)) = self.tile(n) else { continue };
            for (k, &p) in data.iter().enumerate() {
                if p.iter().any(|&x| x > 0.) {
                    visit(start + k / w * self.width + k % w, p)
                }
            }
        }
    }
    pub fn tile(&self, n: usize) -> Option<(usize, usize, &[Pixel])> {
        let i = *self.touched.get(n)?;
        let cols = self.width.div_ceil(TILE);
        let left = i % cols * TILE;
        let top = i / cols * TILE;
        Some((top * self.width + left, TILE.min(self.width - left), self.tiles[i].as_deref()?))
    }
    fn pixel(&mut self, x: usize, y: usize, source: Pixel) -> Option<&mut Pixel> {
        let cols = self.width.div_ceil(TILE);
        let key = y / TILE * cols + x / TILE;
        let w = TILE.min(self.width - x / TILE * TILE);
        if self.tiles.is_empty() {
            if source == [0.; 4] {
                return None;
            }
            self.tiles.resize_with(cols * self.height.div_ceil(TILE), || None);
        }
        let slot = &mut self.tiles[key];
        if slot.is_none() && source == [0.; 4] {
            return None;
        }
        let tile = slot.get_or_insert_with(|| {
            self.touched.push(key);
            let n = w * TILE.min(self.height - y / TILE * TILE);
            self.allocated += n;
            vec![[0.; 4]; n].into_boxed_slice()
        });
        Some(&mut tile[y % TILE * w + x % TILE])
    }
}

pub enum Target<'a> {
    Layer(&'a mut PlacedLayer),
    Dense(&'a mut [Pixel]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub angle: f32,
    pub opacity: f32,
    pub index: usize,
    pub cell: f32,
    pub cell_rect: Pixel,
    pub cell_box: Pixel,
    pub args: Pixel,
}

#[cfg_attr(target_vendor = "apple", inline(always))]
#[cfg_attr(not(target_vendor = "apple"), inline(never))]
fn angle_sine(angle: f32) -> f32 {
    angle.sin()
}

impl Quad {
    pub fn unpack(packed: &[f32], index: usize) -> Option<Self> {
        Self::record(packed, index, false)
    }

    pub fn record(packed: &[f32], index: usize, allow_nonfinite_args: bool) -> Option<Self> {
        let v = packed.as_chunks::<20>().0.get(index)?;
        let valid = v.iter().all(|x| x.is_finite())
            || (allow_nonfinite_args && v[..12].iter().chain(&v[16..]).all(|x| x.is_finite()));
        valid.then(|| Self {
            center: [v[0], v[1]],
            size: [v[2] * v[4], v[3] * v[4]],
            angle: v[5],
            opacity: v[6],
            index,
            cell: v[7],
            cell_rect: [v[8], v[9], v[10], v[11]],
            cell_box: [v[16], v[17], v[18], v[19]],
            args: [v[12], v[13], v[14], v[15]],
        })
    }
    fn place<const N: usize>(placer: &mut Machine<N>, index: usize) -> Option<Self> {
        placer.set(Input::InstanceIndex, &[index as f32]);
        Self::placed(placer.place()?, index)
    }
    fn placed(p: [f32; 16], index: usize) -> Option<Self> {
        (p.iter().all(|x| x.is_finite()) && p[12] > 0. && p[2] > 0.).then(|| Self {
            center: [p[0], p[1]],
            size: [p[2]; 2],
            angle: p[3],
            opacity: p[12].min(1.),
            index,
            cell: p[13],
            cell_rect: [0., 0., 1., 1.],
            cell_box: [p[8], p[9], p[10], p[11]],
            args: [p[4], p[5], p[6], p[7]],
        })
    }
    pub fn workload(quads: impl Iterator<Item = Self>, width: usize, height: usize, size: [f32; 2]) -> (usize, f64, f64) {
        let scale = [width as f32 / size[0], height as f32 / size[1]];
        let (mut count, mut boxes, mut covered) = (0, 0., 0.);
        for quad in quads {
            count += 1;
            let Some([xs, ys]) = quad.bounds(width, height, scale) else { continue };
            let pixels = xs.len() as f64 * ys.len() as f64;
            let w = f64::from((quad.size[0] * scale[0]).abs());
            let h = f64::from((quad.size[1] * scale[1]).abs());
            boxes += pixels;
            covered += pixels.min(w * h + w + h + 1.);
        }
        (count, boxes, covered)
    }

    pub fn textured(quads: impl Iterator<Item = Self>, width: usize, size: [f32; 2], ink: Pixel,
                    color: &mut [Pixel], mut sample: impl FnMut([f32; 2]) -> Pixel) -> bool {
        if width == 0 || !color.len().is_multiple_of(width) || !size.iter().all(|s| *s > 0. && s.is_finite()) {
            return false;
        }
        let height = color.len() / width;
        let tint = [ink[0] * ink[3], ink[1] * ink[3], ink[2] * ink[3], ink[3]];
        let density = [width as f32 / size[0], height as f32 / size[1]];
        for quad in quads {
            let Some([xs, ys]) = quad.bounds(width, height, density) else { continue };
            let (c, s) = (quad.angle.cos(), angle_sine(quad.angle));
            for y in ys {
                let py = (y as f32 + 0.5) / density[1];
                let dy = py - quad.center[1];
                for x in xs.clone() {
                    let px = (x as f32 + 0.5) / density[0];
                    let dx = px - quad.center[0];
                    let u = (dx * c + dy * s) / quad.size[0] + 0.5;
                    let v = (dy * c - dx * s) / quad.size[1] + 0.5;
                    if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                        let [left, top, w, h] = quad.cell_rect;
                        let texel = sample([left + u * w, top + v * h]);
                        let base = if tint[3] > 0. { tint.map(|ch| ch * texel[3]) } else { texel };
                        let source = base.map(|ch| ch * quad.opacity);
                        if !source.iter().all(|ch| ch.is_finite()) { continue }
                        let source = source.map(|ch| ch.clamp(0., 1.));
                        let dst = &mut color[y * width + x];
                        *dst = std::array::from_fn(|i| (source[i] + dst[i] * (1. - source[3])).clamp(0., 1.));
                    }
                }
            }
        }
        true
    }

    pub fn bounds(&self, width: usize, height: usize, scale: [f32; 2]) -> Option<[Range<usize>; 2]> {
        if !self.angle.is_finite() || self.size.iter().any(|&x| !x.is_finite() || x == 0.) {
            return None;
        }
        let (c, s) = (self.angle.cos(), angle_sine(self.angle));
        let extent = |i: usize, limit: usize| {
            let d = 0.5 * ((self.size[i] * c).abs() + (self.size[1 - i] * s).abs());
            let lo = ((self.center[i] - d) * scale[i]).floor() as usize;
            let hi = ((self.center[i] + d) * scale[i]).ceil() as usize;
            lo.min(limit)..hi.min(limit)
        };
        let ranges = [extent(0, width), extent(1, height)];
        ranges.iter().all(|r| !r.is_empty()).then_some(ranges)
    }
}

impl<const N: usize> Machine<N> {
    pub fn set_quad(&mut self, q: &Quad) {
        self.set(Input::InstanceOpacity, &[q.opacity]);
        self.set(Input::InstanceCell, &[q.cell]);
        self.set(Input::InstanceIndex, &[q.index as f32]);
        self.set(Input::InstanceArgs, &q.args);
        self.set(Input::InstanceCellRect, &q.cell_rect);
        self.set(Input::InstanceCellBox, &q.cell_box);
    }
    pub fn begin(&mut self, w: usize, h: usize, size: [f32; 2], time: f32, args: &[Pixel]) {
        self.set(Input::Size, &size);
        self.set(Input::TargetSize, &[w as f32, h as f32]);
        self.set(Input::Scale, &[w as f32 / size[0]]);
        self.set(Input::Time, &[time]);
        for (i, &v) in args.iter().take(8).enumerate() {
            self.set_argument(i, v)
        }
        self.set(Input::InstanceOpacity, &[1.]);
        self.set(Input::InstanceCellRect, &[0., 0., 1., 1.]);
    }
}

pub struct Coverage<const N: usize = 8> {
    width: usize,
    height: usize,
    size: [f32; 2],
    scale: [f32; 2],
    pixels: usize,
    instances: usize,
    saved: Vec<Lanes<N>>,
    drawing: bool,
    tiles: Option<(usize, Vec<bool>)>,
}

impl<const N: usize> Coverage<N> {
    pub fn new(width: usize, height: usize, size: [f32; 2]) -> Option<Self> {
        let scale = [width as f32 / size[0], height as f32 / size[1]];
        if !dimensions(width, height)
            || !size.iter().all(|&x| x > 0. && x.is_finite())
            || !scale.iter().all(|x| x.is_finite())
        {
            return None;
        }
        Some(Self {
            width,
            height,
            size,
            scale,
            pixels: (width * height / 8).max(1),
            instances: 512,
            saved: Vec::new(),
            drawing: false,
            tiles: None,
        })
    }
    pub fn for_draw(width: usize, height: usize, size: [f32; 2], pixels: usize) -> Option<Self> {
        let mut coverage = Self::new(width, height, size)?;
        coverage.instances = 16_384;
        coverage.pixels = pixels;
        coverage.drawing = true;
        Some(coverage)
    }
    pub fn limit_layer(&mut self, layer: &PlacedLayer, limit: usize) -> bool {
        if (self.width, self.height) != (layer.width, layer.height) || layer.allocated > limit {
            return false;
        }
        if self.width * self.height > limit {
            let mut seen = vec![false; self.width.div_ceil(TILE) * self.height.div_ceil(TILE)];
            for &key in &layer.touched {
                seen[key] = true;
            }
            self.tiles = Some((limit - layer.allocated, seen));
        }
        true
    }
    fn fits_tiles(&mut self, xs: Range<usize>, ys: Range<usize>) -> bool {
        let Some((left, seen)) = &mut self.tiles else { return true };
        let cols = self.width.div_ceil(TILE);
        for y in ys.start / TILE..ys.end.div_ceil(TILE) {
            for x in xs.start / TILE..xs.end.div_ceil(TILE) {
                let key = y * cols + x;
                if !seen[key] {
                    let size = TILE.min(self.width - x * TILE) * TILE.min(self.height - y * TILE);
                    let Some(n) = left.checked_sub(size) else { return false };
                    *left = n;
                    seen[key] = true;
                }
            }
        }
        true
    }
    pub fn add(&mut self, placer: &mut Machine<N>, count: usize, time: f32, args: &[Pixel]) -> bool {
        if count > self.instances || placer.kind != Kind::Place || args.len() > 8 || (!self.drawing && args.len() != 8)
        {
            return false;
        }
        self.instances -= count;
        self.saved.clone_from(&placer.registers);
        let dirty = placer.dirty;
        placer.begin(self.width, self.height, self.size, time, args);
        let ok = (0..count).all(|index| {
            let Some([xs, ys]) = Quad::place(placer, index).and_then(|q| q.bounds(self.width, self.height, self.scale))
            else {
                return true;
            };
            let Some(n) = self.pixels.checked_sub(xs.len() * ys.len()) else { return false };
            self.pixels = n;
            self.fits_tiles(xs, ys)
        });
        std::mem::swap(&mut self.saved, &mut placer.registers);
        placer.dirty = dirty;
        ok
    }
}

pub struct Placement<'a> {
    pub width: usize,
    pub height: usize,
    pub size: [f32; 2],
    pub time: f32,
    pub arguments: &'a [Pixel],
    pub count: usize,
}

impl Placement<'_> {
    pub fn draw<const N: usize>(
        &self,
        fragment: &mut Machine<N>,
        placer: &mut Machine<N>,
        target: Target<'_>,
        sampler: &mut Sampler<'_>,
    ) {
        let (w, h) = (self.width, self.height);
        if w == 0 || h == 0 || !self.size.iter().all(|&x| x > 0.) || placer.kind != Kind::Place {
            return;
        }
        match &target {
            Target::Dense(data) if w.checked_mul(h) != Some(data.len()) => return,
            Target::Layer(layer) if (w, h) != (layer.width, layer.height) => return,
            _ => {}
        }
        fragment.begin(w, h, self.size, self.time, self.arguments);
        placer.begin(w, h, self.size, self.time, self.arguments);
        let quads = (0..self.count).step_by(N).flat_map(|first| {
            let places = placer.places(first..self.count.min(first + N));
            (first..self.count).zip(places).filter_map(|(index, place)| Quad::placed(place, index))
        });
        self.paint(fragment, quads, false, target, sampler);
    }

    pub fn records<const N: usize>(
        &self,
        fragment: &mut Machine<N>,
        packed: &[f32],
        out: &mut [Pixel],
        sampler: &mut Sampler<'_>,
    ) -> bool {
        self.draw_records(fragment, packed, out, sampler, false)
    }

    pub fn draw_records<const N: usize>(
        &self,
        fragment: &mut Machine<N>,
        packed: &[f32],
        out: &mut [Pixel],
        sampler: &mut Sampler<'_>,
        allow_nonfinite_args: bool,
    ) -> bool {
        let (w, h) = (self.width, self.height);
        if !dimensions(w, h)
            || out.len() != w * h
            || self.count.checked_mul(20) != Some(packed.len())
            || !self.size.iter().all(|&x| x > 0. && x.is_finite())
            || fragment.kind != Kind::Instance
        {
            return false;
        }
        let quads = (0..self.count).filter_map(|index| Quad::record(packed, index, allow_nonfinite_args));
        fragment.begin(w, h, self.size, self.time, self.arguments);
        self.paint(fragment, quads, true, Target::Dense(out), sampler);
        true
    }

    fn paint<const N: usize>(
        &self,
        fragment: &mut Machine<N>,
        quads: impl Iterator<Item = Quad>,
        records: bool,
        mut target: Target<'_>,
        sampler: &mut Sampler<'_>,
    ) {
        let (w, h) = (self.width, self.height);
        let scale = [w as f32 / self.size[0], h as f32 / self.size[1]];
        for q in quads {
            fragment.set_quad(&q);
            let Some([mut xs, mut ys]) = q.bounds(w, h, scale) else { continue };
            let mut center = q.center;
            if records && (0..2).all(|i| {
                scale[i] < 1. && q.size[i].abs() >= 1. && q.size[i].abs() * scale[i] < 1.
                    && (0.0..self.size[i]).contains(&center[i])
            }) {
                for (i, range) in [&mut xs, &mut ys].into_iter().enumerate() {
                    let pixel = ((center[i] * scale[i]) as usize).clamp(range.start, range.end - 1);
                    *range = pixel..pixel + 1;
                    center[i] = (pixel as f32 + 0.5) / scale[i];
                }
            }
            let (c, s) = (q.angle.cos(), angle_sine(q.angle));
            for y in ys {
                let py = (y as f32 + 0.5) / scale[1];
                let dy = py - center[1];
                for x in xs.clone().step_by(N) {
                    let px: Lanes<N> = std::array::from_fn(|i| ((x + i) as f32 + 0.5) / scale[0]);
                    let dx = px.map(|p| p - center[0]);
                    let u = dx.map(|d| (d * c + dy * s) / q.size[0] + 0.5);
                    let v = dx.map(|d| (dy * c - d * s) / q.size[1] + 0.5);
                    let mut mask = 0u32;
                    for i in 0..N {
                        if x + i < xs.end && (0.0..1.0).contains(&u[i]) && (0.0..1.0).contains(&v[i]) {
                            mask |= 1 << i
                        }
                    }
                    if mask == 0 {
                        continue;
                    }
                    fragment.set_lanes(Input::Position, &[px, [py; N]]);
                    fragment.set_lanes(Input::InstanceUv, &[u, v]);
                    if records {
                        let [x, y, width, height] = q.cell_rect;
                        fragment
                            .set_lanes(Input::InstanceCellUv, &[u.map(|p| x + p * width), v.map(|p| y + p * height)]);
                    } else {
                        fragment.set_lanes(Input::InstanceCellUv, &[u, v]);
                    }
                    let made = fragment.run_with(mask, sampler);
                    while mask != 0 {
                        let i = mask.trailing_zeros() as usize;
                        mask &= mask - 1;
                        let mut source = made.map(|c| c[i]);
                        if !source.iter().all(|x| x.is_finite()) {
                            continue;
                        }
                        for (k, x) in source.iter_mut().enumerate() {
                            *x = if *x <= 0. { 0. } else { x.min(if records || k == 3 { 1. } else { 65504. }) }
                        }
                        let dst = match &mut target {
                            Target::Dense(data) => &mut data[y * w + x + i],
                            Target::Layer(layer) => {
                                let Some(pixel) = layer.pixel(x + i, y, source) else { continue };
                                pixel
                            }
                        };
                        *dst = std::array::from_fn(|k| {
                            let value = source[k] + dst[k] * (1. - source[3]);
                            if records { value.clamp(0., 1.) } else { value }
                        });
                    }
                }
            }
        }
    }
}
