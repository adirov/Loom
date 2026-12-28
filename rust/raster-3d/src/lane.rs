use crate::brush::{Brush, Tray};
use crate::emitter::Spots;
use crate::geometry::Face;
use crate::{BAND, Coverage, Pass, Triangle, blend, gloss, material::opacity, shader::Shades};
use std::ops::Range;

pub(crate) const X: [f32; 4] = [0.375, 0.875, 0.125, 0.625];
const Y: [f32; 4] = [0.125, 0.375, 0.625, 0.875];

#[derive(Default)]
pub(crate) struct Lane {
    depth: Vec<[f32; 4]>,
    pub(crate) owner: Vec<[u32; 4]>,
    centers: Vec<u32>,
    pub(crate) samples: Vec<[u32; 4]>,
    seen: Vec<Seen>,
    spots: Box<Spots>,
    pub(crate) tray: Tray,
    pub(crate) shades: Shades,
    events: crate::layers::Events,
}

struct Seen {
    x: usize,
    covered: [bool; 4],
    alpha: f32,
}

impl Triangle {
    #[inline]
    fn rows(&self, top: usize, bottom: usize) -> Range<usize> {
        self.min_y.max(top)..(self.max_y + 1).min(bottom)
    }
    #[inline]
    fn range(&self, x: f64, y: f64) -> Range<usize> {
        let mut left = self.min_x as f64;
        let mut right = (self.max_x + 1) as f64;
        for edge in self.edges {
            edge.clip(y, x, &mut left, &mut right)
        }
        left.ceil() as usize..right.ceil() as usize
    }
    #[inline]
    fn overlay(&self, x: usize, y: usize) -> [f32; 3] {
        let dx = (x - self.min_x) as f32;
        let dy = (y - self.min_y) as u32 as f32;
        std::array::from_fn(|i| self.weight[i] + self.weight_y[i] * dy + self.weight_x[i] * dx)
    }
}
impl Face {
    #[inline(always)]
    fn span(&self, y: usize) -> Span {
        let low = self.min_x as u32 as f64;
        let high = (self.max_x + 1) as u32 as f64;
        let lines = Y.map(|sy| y as u32 as f64 + sy as f64);
        let offsets = X.map(f64::from);
        let mut from = self.edges[0].crossings(lines, offsets);
        let mut to = self.edges[1].crossings(lines, offsets);
        self.edges[2].narrow(lines, offsets, &mut from, &mut to);
        let next = |x: f64| {
            let x = if x < high { x } else { high };
            let x = if x > low { x } else { low };
            const ONE: f64 = 4_503_599_627_370_496.;
            let rounded = x + ONE;
            (rounded.to_bits() as i32) + i32::from(rounded - ONE < x)
        };
        let left = from.map(next);
        let right = to.map(next);
        let origin = self.depth[0] + self.depth[2] * (y - self.min_y) as u32 as f32;
        let base = std::array::from_fn(|s| (X[s] * self.depth[1] + Y[s] * self.depth[2]) + origin);
        Span {
            first: left[0].min(left[1]).min(left[2].min(left[3])) as usize,
            end: right[0].max(right[1]).max(right[2].max(right[3])) as usize,
            left,
            right,
            base,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Span {
    first: usize,
    end: usize,
    left: [i32; 4],
    right: [i32; 4],
    base: [f32; 4],
}

#[inline]
pub(crate) fn average(colors: [u32; 4]) -> u32 {
    let mut rb = 0x0002_0002;
    let mut ga = rb;
    for c in colors {
        rb += c & 0x00ff_00ff;
        ga += (c >> 8) & 0x00ff_00ff;
    }
    (rb >> 2) & 0x00ff_00ff | (ga << 6) & 0xff00_ff00
}

impl Pass<'_> {
    fn face(&self, id: u32) -> &Face {
        if self.faces.is_empty() { &self.triangles[id as usize].face } else { &self.faces[id as usize] }
    }
}

impl Lane {
    pub fn bytes(&self) -> usize {
        size_of::<Spots>() + self.events.bytes()
            + 16 * (self.depth.capacity() + self.owner.capacity() + self.samples.capacity())
            + 4 * self.centers.capacity()
            + size_of::<Seen>() * self.seen.capacity()
            + self.tray.bytes()
            + self.shades.bytes()
    }

    pub fn draw(&mut self, frame: &Pass<'_>, top: usize, pixels: &mut [u8], depth: &mut [f32], info: &mut [[u8; 4]]) {
        let width = frame.width;
        let area = width * BAND;
        if frame.ascii {
            self.depth = Vec::new();
            self.owner = Vec::new();
            self.centers.resize(area, 0);
            for (i, ((rgba, z), meta)) in
                pixels.chunks_mut(area * 4).zip(depth.chunks_mut(area)).zip(info.chunks_mut(area)).enumerate()
            {
                self.ascii(frame, top + i * BAND, rgba, z, meta);
            }
        } else {
            self.centers = Vec::new();
            for (i, rgba) in pixels.chunks_mut(area * 4).enumerate() {
                self.band(frame, top + i * BAND, rgba);
            }
        }
    }

    fn ascii(&mut self, frame: &Pass<'_>, top: usize, pixels: &mut [u8], depth: &mut [f32], info: &mut [[u8; 4]]) {
        let bottom = (top + BAND).min(frame.height);
        let width = frame.width;
        depth.fill(1.);
        info.fill([255, 0, 0, 128]);
        let owner = &mut self.centers[..depth.len()];
        owner.fill(0);
        let ids = &frame.bands[top / BAND];
        let (base, panels) = ids.split_at(ids.partition_point(|&i| (i as usize) < frame.first_panel));
        for &id in base {
            let t = &frame.triangles[id as usize];
            for y in t.rows(top, bottom) {
                let row = (y - top) * width;
                let base = t.depth[0] + t.depth[2] * ((y - t.min_y) as f32 + 0.5);
                for x in t.range(0.5, y as f64 + 0.5) {
                    let z = base + t.depth[1] * ((x - t.min_x) as f32 + 0.5);
                    if z < depth[row + x] {
                        depth[row + x] = z.max(0.);
                        owner[row + x] = id + 1;
                    }
                }
            }
        }
        let lines = pixels.as_chunks_mut::<4>().0.chunks_mut(width).zip(info.chunks_mut(width));
        for (i, ((line, info), owners)) in lines.zip(owner.chunks(width)).enumerate() {
            let mut brush = Brush::new(frame, top + i, line, &mut self.tray).marking(info);
            let mut x = 0;
            for run in owners.chunk_by(|a, b| a == b) {
                brush.run(run[0], x..x + run.len());
                x += run.len();
            }
            brush.finish();
        }
        frame.cards.draw_ascii(frame.scene, frame, top, depth, info, pixels);
        for &id in panels {
            let t = &frame.triangles[id as usize];
            let panel = &frame.panels[t.surface as usize];
            for y in t.rows(top, bottom) {
                let row = (y - top) * width;
                let base = t.depth[0] + t.depth[2] * ((y - t.min_y) as f32 + 0.5);
                for x in t.range(0.5, y as f64 + 0.5) {
                    let z = base + t.depth[1] * ((x - t.min_x) as f32 + 0.5);
                    let i = row + x;
                    if z < depth[i]
                        && let Some(sample) = panel.shade(
                            &frame.scene.view,
                            frame.shadow_map(),
                            t.corners(frame),
                            t.overlay(x, y),
                            t.turned,
                        )
                    {
                        depth[i] = z.max(0.);
                        info[i] = sample.info;
                        let out = &mut pixels.as_chunks_mut::<4>().0[i];
                        *out = sample.blend(u32::from_le_bytes(*out)).to_le_bytes();
                    }
                }
            }
        }
    }

    #[inline]
    fn cover(&mut self, t: &Face, id: u32, width: usize, top: usize, bottom: usize) {
        for y in t.min_y.max(top)..(t.max_y + 1).min(bottom) {
            let span = t.span(y);
            if span.first >= span.end {
                continue;
            }
            let row = (y - top) * width;
            let range = row + span.first..row + span.end;
            cover_span(&span, t.depth[1], t.min_x, id, &mut self.depth[range.clone()], &mut self.owner[range]);
        }
    }

    fn cutout(&mut self, frame: &Pass<'_>, t: &Triangle, id: u32, top: usize, bottom: usize) {
        let width = frame.width;
        let surface = &frame.surfaces[t.surface as usize];
        let glyph = crate::glyph::GlyphTriangle::new(&frame.scene.detail, t.corners(frame), surface);
        for y in t.rows(top, bottom) {
            let span = t.span(y);
            if span.first >= span.end {
                continue;
            }
            let row = (y - top) * width;
            let range = row + span.first..row + span.end;
            let line = self.depth[range.clone()].iter_mut().zip(&mut self.owner[range]);
            for (i, (depth, owner)) in line.enumerate() {
                let x = span.first + i;
                let across = t.depth[1] * (x - t.min_x) as f32;
                let z = span.base.map(|z| z + across);
                let closer: [bool; 4] = std::array::from_fn(|s| {
                    (z[s] < depth[s]) & ((x as i32) >= span.left[s]) & ((x as i32) < span.right[s])
                });
                if closer == [false; 4] {
                    continue;
                }
                if let Some(g) = &glyph
                    && !g.covers(&frame.scene.view, frame.shadow_map(), t.overlay(x, y), t.weight_x, t.weight_y)
                {
                    continue;
                }
                if let Coverage::Mask(cutoff) = surface.coverage
                    && opacity(t.corners(frame), surface, t.overlay(x, y)) < cutoff - 0.001
                {
                    continue;
                }
                for s in 0..4 {
                    if closer[s] {
                        (depth[s], owner[s]) = (z[s], id);
                    }
                }
            }
        }
    }

    fn flat_band(&mut self, frame: &Pass<'_>, ids: &[u32], top: usize, rows: &mut [[u8; 4]]) {
        let width = frame.width;
        let height = if width >= 1024 { 4 } else { BAND };
        let area = width * height;
        self.depth.resize(area, [1.; 4]);
        self.owner.resize(area, [0; 4]);
        for (i, block) in rows.chunks_mut(area).enumerate() {
            let start = top + i * height;
            let end = start + block.len() / width;
            self.depth[..block.len()].fill([1.; 4]);
            self.owner[..block.len()].fill([frame.clear; 4]);
            for &id in ids {
                let t = frame.face(id);
                if t.max_y >= start && t.min_y < end {
                    self.cover(t, t.even.unwrap_or(frame.clear), width, start, end);
                }
            }
            for (pixel, &four) in block.iter_mut().zip(&self.owner) {
                *pixel = if four == [four[0]; 4] { four[0] } else { average(four) }.to_le_bytes();
            }
        }
    }

    fn band(&mut self, frame: &Pass<'_>, top: usize, pixels: &mut [u8]) {
        let width = frame.width;
        let bottom = (top + BAND).min(frame.height);
        let rows = pixels.as_chunks_mut::<4>().0;
        let ids = &frame.bands[top / BAND];

        let cards = frame.cards.draws(top / BAND);
        if ids.is_empty() && !cards {
            rows.fill(frame.clear.to_le_bytes());
            return;
        }
        if frame.layers.active() {
            self.events.paint(frame, ids, top, rows);
            return;
        }
        let direct = frame.flat
            && !cards
            && !frame.linear
            && frame.first_panel == frame.first_emission
            && frame.first_emission == frame.triangles.len()
            && frame.first_blend == usize::MAX;
        if direct {
            if ids.len() > MAX_RUNS {
                self.flat_band(frame, ids, top, rows);
                return;
            }
            for (i, line) in rows.chunks_exact_mut(width).enumerate() {
                draw_runs(frame, ids, top + i, line);
            }
            return;
        }
        let (left, end, first) = self.cover_band(frame, top, bottom);
        let overlays = &ids[first..];
        if !overlays.is_empty() || cards {
            self.blend(frame, top, bottom, overlays, rows);
            return;
        }
        rows.fill(frame.clear.to_le_bytes());
        if frame.diffuse_only {
            for (i, (line, owners)) in rows.chunks_exact_mut(width).zip(self.owner.chunks_exact(width)).enumerate() {
                diffuse_line(frame, top + i, left, end, line, owners);
            }
            return;
        }
        if left >= end {
            return;
        }
        for (i, (line, owners)) in rows.chunks_exact_mut(width).zip(self.owner.chunks_exact(width)).enumerate() {
            let brush = Brush::new(frame, top + i, line, &mut self.tray);
            brush.primed(&self.shades, i * width).row(&owners[left..end], left);
            for mixed in &self.tray.mixed {
                let colors = mixed.colors;
                let color = if frame.linear { gloss::resolve(colors) } else { average(colors) };
                line[mixed.x] = color.to_le_bytes();
            }
        }
    }

    pub(crate) fn cover_band(&mut self, frame: &Pass<'_>, top: usize, bottom: usize) -> (usize, usize, usize) {
        let width = frame.width;
        let ids = &frame.bands[top / BAND];
        let area = width * BAND;
        self.depth.resize(area, [1.; 4]);
        self.owner.resize(area, [0; 4]);
        self.depth[..(bottom - top) * width].fill([1.; 4]);
        self.owner[..(bottom - top) * width].fill([0; 4]);
        let mut left = width;
        let mut end = 0;
        let (solid, _) =
            ids.split_at(ids.partition_point(|&id| (id as usize) < frame.first_blend.min(frame.first_panel)));
        for &id in solid {
            let t = &frame.triangles[id as usize];
            left = left.min(t.min_x);
            end = end.max(t.max_x + 1);
            let surface = &frame.surfaces[t.surface as usize];
            if matches!(surface.coverage, Coverage::Mask(_)) || surface.glyph.is_some() {
                self.cutout(frame, t, id + 1, top, bottom);
            } else {
                self.cover(t, id + 1, width, top, bottom);
            }
        }
        frame.prime_shaders(&self.owner[..(bottom - top) * width], top, &mut self.shades);
        (left, end, solid.len())
    }

    fn blend(&mut self, frame: &Pass<'_>, top: usize, bottom: usize, ids: &[u32], rows: &mut [[u8; 4]]) {
        let width = frame.width;
        self.samples.resize(rows.len(), [0; 4]);
        let lines = rows.chunks_exact_mut(width).zip(self.owner.chunks_exact(width));
        for (i, ((line, owners), samples)) in lines.zip(self.samples.chunks_exact_mut(width)).enumerate() {
            Brush::new(frame, top + i, line, &mut self.tray).primed(&self.shades, i * width).row(owners, 0);
            for (samples, pixel) in samples.iter_mut().zip(line) {
                *samples = [u32::from_le_bytes(*pixel); 4];
            }
            for mixed in &self.tray.mixed {
                samples[mixed.x] = mixed.colors;
            }
        }
        self.overlays(frame, top, bottom, ids, rows)
    }

    pub(crate) fn overlays(&mut self, frame: &Pass<'_>, top: usize, bottom: usize, ids: &[u32], rows: &mut [[u8; 4]]) {
        let width = frame.width;
        frame.cards.draw(frame.scene, frame, top, &mut self.depth[..rows.len()], &mut self.samples);
        for &id in ids {
            let t = &frame.triangles[id as usize];
            let slot = t.surface as usize;
            let panel = (frame.first_panel..frame.first_emission).contains(&(id as usize));
            let brush = if id as usize >= frame.first_emission {
                crate::emitter::Brush::new(&frame.emissions[slot], t, frame)
            } else {
                None
            };
            for y in t.rows(top, bottom) {
                let span = t.span(y);
                let row = (y - top) * width;
                self.seen.clear();
                for x in span.first..span.end {
                    let i = row + x;
                    let dx = t.depth[1] * (x - t.min_x) as f32;
                    let z = span.base.map(|v| v + dx);
                    let covered: [bool; 4] = std::array::from_fn(|s| {
                        (x as i32) >= span.left[s]
                            && (x as i32) < span.right[s]
                            && if panel { z[s] < self.depth[i][s] } else { z[s] <= self.depth[i][s] }
                    });
                    if !covered.contains(&true) {
                        continue;
                    }
                    if let Some(brush) = &brush {
                        if self.spots.is_full() {
                            brush.paint(&mut self.spots, &mut self.samples);
                        }
                        self.spots.push(i, covered, [(x - t.min_x) as f32, (y - t.min_y) as u32 as f32]);
                        continue;
                    }
                    let w = t.overlay(x, y);
                    let samples = &mut self.samples[i];
                    if panel {
                        let Some(sample) = frame.panels[slot].shade(
                            &frame.scene.view,
                            frame.shadow_map(),
                            t.corners(frame),
                            w,
                            t.turned,
                        ) else {
                            continue;
                        };
                        for s in 0..4 {
                            if covered[s] {
                                self.depth[i][s] = z[s];
                                samples[s] = sample.blend(samples[s]);
                            }
                        }
                    } else if (id as usize) < frame.first_panel {
                        let surface = &frame.surfaces[slot];
                        let alpha = opacity(t.corners(frame), surface, w);
                        if alpha > 0. && alpha < 0.999 {
                            self.seen.push(Seen { x, covered, alpha });
                        }
                    }
                }
                if self.seen.is_empty() {
                    continue;
                }
                let line = &mut rows[row..row + width];
                let mut brush = Brush::new(frame, y, line, &mut self.tray);
                for run in self.seen.chunk_by(|a, b| a.x + 1 == b.x) {
                    brush.run(id + 1, run[0].x..run[0].x + run.len());
                }
                brush.finish();
                for seen in &self.seen {
                    let color = u32::from_le_bytes(line[seen.x]);
                    let samples = &mut self.samples[row + seen.x];
                    cover_samples(samples, seen.covered, |under| blend::over(color, under, seen.alpha));
                }
            }
            if let Some(brush) = brush.filter(|_| !self.spots.is_empty()) {
                brush.paint(&mut self.spots, &mut self.samples);
            }
        }
        for (pixel, &samples) in rows.iter_mut().zip(&self.samples) {
            *pixel = if frame.linear { gloss::resolve(samples) } else { average(samples) }.to_le_bytes();
        }
    }
}

#[inline]
fn cover_span(span: &Span, slope: f32, min_x: usize, id: u32, depth: &mut [[f32; 4]], owner: &mut [[u32; 4]]) {
    let mut across = (span.first - min_x) as i32 as f32;
    for (x, (before, ids)) in (span.first as i32..).zip(depth.iter_mut().zip(owner)) {
        let z = span.base.map(|d| d + slope * across);
        let closer: [bool; 4] = std::array::from_fn(|s| (z[s] < before[s]) & (x >= span.left[s]) & (x < span.right[s]));
        *before = std::array::from_fn(|s| if closer[s] { z[s] } else { before[s] });
        *ids = std::array::from_fn(|s| {
            let mask = 0u32.wrapping_sub(u32::from(closer[s]));
            (ids[s] & !mask) | (id & mask)
        });
        across += 1.;
    }
}

#[inline]
pub(crate) fn cover_samples(samples: &mut [u32; 4], covered: [bool; 4], mix: impl Fn(u32) -> u32) {
    let first = samples[0];
    if *samples == [first; 4] {
        let mixed = mix(first);
        *samples = covered.map(|covered| if covered { mixed } else { first });
        return;
    }
    for (sample, covered) in samples.iter_mut().zip(covered) {
        if covered {
            *sample = mix(*sample);
        }
    }
}

const MAX_RUNS: usize = 24;

#[derive(Clone, Copy, Default)]
struct Run {
    span: Span,
    min_x: usize,
    slope: f32,
    color: u32,
}

impl Run {
    #[inline]
    fn depths(&self, x: usize) -> [f32; 4] {
        let delta = self.slope * (x - self.min_x) as i32 as f32;
        self.span.base.map(|v| v + delta)
    }

    fn solid(&self, first: usize, end: usize) -> Range<usize> {
        let [a, b, c, d] = self.span.left;
        let left = a.max(b).max(c.max(d)) as usize;
        let [a, b, c, d] = self.span.right;
        let right = a.min(b).min(c.min(d)) as usize;
        let a = left.clamp(first, end);
        let b = right.clamp(a, end);
        if a < b {
            let far = if self.slope > 0. { b - 1 } else { a };
            if self.depths(far).into_iter().all(|z| z < 1.) {
                return a..b;
            }
        }
        first..first
    }
}
fn draw_runs(frame: &Pass<'_>, ids: &[u32], y: usize, line: &mut [[u8; 4]]) {
    let mut runs = [Run::default(); MAX_RUNS];
    let mut count = 0;
    for &id in ids {
        let t = frame.face(id);
        if y < t.min_y || y > t.max_y {
            continue;
        }
        let span = t.span(y);
        if span.first < span.end {
            runs[count] = Run { span, min_x: t.min_x, slope: t.depth[1], color: t.even.unwrap_or(frame.clear) };
            count += 1;
        }
    }
    let runs = &runs[..count];
    let empty = Run::default();
    let mut active = [&empty; MAX_RUNS];
    let mut first = 0;
    while first < line.len() {
        let mut end = line.len();
        let mut n = 0;
        for run in runs {
            if run.span.first > first {
                end = end.min(run.span.first);
            } else if run.span.end > first {
                end = end.min(run.span.end);
                active[n] = run;
                n += 1;
            }
        }
        match &active[..n] {
            [] => line[first..end].fill(frame.clear.to_le_bytes()),
            [run] => {
                let solid = run.solid(first, end);
                line[solid.clone()].fill(run.color.to_le_bytes());
                resolve_runs(&[*run], frame.clear, first, &mut line[first..solid.start]);
                resolve_runs(&[*run], frame.clear, solid.end, &mut line[solid.end..end]);
            }
            many => resolve_runs(many, frame.clear, first, &mut line[first..end]),
        }
        first = end;
    }
}

#[inline]
fn resolve_runs(runs: &[&Run], clear: u32, first: usize, line: &mut [[u8; 4]]) {
    for (i, pixel) in line.iter_mut().enumerate() {
        let x = first + i;
        let mut depth = [1.; 4];
        let mut colors = [clear; 4];
        for run in runs {
            let span = &run.span;
            let z = run.depths(x);
            for s in 0..4 {
                let closer = ((x as i32) >= span.left[s]) & ((x as i32) < span.right[s]) & (z[s] < depth[s]);
                depth[s] = if closer { z[s] } else { depth[s] };
                let mask = 0u32.wrapping_sub(u32::from(closer));
                colors[s] = (colors[s] & !mask) | (run.color & mask);
            }
        }
        *pixel = average(colors).to_le_bytes();
    }
}

fn diffuse_line(frame: &Pass<'_>, y: usize, left: usize, end: usize, line: &mut [[u8; 4]], owners: &[[u32; 4]]) {
    let mut brushes = [(0_u32, 0_usize, [0_u32; 4]); 8];
    let mut x = left;
    while x < end {
        let ids = owners[x];
        let id = ids[0];
        let mut sample = |id: u32| {
            if id == 0 {
                return frame.clear;
            }
            let (old, first, pixels) = &mut brushes[id as usize & 7];
            if id != *old || x >= *first + 4 {
                let t = &frame.triangles[id as usize - 1];
                *pixels = if let Some(color) = t.even { [color; 4] } else { frame.diffuse_quad(t, x, y) };
                (*old, *first) = (id, x);
            }
            pixels[x - *first]
        };
        if ids == [id; 4] {
            if id != 0 {
                let color = sample(id);
                line[x] = color.to_le_bytes();
                let (_, first, colors) = brushes[id as usize & 7];
                let last = (first + 4).min(end);
                x += 1;
                while x < last && owners[x] == ids {
                    line[x] = colors[x - first].to_le_bytes();
                    x += 1;
                }
            } else {
                x += 1;
            }
        } else {
            let mut colors = [0; 4];
            for i in 0..4 {
                colors[i] = if i > 0 && ids[i] == ids[i - 1] { colors[i - 1] } else { sample(ids[i]) };
            }
            line[x] = average(colors).to_le_bytes();
            x += 1;
        }
    }
}
