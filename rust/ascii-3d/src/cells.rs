use crate::color::{DISPLAY, Display, Rgb, UNIT, linear_channel, luma};
use crate::edges::Edges;
use crate::{Cell, Config, DEFAULT_NODE, Error, Frame, Glyphs, MAX_FINE_CELLS, MAX_FINE_RECTS, NODE_COUNT, resize};

const WATER: usize = 1;
const GRASS: usize = 2;
const GLOW: usize = 3;
const PLAIN: usize = 4;
const HERO: usize = 5;

#[derive(Default)]
pub struct Analyzer {
    edges: Edges,
    helpers: Vec<Edges>,
    parallel: Option<usize>,
    columns: Vec<usize>,
    rows: Vec<usize>,
    fine_columns: Vec<usize>,
    fine_rows: Vec<usize>,
    detail: Vec<Cell>,
}

pub struct Table<'a> {
    pub edges: &'a [u8],
    pub coarse: &'a [Cell],
    pub detail: &'a [Cell],
}

fn coordinates(out: &mut Vec<usize>, count: usize, size: usize, samples: usize, stride: usize) -> Result<(), Error> {
    resize(out, count * samples, 0)?;
    for (i, indices) in out.chunks_exact_mut(samples).enumerate() {
        for (k, v) in indices.iter_mut().enumerate() {
            let pos = i as f32 + (k as f32 + 0.5) / samples as f32;
            *v = ((pos / count as f32 * size as f32) as usize).min(size - 1) * stride;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Scan<'a> {
    offset: usize,
    edges: &'a [u8],
}

fn scans<'a>(rows: &[usize], codes: &'a [u8], w: usize, traced: &[usize]) -> [Scan<'a>; 8] {
    let mut lines = [Scan::default(); 8];
    for (k, &offset) in rows.iter().enumerate() {
        let start = traced.iter().position(|&row| row == offset).map_or(offset, |line| line * w);
        let edges = if codes.is_empty() { &[][..] } else { &codes[start..][..w] };
        lines[k] = Scan { offset, edges };
    }
    lines
}

fn sky_band(frame: &Frame<'_>, rows: &[usize]) -> bool {
    let mut sky = 0;
    for (i, &offset) in rows.iter().enumerate() {
        let row = &frame.info[offset..][..frame.width];
        let (blocks, tail) = row.as_chunks::<32>();
        if blocks.iter().all(|block| block.iter().fold(true, |ok, p| ok & (p[0] == 255)))
            && tail.iter().all(|p| p[0] == 255)
        {
            sky += 1;
            if sky > rows.len() / 2 {
                return true;
            }
        } else if i + 1 - sky >= rows.len() / 2 {
            return false;
        }
    }
    false
}

struct Coarse<'a> {
    pass: Pass<'a>,
    columns: &'a [usize],
    rows: &'a [usize],
    full: bool,
    basic: bool,
}

impl Coarse<'_> {
    fn bands(&self, main: &mut Edges, helpers: &mut Vec<Edges>, bands: usize, output: &mut [Cell]) {
        let frame = self.pass.frame;
        let count = bands - 1;
        if count == 0 {
            return self.band(main, 0, output);
        }
        if helpers.len() < count {
            if helpers.try_reserve_exact(count - helpers.len()).is_err() {
                return self.band(main, 0, output);
            }
            helpers.resize_with(count, Edges::default);
        }
        let helpers = &mut helpers[..count];
        if helpers.iter_mut().any(|edges| edges.prepare(frame, false).is_err()) {
            return self.band(main, 0, output);
        }
        // Give away bottom bands first. If a thread cannot start, finish the unsent prefix after joining.
        let pending = std::thread::scope(|scope| {
            let mut rest = &mut output[..];
            for (i, edges) in helpers.iter_mut().enumerate().rev() {
                let start = frame.rows * (i + 1) / bands;
                let len = rest.len();
                let (top, bottom) = rest.split_at_mut(start * frame.cols);
                let work = move || self.band(edges, start, bottom);
                if std::thread::Builder::new().spawn_scoped(scope, work).is_err() {
                    return len;
                }
                rest = top;
            }
            self.band(main, 0, rest);
            0
        });
        if pending > 0 {
            self.band(main, 0, &mut output[..pending]);
        }
    }

    fn band(&self, edges: &mut Edges, start: usize, output: &mut [Cell]) {
        let mut previous = Light::default();
        for (i, cells) in output.chunks_exact_mut(self.pass.frame.cols).enumerate() {
            self.row(edges, start + i, cells, &mut previous);
        }
    }

    fn row(&self, edges: &mut Edges, row: usize, cells: &mut [Cell], previous: &mut Light) -> bool {
        let pass = &self.pass;
        let frame = pass.frame;
        let paper = pass.sky_paper(row);
        let offsets = &self.rows[row * 8..][..8];
        let sky = !self.full && !edges.codes.is_empty() && sky_band(frame, offsets);
        if sky && pass.simple && frame.fine_level <= 1 && frame.config.ground_dim == 0. {
            let pixels = frame.pixels.as_chunks::<4>().0;
            for (x, (cell, xs)) in cells.iter_mut().zip(self.columns.as_chunks::<6>().0).enumerate() {
                let mut s = Samples { sky: 48, ..Samples::default() };
                for &offset in offsets {
                    for &col in xs {
                        let [r, g, b, _] = pixels[offset + col];
                        s.sum = s.sum + Rgb(UNIT[r as usize], UNIT[g as usize], UNIT[b as usize]);
                    }
                }
                *cell = pass.shade(x, row, &s, paper, previous);
            }
            return true;
        }
        let codes: &[u8] = if self.full || edges.codes.is_empty() {
            &edges.codes[..]
        } else if sky {
            &[]
        } else {
            edges.sample(frame, offsets, self.columns);
            &edges.codes
        };
        let traced = if self.full { &[][..] } else { offsets };
        let ys = &scans(offsets, codes, frame.width, traced);
        for (x, (cell, xs)) in cells.iter_mut().zip(self.columns.as_chunks::<6>().0).enumerate() {
            let s = if !self.basic {
                pass.collect(xs, ys)
            } else if frame.width < frame.cols * 4 {
                pass.repeated(xs, ys)
            } else {
                pass.basic(xs, ys)
            };
            *cell = pass.shade(x, row, &s, paper, previous);
        }
        sky
    }
}

impl Analyzer {
    pub fn bytes(&self) -> usize {
        self.edges.bytes()
            + self.helpers.capacity() * size_of::<Edges>()
            + self.helpers.iter().map(Edges::bytes).sum::<usize>()
            + (self.columns.capacity()
                + self.rows.capacity()
                + self.fine_columns.capacity()
                + self.fine_rows.capacity())
                * size_of::<usize>()
            + self.detail.capacity() * size_of::<Cell>()
    }

    pub fn analyze_cells(&mut self, frame: &Frame<'_>, glyphs: Glyphs, output: &mut [Cell]) -> Result<(), Error> {
        self.analyze_inner(frame, glyphs, None, output, false).map(|_| ())
    }

    pub fn analyze<'a>(
        &'a mut self,
        frame: &Frame<'_>,
        glyphs: Glyphs,
        fine: Option<Glyphs>,
        output: &'a mut [Cell],
    ) -> Result<Table<'a>, Error> {
        self.analyze_inner(frame, glyphs, fine, output, true)
    }

    pub fn analyze_detail(
        &mut self,
        frame: &Frame<'_>,
        glyphs: Glyphs,
        fine: Option<Glyphs>,
        output: &mut [Cell],
    ) -> Result<&[Cell], Error> {
        self.analyze_inner(frame, glyphs, fine, output, false)?;
        Ok(&self.detail)
    }

    fn analyze_inner<'a>(
        &'a mut self,
        frame: &Frame<'_>,
        glyphs: Glyphs,
        fine: Option<Glyphs>,
        output: &'a mut [Cell],
        mut full: bool,
    ) -> Result<Table<'a>, Error> {
        frame.validate()?;
        glyphs.validate()?;
        if let Some(g) = fine {
            g.validate()?;
        }
        if output.len() != frame.cols * frame.rows {
            return Err(Error::Length);
        }
        self.detail.clear();
        let pass = Pass::new(frame, glyphs, 1);
        coordinates(&mut self.columns, frame.cols, frame.width, 6, 1)?;
        coordinates(&mut self.rows, frame.rows, frame.height, 8, frame.width)?;
        let level = frame.fine_level;
        let fine = fine.filter(|_| (2..=4).contains(&level));
        let lines = 8 / level.max(1) * level;
        if fine.is_some() {
            self.prepare_fine(frame)?;
            let mut rows = self.fine_rows.chunks_exact(lines).zip(self.rows.as_chunks::<8>().0);
            full |= frame.cols * 18 <= frame.width || !rows.all(|(fine, rows)| fine.iter().all(|y| rows.contains(y)));
        }
        self.edges.prepare(frame, full)?;
        let coarse = Coarse {
            columns: &self.columns,
            rows: &self.rows,
            full,
            basic: pass.simple && frame.config.quiet <= 0. && frame.config.fog.is_none() && frame.config.aerial <= 0.,
            pass,
        };
        if let Some(g) = fine {
            let mut count = 0;
            let mut fine_pass = None;
            let mut fine_previous = Light::default();
            let mut previous = Light::default();
            for (row, cells) in output.chunks_exact_mut(frame.cols).enumerate() {
                let sky = coarse.row(&mut self.edges, row, cells, &mut previous);
                let marked = cells.iter().filter(|c| c.mode == 1).count();
                count += marked;
                if count > MAX_FINE_CELLS {
                    self.detail.clear();
                } else if marked > 0 {
                    let offsets = &self.rows[row * 8..][..8];
                    let traced = if full { &[][..] } else { offsets };
                    if sky {
                        self.edges.sample(frame, offsets, &self.columns);
                    }
                    let ys = scans(&self.fine_rows[row * lines..][..lines], &self.edges.codes, frame.width, traced);
                    self.detail.try_reserve(marked * level * level).map_err(|_| Error::Allocation)?;
                    fine_pass.get_or_insert_with(|| Pass::new(frame, g, level)).divide(
                        row,
                        cells,
                        &self.fine_columns,
                        &ys[..lines],
                        &mut fine_previous,
                        &mut self.detail,
                    );
                }
            }
        } else if !full && output.len() >= 1024 && frame.rows >= 2 {
            let cores = *self
                .parallel
                .get_or_insert_with(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(8)));
            // Keep the two-way split for small grids. Larger grids amortize more thread starts.
            let bands = cores.min(frame.rows).min(output.len().div_ceil(2048).max(2));
            coarse.bands(&mut self.edges, &mut self.helpers, bands, output);
        } else {
            coarse.band(&mut self.edges, 0, output);
        }
        Ok(Table { edges: &self.edges.codes, coarse: output, detail: &self.detail })
    }

    pub fn refine(&mut self, frame: &Frame<'_>, glyphs: Glyphs, parent: &[Cell]) -> Result<&[Cell], Error> {
        frame.validate()?;
        glyphs.validate()?;
        if parent.len() != frame.cols * frame.rows {
            return Err(Error::Length);
        }
        self.detail.clear();
        let level = frame.fine_level;
        let count = parent.iter().filter(|c| c.mode == 1).count();
        if !(2..=4).contains(&level) || !(1..=MAX_FINE_CELLS).contains(&count) {
            return Ok(&self.detail);
        }
        self.edges.prepare(frame, true)?;
        self.prepare_fine(frame)?;
        self.detail.try_reserve_exact(count * level * level).map_err(|_| Error::Allocation)?;
        let pass = Pass::new(frame, glyphs, level);
        let mut previous = Light::default();
        let rows = self.fine_rows.chunks_exact(8 / level * level);
        for (row, (cells, offsets)) in parent.chunks_exact(frame.cols).zip(rows).enumerate() {
            let ys = scans(offsets, &self.edges.codes, frame.width, &[]);
            pass.divide(row, cells, &self.fine_columns, &ys[..offsets.len()], &mut previous, &mut self.detail);
        }
        Ok(&self.detail)
    }

    fn prepare_fine(&mut self, frame: &Frame<'_>) -> Result<(), Error> {
        let level = frame.fine_level;
        coordinates(&mut self.fine_columns, frame.cols * level, frame.width, 6 / level, 1)?;
        coordinates(&mut self.fine_rows, frame.rows * level, frame.height, 8 / level, frame.width)
    }
}

#[derive(Default)]
struct Samples {
    sum: Rgb,
    tint: [f32; 4],
    fill: f32,
    depth: f32,
    luma: f32,
    squares: f32,
    sky: usize,
    styles: [u8; 8],
    votes: [u8; 4],
    silhouette: u8,
}

impl Samples {
    fn style(&self, n: usize) -> usize {
        let s = self.styles;
        if self.sky * 2 <= n && (s[5] + s[6]) as usize * 4 >= n {
            return HERO;
        }
        let mut best = 0;
        let mut highest = s[0] + s[7];
        for (i, &count) in s.iter().enumerate().take(5).skip(1) {
            if count > highest {
                highest = count;
                best = i;
            }
        }
        best
    }
    fn direction(&self) -> usize {
        let [a, b, c, d] = self.votes;
        let left = usize::from(b > a);
        let right = 2 + usize::from(d > c);
        if c.max(d) > a.max(b) { right } else { left }
    }
}

#[derive(Default)]
struct Light {
    input: Rgb,
    linear: Rgb,
    illuminated: Rgb,
    lab: Rgb,
}

impl Light {
    fn convert(&mut self, input: Rgb, exposure: f32, glow: Rgb) -> (Rgb, Rgb, Rgb) {
        let channel = |x: f32, old: f32, last: f32| {
            if x.to_bits() == old.to_bits() { last } else { linear_channel(x) }
        };
        let avg = Rgb(
            channel(input.0, self.input.0, self.linear.0),
            channel(input.1, self.input.1, self.linear.1),
            channel(input.2, self.input.2, self.linear.2),
        );
        let lit = avg * exposure;
        let light = lit + glow * 0.3;
        if light.0.to_bits() != self.illuminated.0.to_bits()
            || light.1.to_bits() != self.illuminated.1.to_bits()
            || light.2.to_bits() != self.illuminated.2.to_bits()
        {
            self.lab = light.lab();
            self.illuminated = light;
        }
        self.input = input;
        self.linear = avg;
        (avg, lit, self.lab)
    }
}

struct Pass<'a> {
    frame: &'a Frame<'a>,
    config: &'a Config<'a>,
    glyphs: Glyphs,
    fine: bool,
    grid: [f32; 2],
    count: usize,
    threshold: f32,
    time: f32,
    background: Rgb,
    horizon: Option<Rgb>,
    water_sky: Rgb,
    water_shade: Rgb,
    fog: Rgb,
    fog_lab: Rgb,
    outline: Option<Rgb>,
    palette: [Rgb; 16],
    halo: Option<[[f32; 3]; 12]>,
    sets: [[f32; 4]; NODE_COUNT],
    tints: [[f32; 4]; NODE_COUNT],
    simple: bool,
    display: &'static Display,
}

fn smooth([lo, hi]: [f32; 2], x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn hash(x: f32, y: f32) -> f32 {
    fn fract(x: f32) -> f32 {
        x - x.floor()
    }
    let x = fract(x * 0.1031);
    let y = fract(y * 0.1031);
    let d = x * (y + 33.33) + y * (x + 33.33) + x * (x + 33.33);
    fract(((x + d) + (y + d)) * (x + d))
}

fn slot(value: f32, count: u8) -> u8 {
    (value as u8).min(count - 1)
}

fn has_glow(info: &[[u8; 4]]) -> bool {
    let (blocks, tail) = info.as_chunks::<32>();
    blocks
        .iter()
        .any(|row| row.iter().fold(false, |found, p| found | ((u32::from_le_bytes(*p) & 0xff00) == (GLOW as u32) << 8)))
        || tail.iter().any(|p| p[1] == GLOW as u8)
}

impl<'a> Pass<'a> {
    fn new(frame: &'a Frame<'a>, glyphs: Glyphs, level: usize) -> Self {
        let c = &frame.config;
        let sets = std::array::from_fn(|i| frame.sets.get(i).copied().unwrap_or(DEFAULT_NODE));
        let tints = std::array::from_fn(|i| {
            let [r, g, b, a] = frame.tints.get(i).copied().unwrap_or_default();
            [r * a, g * a, b * a, a]
        });
        let simple = sets.iter().all(|s| s[0] == 1. && s[1] == 0. && s[2] < 0.5) && tints.iter().all(|&t| t == [0.; 4]);
        let base = Rgb::packed(c.background.unwrap_or(frame.background));
        let sky = c.horizon.map(Rgb::packed);
        let water_sky = sky.map_or(base * 1.4, |s| base * 0.4 + s * 0.6).linear().lab();
        let water_shade = water_sky.lab_to_linear().linear() * c.shade * 1.5;
        let fog = Rgb::packed(c.fog_color.unwrap_or(frame.fog_color)).linear();
        let mut palette = [Rgb::ZERO; 16];
        for (p, &v) in palette.iter_mut().zip(c.palette) {
            *p = Rgb::packed(v).linear().lab();
        }
        let halo = (c.glow > 0. && has_glow(frame.info)).then(|| {
            let ratio = frame.cell[1] as f32 / frame.cell[0] as f32;
            std::array::from_fn(|k| {
                let angle = k as f32 * std::f32::consts::FRAC_PI_6 + if k >= 6 { 0.26 } else { 0. };
                let (radius, weight) = if k % 2 == 0 { (1.6, 1.) } else { (3.4, 0.6) };
                [angle.cos() * radius * ratio, angle.sin() * radius, weight]
            })
        });
        let count = (6 / level) * (8 / level);
        Self {
            frame,
            config: c,
            glyphs,
            fine: level > 1,
            grid: [(frame.cols * level) as f32, (frame.rows * level) as f32],
            count,
            threshold: (c.edge_threshold * 48.).ceil() / 48. * count as f32,
            time: if c.animate && frame.time.is_finite() { frame.time } else { 0. },
            background: base.linear(),
            horizon: sky.map(Rgb::linear),
            water_sky,
            water_shade,
            fog,
            fog_lab: fog.lab(),
            outline: c.outline_color.map(|v| Rgb::packed(v).linear().lab()),
            palette,
            halo,
            sets,
            tints,
            simple,
            display: &DISPLAY,
        }
    }

    fn basic(&self, xs: &[usize; 6], ys: &[Scan<'_>; 8]) -> Samples {
        const STYLES: [u64; 256] = {
            let mut t = [1 << 56; 256];
            let mut i = 0;
            while i < 7 {
                t[i] = 1 << (i * 8);
                i += 1;
            }
            t
        };
        const VOTES: [u64; 256] = {
            let mut t = [0; 256];
            let mut i = 0;
            while i < 4 {
                t[i + 1] = 1 << (i * 8);
                t[i + 5] = t[i + 1] + (1 << 32);
                i += 1;
            }
            t
        };
        let pixels = self.frame.pixels.as_chunks::<4>().0;
        let n = self.frame.width;
        let mut sum = Rgb::ZERO;
        let mut styles = 0u64;
        let mut votes = 0u64;
        let mut sky = 0;
        for &Scan { offset, edges } in ys {
            let info = &self.frame.info[offset..][..n];
            let colors = &pixels[offset..][..n];
            let edges = if edges.is_empty() { None } else { Some(&edges[..n]) };
            for &x in xs {
                let [d, style, _, _] = info[x];
                sky += usize::from(d == 255);
                styles += STYLES[style as usize];
                if let Some(edges) = edges {
                    votes += VOTES[edges[x] as usize];
                }
                let [r, g, b, _] = colors[x];
                sum = sum + Rgb(UNIT[r as usize], UNIT[g as usize], UNIT[b as usize]);
            }
        }
        let [a, b, c, d, silhouette, ..] = votes.to_le_bytes();
        Samples { sum, sky, styles: styles.to_le_bytes(), votes: [a, b, c, d], silhouette, ..Samples::default() }
    }

    fn repeated(&self, xs: &[usize; 6], ys: &[Scan<'_>; 8]) -> Samples {
        let mut runs = [(0usize, 0u8); 6];
        let mut last = 0;
        runs[0] = (xs[0], 1);
        for &x in &xs[1..] {
            if x != runs[last].0 {
                last += 1;
                runs[last].0 = x;
            }
            runs[last].1 += 1;
        }
        match runs[..=last] {
            [a, b] => self.groups([a, b], ys),
            [a, b, c] => self.groups([a, b, c], ys),
            _ => self.basic(xs, ys),
        }
    }

    fn groups<const N: usize>(&self, groups: [(usize, u8); N], ys: &[Scan<'_>; 8]) -> Samples {
        let pixels = self.frame.pixels.as_chunks::<4>().0;
        let mut s = Samples::default();
        for &Scan { offset: row, edges } in ys {
            for (x, n) in groups {
                let p = row + x;
                let [depth, style, _, _] = self.frame.info[p];
                s.sky += if depth == 255 { n as usize } else { 0 };
                s.styles[style.min(7) as usize] += n;
                if !edges.is_empty() {
                    let code = edges[x];
                    if code > 0 {
                        s.votes[((code - 1) & 3) as usize] += n;
                        if code > 4 {
                            s.silhouette += n;
                        }
                    }
                }
                let [r, g, b, _] = pixels[p];
                let color = Rgb(UNIT[r as usize], UNIT[g as usize], UNIT[b as usize]);
                s.sum = s.sum + color;
                if n >= 2 {
                    s.sum = s.sum + color;
                }
                if n >= 3 {
                    s.sum = s.sum + color;
                }
                for _ in 3..n {
                    s.sum = s.sum + color;
                }
            }
        }
        s
    }

    fn divide(
        &self,
        row: usize,
        cells: &[Cell],
        columns: &[usize],
        ys: &[Scan<'_>],
        previous: &mut Light,
        detail: &mut Vec<Cell>,
    ) {
        let level = self.frame.fine_level;
        for (col, _) in cells.iter().enumerate().filter(|(_, c)| c.mode == 1) {
            for (y, ys) in ys.chunks_exact(8 / level).enumerate() {
                let y = row * level + y;
                let paper = self.sky_paper(y);
                for (x, xs) in columns.chunks_exact(6 / level).enumerate().skip(col * level).take(level) {
                    detail.push(self.shade(x, y, &self.collect(xs, ys), paper, previous));
                }
            }
        }
    }

    fn collect(&self, xs: &[usize], ys: &[Scan<'_>]) -> Samples {
        if self.simple {
            if self.config.quiet > 0. { self.gather::<true, true>(xs, ys) } else { self.gather::<true, false>(xs, ys) }
        } else {
            self.gather::<false, true>(xs, ys)
        }
    }

    fn gather<const SIMPLE: bool, const CONTRAST: bool>(&self, xs: &[usize], ys: &[Scan<'_>]) -> Samples {
        let mut s = Samples::default();
        let pixels = self.frame.pixels.as_chunks::<4>().0;
        for &Scan { offset: row, edges } in ys {
            for &x in xs {
                let i = row + x;
                let [depth, style, index, _] = self.frame.info[i];
                let idx = (index as usize).min(NODE_COUNT - 1);
                let node = self.sets[idx];
                if !SIMPLE {
                    for (sum, value) in s.tint.iter_mut().zip(self.tints[idx]) {
                        *sum += value;
                    }
                    s.fill += node[1];
                }
                if !edges.is_empty() {
                    let code = edges[x];
                    if code > 4 || (code > 0 && (SIMPLE || node[2] < 0.5)) {
                        s.votes[((code - 1) & 3) as usize] += 1;
                        s.silhouette += u8::from(code > 4);
                    }
                }
                let pixel = pixels[i];
                let [r, g, b, _] = pixel;
                let rgb = Rgb(UNIT[r as usize], UNIT[g as usize], UNIT[b as usize]);
                let rgb = if SIMPLE { rgb } else { rgb * node[0] };
                s.sum = s.sum + rgb;
                if CONTRAST {
                    let v = if SIMPLE { luma(pixel) } else { rgb.0 * 0.2126 + rgb.1 * 0.7152 + rgb.2 * 0.0722 };
                    s.luma += v;
                    s.squares += v * v;
                }
                if depth == 255 {
                    s.sky += 1;
                } else {
                    s.depth += UNIT[depth as usize];
                }
                s.styles[style.min(7) as usize] += 1;
            }
        }
        s
    }

    fn sky_paper(&self, y: usize) -> Rgb {
        let down = y as f32 / (self.grid[1] - 1.).max(1.);
        match self.horizon {
            Some(h) => self.background.mix(h, smooth([0., 0.55], down) * 0.85 + 0.15 * down),
            None => self.background * (0.6 + 0.9 * down),
        }
    }

    fn glow(&self, x: f32, y: f32) -> Rgb {
        let Some(halo) = &self.halo else { return Rgb::ZERO };
        let (mut intensity, mut color) = (0., Rgb::ZERO);
        let f = self.frame;
        for &[dx, dy, w] in halo {
            let u = (x + 0.5 + dx) / self.grid[0];
            let v = (y + 0.5 + dy) / self.grid[1];
            let i = ((v * f.height as f32) as usize).min(f.height - 1) * f.width
                + ((u * f.width as f32) as usize).min(f.width - 1);
            if f.info[i][1] == GLOW as u8 {
                intensity += w;
                color = color + f.sample(u, v);
            }
        }
        if intensity == 0. {
            return Rgb::ZERO;
        }
        let Rgb(r, g, b) = color / (intensity / 0.8);
        Rgb(r.min(1.), g.min(1.), b.min(1.)).linear() * self.config.glow * smooth([0., 0.5], intensity / 9.6)
    }

    fn nearest(&self, ink: Rgb) -> Rgb {
        if self.config.palette.is_empty() {
            return ink;
        }
        let mut best = ink;
        let mut distance = f32::MAX;
        for &color in self.palette.iter().take(self.config.palette.len()) {
            let Rgb(l, a, b) = (color - ink).chroma(1.6);
            let d = l * l + a * a + b * b;
            if d < distance {
                best = color;
                distance = d;
            }
        }
        best.0 += (ink.0 - best.0) * 0.35;
        best
    }
    fn water(&self, [x, y]: [f32; 2], seed: f32, level: f32, light: f32, ink: &mut Rgb, paper: &mut Rgb) -> u8 {
        let g = self.glyphs;
        let wave = if self.config.animate { (self.time * 1.9 + x * 0.55 + y * 1.35 + seed * 2.).sin() } else { 0. };
        let fresnel = 0.38 + 0.12 * wave;
        let mut sky = self.water_sky;
        sky.0 = sky.0.max(ink.0);
        *ink = ink.mix(sky, fresnel);
        *paper = paper.mix(self.water_shade, fresnel * 0.6);
        ink.0 = (ink.0 * (0.88 + 0.18 * wave)).min(1.);
        if self.config.animate && light > 0.32 {
            let t = (self.time * 2.5 + seed * 7.).floor();
            if hash(x + t, y + t) > 0.975 {
                ink.0 = 0.97;
                return g.quiet_start() - 1;
            }
        }
        let v = (level + fresnel * 0.25).min(1.) * g.water as f32 + wave * 0.9 + 0.35;
        g.water_start() + slot(v, g.water)
    }

    #[expect(clippy::approx_constant, reason = "Swift uses a truncated phase multiplier")]
    fn grass(&self, x: f32, y: f32, seed: f32, level: f32, ink: &mut Rgb) -> u8 {
        let g = self.glyphs;
        let mut sway = 0.;
        if self.config.animate {
            let t = self.time;
            sway = (t * 1.3 + x * 0.35 + seed * 6.2831).sin();
            let ripple = 0.8 * (t * 0.31 + y * 0.13).sin();
            let band = (x * 0.09 - t * 1.1 + y * 0.05 + ripple).sin();
            let patch = 0.5 + 0.5 * (y * 0.19 - x * 0.03 + t * 0.37).sin();
            let gust = smooth([0.955, 0.995], band) * smooth([0.3, 0.75], patch);
            if gust > 0.4 && level > 0.12 {
                ink.0 = (ink.0 + 0.07 * gust).min(1.);
                return g.ramp + 1;
            }
        }
        g.grass_start() + slot(level * g.grass as f32 + 0.3 * sway + (seed - 0.5) * 0.9, g.grass)
    }

    fn cell(&self, ink: Rgb, paper: Rgb, glyph: u8, mode: u8) -> Cell {
        Cell { ink: self.display.rgb(ink.lab_to_linear()), paper: self.display.rgb(paper), glyph, mode }
    }

    fn shade(&self, x: usize, y: usize, s: &Samples, sky_paper: Rgb, previous: &mut Light) -> Cell {
        let (x, y) = (x as f32, y as f32);
        let c = self.config;
        let g = self.glyphs;
        let n = self.count as f32;
        let style = s.style(self.count);
        let divided = !self.fine
            && self.frame.fine_level > 1
            && (s.styles[6] + s.styles[7]) as usize * 2 >= self.count
            && self
                .frame
                .fine_rects
                .iter()
                .take(MAX_FINE_RECTS)
                .any(|&[l, t, r, b]| x >= l && x < r && y >= t && y < b);
        let glow = self.glow(x, y);
        let (avg, lit, mut lab) = previous.convert(s.sum / n, c.exposure, glow);
        let mut paper = lit * c.shade + glow * 0.1;
        let seed = || hash(x, y);
        let make_ink = |lab: Rgb| {
            let mut ink = Rgb((lab.0 * 1.12 + 0.1).min(1.), lab.1 * 1.2, lab.2 * 1.2);
            if style == GRASS {
                ink.0 *= 1. - 0.45 * c.ground_dim;
                ink = ink.chroma(1. - 0.65 * c.ground_dim);
            }
            ink
        };
        if s.sky * 2 > self.count {
            let mut ink = make_ink(lab.shifted(c.hue_shift));
            let mut glyph = 0;
            if c.stars > 0. && seed() < c.stars {
                let seed = seed();
                let twinkle =
                    if c.animate { 0.65 + 0.35 * (self.time * (1.3 + seed * 3.) + seed * 40.).sin() } else { 1. };
                ink = (Rgb(0.86, 0.85, 0.80) * twinkle).lab();
                glyph = g.star_start() + slot(hash(x + 17., y + 17.) * g.stars as f32, g.stars);
            }
            return self.cell(self.nearest(ink), sky_paper, glyph, divided.into());
        }
        let direction = s.direction();
        let depth = s.depth / (self.count - s.sky) as f32;
        let distance = if depth >= 0.999 { 1e6 } else { 8. * depth / (1. - depth).max(1e-3) };
        if let Some(range) = c.fog {
            let amount = smooth(range, distance);
            lab = lab.mix(self.fog_lab, amount);
            paper = paper.mix(self.fog * c.shade, amount);
        }
        lab = lab.shifted(c.hue_shift);
        let range = c.aerial_range.or(c.fog).unwrap_or([12., 60.]);
        let far = if c.aerial > 0. { c.aerial * smooth(range, distance) } else { 0. };
        let outlined = c.outline > 0. && style != PLAIN && s.silhouette as f32 >= self.threshold;
        let calm = c.quiet > 0. && !outlined && style == GRASS && {
            let mean = s.luma / n;
            let contrast = (s.squares / n - mean * mean).max(0.).sqrt();
            let activity = contrast * 2.2 + s.votes.iter().sum::<u8>() as f32 / n;
            activity < 0.05 + 0.17 * c.quiet
        };
        let mut level = ((lab.0 - 0.12) / 0.78).clamp(0., 1.) * (1. - 0.5 * far);
        let mut ink = make_ink(lab);
        if style == GRASS {
            level *= 1. - 0.4 * c.ground_dim;
            paper = paper * (1. - 0.5 * c.ground_dim);
        }
        let fill = s.fill / n;
        if fill > 0. {
            paper = paper.mix(lit * 0.85, fill);
        }
        if style == HERO {
            level = (level + 0.2 * c.focus).min(1.);
            ink.0 = (ink.0 + 0.12 * c.focus).min(1.);
            ink = ink.chroma(1. + 0.4 * c.focus);
            paper = paper * (1. + 0.8 * c.focus);
        }
        let mut glyph = slot(level * g.ramp as f32, g.ramp);
        let mut mode = 0;
        match style {
            WATER => glyph = self.water([x, y], seed(), level, lab.0, &mut ink, &mut paper),
            GRASS => {
                let seed = seed();
                glyph = self.grass(x, y, seed, level, &mut ink);
                if calm {
                    if glyph != g.ramp + 1 {
                        glyph = g.quiet_start()
                            + if seed < 0.5 - 0.43 * c.quiet {
                                if hash(x + 5., y + 5.) < 0.6 { 1 } else { 2 }
                            } else {
                                0
                            };
                        ink.0 += (paper.lab().0 + 0.16 - ink.0) * (0.45 * c.quiet);
                    }
                    paper = paper.mix(lit * c.shade.max(0.1), 0.35 * c.quiet);
                }
            }
            GLOW => {
                glyph = g.ramp - 1;
                ink.0 = ink.0.max(0.82);
                ink = ink.chroma(1.25);
                paper = avg * 0.55;
            }
            PLAIN => mode = 2,
            _ => {}
        }
        if c.edges && !calm && style != GLOW && style != PLAIN && s.votes[direction] as f32 >= self.threshold {
            glyph = g.ramp + direction as u8;
        }
        if outlined {
            glyph = g.ramp + direction as u8;
            ink = ink.mix(self.outline.unwrap_or(Rgb(0.97, ink.1 * 0.45, ink.2 * 0.45)), c.outline);
            paper = paper * (1. - 0.6 * c.outline);
        }
        if far > 0. {
            let faded = paper.lab().chroma(1. - 0.75 * far);
            paper = faded.lab_to_linear();
            ink = ink.chroma(1. - 0.85 * far);
            ink.0 += (faded.0 + 0.16 - ink.0) * (0.55 * far);
        }
        let [r, g1, b, a] = s.tint;
        if a > 0. {
            ink = ink.mix(Rgb(r, g1, b) / a, (a / n).min(1.));
        }
        if self.fine && s.silhouette > 0 && mode == 0 {
            glyph = g.ramp + direction as u8;
            ink.0 = ink.0.max(0.93);
            ink = ink.chroma(0.4);
        }
        ink = self.nearest(ink);
        let fixed = outlined && self.outline.is_some();
        if fill > 0.25 && style != GLOW {
            let base = paper.lab().0;
            if base > 0.55 {
                ink.0 = ink.0.min(base - 0.3);
            } else if !fixed {
                ink.0 = ink.0.max(base + 0.14);
            }
        } else if !fixed {
            let max_channel = paper.0.max(paper.1.max(paper.2));
            let lim = (ink.0 - 0.14) * 0.995;
            if !(lim > 0. && max_channel <= lim * lim * lim) {
                ink.0 = ink.0.max(paper.lab().0 + 0.14);
            }
        }
        if mode == 0 && divided {
            mode = 1;
        }
        self.cell(ink, paper, glyph, mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_reuse_distinguishes_adjacent_floats() {
        let mut previous = Light::default();
        let base = Rgb(0.75, 0.25, 0.5);
        for input in [
            base,
            base,
            Rgb(base.0.next_up(), base.1, base.2),
            Rgb(base.0, base.1.next_down(), base.2),
            Rgb(base.0, base.1, base.2.next_up()),
        ] {
            for glow in [Rgb::ZERO, Rgb(0., 0.5, 0.)] {
                let avg = input.linear();
                let lit = avg * 1.5;
                let lab = (lit + glow * 0.3).lab();
                assert_eq!(previous.convert(input, 1.5, glow), (avg, lit, lab));
            }
        }
    }

    #[test]
    fn equal_votes_choose_the_first_direction() {
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    for d in 0..4 {
                        let s = Samples { votes: [a, b, c, d], ..Samples::default() };
                        let best = s.direction();
                        assert!(s.votes[..best].iter().all(|&v| v < s.votes[best]));
                        assert!(s.votes[best..].iter().all(|&v| v <= s.votes[best]));
                    }
                }
            }
        }
    }
}
