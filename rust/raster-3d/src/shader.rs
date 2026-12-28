use crate::{Frame, Triangle, math::*};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, Default)]
pub struct MaterialPoint {
    pub world: [f32; 3],
    pub normal: [f32; 3],
    pub local: [f32; 3],
    pub local_normal: [f32; 3],
    pub color: [f32; 4],
    pub screen: [f32; 2],
}

pub trait MaterialShader: std::fmt::Debug + Send + Sync {
    fn cost(&self) -> f64;
    fn shade(&self, p: MaterialPoint) -> [f32; 4];
    fn shade_all(&self, points: &[MaterialPoint], colors: &mut [[f32; 4]]) {
        for (color, &p) in colors.iter_mut().zip(points) {
            *color = self.shade(p);
        }
    }
}

const ROOM: usize = 64;

#[derive(Default)]
pub(crate) struct Shades {
    colors: Vec<[u32; 4]>,
    waiting: Vec<Waiting>,
}

#[derive(Clone, Copy)]
struct Waiting {
    index: usize,
    x: usize,
    y: usize,
    place: Place,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Pixel(usize, usize),
    Block(usize, usize),
}

impl Shades {
    pub fn bytes(&self) -> usize {
        self.colors.capacity() * size_of::<[u32; 4]>() + self.waiting.capacity() * size_of::<Waiting>()
    }

    #[inline]
    pub fn found(&self, frame: &Frame, i: usize, ids: [u32; 4], id: u32) -> Option<u32> {
        let colors = self.colors.get(i)?;
        frame.is_shaded_alone(id).then(|| colors[ids.iter().position(|&other| other == id).unwrap_or(0)])
    }
}

pub(crate) struct Samples {
    shift: usize,
    costs: [f64; 5],
    shared_from: usize,
    bounds: [usize; 4],
    shared: bool,
    columns: usize,
    left: usize,
    top: usize,
    pixels: Vec<OnceLock<(usize, u32)>>,
    edges: Mutex<HashMap<(usize, usize), u32>>,
}

impl Samples {
    fn index(&self, x: usize, y: usize) -> usize {
        ((y >> self.shift) - self.top) * self.columns + ((x >> self.shift) - self.left)
    }

    fn new(bounds: [usize; 4], costs: [f64; 5], shared_from: usize, shift: usize) -> Self {
        let [left, top, right, bottom] = bounds.map(|v| v >> shift);
        let columns = right - left + 1;
        let count = if shift == 0 { 0 } else { columns * (bottom - top + 1) };
        Self {
            shift,
            costs,
            shared_from,
            bounds,
            shared: shift >= shared_from,
            columns,
            left,
            top,
            pixels: vec![OnceLock::new(); count],
            edges: Mutex::default(),
        }
    }
}

fn mix<const N: usize>([a, b, c]: [[f32; N]; 3], w: [f32; 3]) -> [f32; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w[1] + (c[i] - a[i]) * w[2])
}

fn visit_quads(line: &[[u32; 4]], mut load: impl FnMut(usize, usize)) {
    let mut brushes = [(0, 0); 8];
    for (x, ids) in line.iter().enumerate() {
        if *ids == [0; 4] {
            continue;
        }
        for &id in ids {
            let brush = &mut brushes[id as usize & 7];
            if brush.0 == id && x < brush.1 {
                continue;
            }
            *brush = (id, x + 4);
            if id != 0 {
                load(x, id as usize - 1);
            }
        }
    }
}

impl Frame {
    pub(crate) fn sample_bytes(&self) -> usize {
        self.samples.capacity() * size_of::<Option<Samples>>()
            + self
                .samples
                .iter()
                .flatten()
                .map(|s| {
                    let edges = s.edges.lock().unwrap_or_else(|e| e.into_inner());
                    s.pixels.capacity() * size_of::<OnceLock<(usize, u32)>>()
                        + edges.capacity() * size_of::<((usize, usize), u32)>()
                })
                .sum::<usize>()
    }

    pub(crate) fn prepare_shaders(&mut self) {
        self.samples.clear();
        if !self.surfaces.iter().any(|s| s.shader.is_some()) {
            return;
        }
        self.samples.resize_with(self.surfaces.len(), || None);
        let mut bounds = vec![([usize::MAX, usize::MAX, 0, 0], [0.; 5]); self.surfaces.len()];
        for t in &self.triangles {
            if self.surfaces[t.surface as usize].shader.is_none() {
                continue;
            }
            let (b, counts) = &mut bounds[t.surface as usize];
            b[0] = b[0].min(t.min_x);
            b[1] = b[1].min(t.min_y);
            b[2] = b[2].max(t.max_x);
            b[3] = b[3].max(t.max_y);
            let [a, b, c] = t.corners(self).map(|v| v.screen);
            let area =
                ((b[0] - a[0]) as f64 * (c[1] - a[1]) as f64 - (b[1] - a[1]) as f64 * (c[0] - a[0]) as f64).abs() * 0.5;
            for (k, sum) in counts.iter_mut().enumerate() {
                let cols = ((t.max_x >> k) - (t.min_x >> k) + 1) as f64;
                let rows = ((t.max_y >> k) - (t.min_y >> k) + 1) as f64;
                *sum += (cols * rows).min(area / (1 << (2 * k)) as f64 + 2. * (cols + rows));
            }
        }
        let mut budget = 1e8;
        for (i, ([left, top, right, bottom], counts)) in bounds.into_iter().enumerate() {
            let Some(program) = self.surfaces[i].shader.as_ref() else { continue };
            if right < left || bottom < top {
                continue;
            }
            let mut shared_from = counts.len();
            let mut costs = counts;
            for (shift, cost) in costs.iter_mut().enumerate() {
                let columns = (right >> shift) - (left >> shift) + 1;
                let rows = (bottom >> shift) - (top >> shift) + 1;
                let all = (columns * rows) as f64;
                if shift > 0 && *cost > 2. * all {
                    shared_from = shared_from.min(shift);
                }
                if shift >= shared_from {
                    *cost = cost.min(all);
                }
                *cost *= program.cost();
            }
            // Keep an oversized material alive at its coarsest level. Dropping it
            // when no sampling level fits the remaining budget makes the whole
            // surface render as the flat fallback colour. A coarse first pass is
            // still useful, and `finer_bands` can refine it when budget permits.
            let shift = costs.iter().position(|&cost| cost <= budget).unwrap_or(costs.len() - 1);
            budget = (budget - costs[shift]).max(0.);
            self.samples[i] = Some(Samples::new([left, top, right, bottom], costs, shared_from, shift));
        }
    }

    pub(crate) fn finer_bands(&mut self) -> Option<(std::ops::Range<usize>, usize)> {
        let mut order: Vec<_> = self.samples.iter_mut().flatten().collect();
        if !order.iter().any(|s| s.shift > 0) {
            return None;
        }
        order.sort_by(|a, b| a.costs[0].total_cmp(&b.costs[0]));
        let mut work = order.iter().map(|s| s.costs[s.shift]).sum::<f64>();
        let mut start = usize::MAX;
        let mut end = 0;
        let mut changed = false;
        for s in order {
            start = start.min(s.bounds[1] / crate::BAND);
            end = end.max(s.bounds[3] / crate::BAND + 1);
            let held = s.costs[s.shift];
            if let Some(shift) = s.costs[..s.shift].iter().position(|cost| cost - held <= 6e9 - work) {
                work += s.costs[shift] - held;
                *s = Samples::new(s.bounds, s.costs, s.shared_from, shift);
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        let per_draw = ((end - start) as f64 * (1e8 / work).min(1.)) as usize;
        Some((start..end, per_draw.max(1)))
    }

    fn shader_owner(&self, index: usize, t: &Triangle) -> usize {
        if index == 0 {
            return index;
        }
        let prior = &self.triangles[index - 1];
        if prior.surface == t.surface && t.vertices.iter().filter(|i| prior.vertices.contains(i)).count() == 2 {
            let normal = self.vertices[t.vertices[0] as usize].normal;
            if t.vertices.iter().chain(&prior.vertices).all(|&i| self.vertices[i as usize].normal == normal) {
                return index - 1;
            }
        }
        index
    }

    fn is_shaded_alone(&self, id: u32) -> bool {
        let Some(t) = self.triangles.get((id as usize).wrapping_sub(1)) else { return false };
        matches!(&self.samples[t.surface as usize], Some(samples) if samples.shift == 0)
    }

    fn wait(&self, shades: &mut Shades, index: usize, x: usize, y: usize, place: Place) {
        if shades.waiting.len() == ROOM {
            self.settle(shades);
        }
        shades.waiting.push(Waiting { index, x, y, place });
    }

    fn wait_for_block(&self, shades: &mut Shades, samples: &Samples, index: usize, x: usize, y: usize) {
        let t = &self.triangles[index];
        let owner = if samples.shared { 0 } else { self.shader_owner(index, t) };
        let at = samples.index(x, y);
        let place = Place::Block(at, owner);
        let is_same = |w: &Waiting| w.place == place && self.triangles[w.index].surface == t.surface;
        let is_known = match samples.pixels[at].get() {
            Some(&(saved, _)) if saved == owner => true,
            Some(_) => samples.edges.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(at, owner)),
            None => false,
        };
        if !is_known && !shades.waiting.iter().any(is_same) {
            self.wait(shades, index, x, y, place);
        }
    }

    fn settle(&self, shades: &mut Shades) {
        let Shades { colors, waiting } = shades;
        while let Some(first) = waiting.first() {
            let surface = self.triangles[first.index].surface;
            let is_next = |w: &Waiting| self.triangles[w.index].surface == surface;
            let mut points = [MaterialPoint::default(); ROOM];
            let mut shaded = [[0.; 4]; ROOM];
            let mut count = 0;
            for w in waiting.iter().filter(|w| is_next(w)) {
                points[count] = self.material_point(&self.triangles[w.index], w.x, w.y);
                count += 1;
            }
            if let Some(program) = &self.surfaces[surface as usize].shader {
                program.shade_all(&points[..count], &mut shaded[..count]);
            }
            for (w, color) in waiting.iter().filter(|w| is_next(w)).zip(shaded) {
                let color = pack(xyz(color));
                match (w.place, &self.samples[surface as usize]) {
                    (Place::Pixel(i, sample), _) => colors[i][sample] = color,
                    (Place::Block(at, owner), Some(samples))
                        if samples.pixels[at].get_or_init(|| (owner, color)).0 != owner =>
                    {
                        let mut edges = samples.edges.lock().unwrap_or_else(|e| e.into_inner());
                        edges.entry((at, owner)).or_insert(color);
                    }
                    _ => {}
                }
            }
            waiting.retain(|w| !is_next(w));
        }
    }

    pub(crate) fn prime_shaders(&self, owners: &[[u32; 4]], top: usize, shades: &mut Shades) {
        shades.colors.clear();
        if self.samples.iter().flatten().any(|s| s.shift == 0) {
            shades.colors.resize(owners.len(), [0; 4]);
            for (i, ids) in owners.iter().enumerate() {
                for (sample, &id) in ids.iter().enumerate() {
                    if !ids[..sample].contains(&id) && self.is_shaded_alone(id) {
                        let (x, y) = (i % self.width, top + i / self.width);
                        self.wait(shades, id as usize - 1, x, y, Place::Pixel(i, sample));
                    }
                }
            }
            self.settle(shades);
        }
        if !self.samples.iter().flatten().any(|s| s.shift > 0) {
            return;
        }
        for (row, line) in owners.chunks_exact(self.width).enumerate() {
            let y = top + row;
            visit_quads(line, |x, index| {
                let t = &self.triangles[index];
                let Some(samples) = &self.samples[t.surface as usize] else { return };
                let k = samples.shift;
                if k == 0 {
                    return;
                }
                let center = |v: usize, limit: usize| (((v >> k) << k) + (1 << (k - 1))).min(limit - 1);
                let cy = center(y, self.height);
                for xx in x..(x + 4).min(self.width) {
                    if xx != x && !line[xx].contains(&(index as u32 + 1)) {
                        continue;
                    }
                    let cx = center(xx, self.width);
                    if !samples.shared {
                        if cx == xx && cy == y {
                            self.wait_for_block(shades, samples, index, xx, y);
                        }
                        continue;
                    }
                    if samples.pixels[samples.index(xx, y)].get().is_some() {
                        continue;
                    }
                    let middle = owners[(cy - top) * self.width + cx].iter().find_map(|&id| {
                        let j = id.checked_sub(1)? as usize;
                        (self.triangles[j].surface == t.surface).then_some(j)
                    });
                    if let Some(j) = middle {
                        self.wait_for_block(shades, samples, j, cx, cy);
                    } else {
                        self.wait_for_block(shades, samples, index, xx, y);
                    }
                }
            });
        }
        self.settle(shades);
    }

    fn material_point(&self, t: &Triangle, x: usize, y: usize) -> MaterialPoint {
        let v = t.corners(self);
        let w = shares(t.weight_at(x, y));
        MaterialPoint {
            world: mix(v.map(|p| p.world), w),
            normal: mix(v.map(|p| p.normal), w),
            local: mix(v.map(|p| p.local), w),
            local_normal: mix(v.map(|p| p.local_normal), w),
            color: mix(v.map(|p| p.color), w),
            screen: [(x as f32 + 0.5) / self.width as f32, (y as f32 + 0.5) / self.height as f32],
        }
    }

    pub(crate) fn shader_color(&self, index: usize, t: &Triangle, x: usize, y: usize) -> Option<u32> {
        let i = t.surface as usize;
        let program = self.surfaces[i].shader.as_ref()?;
        let samples = self.samples.get(i)?.as_ref()?;
        let shade = || pack(xyz(program.shade(self.material_point(t, x, y))));
        let k = samples.shift;
        if k == 0 {
            return Some(shade());
        }
        let owner = if samples.shared { 0 } else { self.shader_owner(index, t) };
        let at = samples.index(x, y);
        let &(saved, color) = samples.pixels[at].get_or_init(|| (owner, shade()));
        if owner == saved {
            return Some(color);
        }
        let mut edges = samples.edges.lock().unwrap_or_else(|e| e.into_inner());
        Some(*edges.entry((at, owner)).or_insert_with(shade))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Projected, Surface, Triangle, geometry::Edge, geometry::Face};
    use std::sync::Arc;

    #[derive(Debug)]
    struct ExpensiveShader;

    impl MaterialShader for ExpensiveShader {
        fn cost(&self) -> f64 {
            1e12
        }

        fn shade(&self, _point: MaterialPoint) -> [f32; 4] {
            [1., 0., 0., 1.]
        }
    }

    #[test]
    fn oversized_shader_keeps_a_coarse_pass() {
        let mut frame = Frame::default();
        frame.width = 800;
        frame.height = 800;
        frame.surfaces.push(Surface { shader: Some(Arc::new(ExpensiveShader)), ..Surface::default() });
        frame.vertices = vec![
            Projected { screen: [0., 0., 0., 1.], ..Projected::default() },
            Projected { screen: [800., 0., 0., 1.], ..Projected::default() },
            Projected { screen: [0., 800., 0., 1.], ..Projected::default() },
        ];
        let face = Face {
            even: None,
            min_x: 0,
            max_x: 799,
            min_y: 0,
            max_y: 799,
            edges: [
                Edge::new([0., 0.], [800., 0.]),
                Edge::new([800., 0.], [0., 800.]),
                Edge::new([0., 800.], [0., 0.]),
            ],
            depth: [0., 0., 0.],
        };
        frame.triangles.push(Triangle {
            vertices: [0, 1, 2],
            surface: 0,
            face,
            turned: false,
            fog_base: None,
            weight: [0.; 3],
            weight_x: [0.; 3],
            weight_y: [0.; 3],
        });

        frame.prepare_shaders();

        let samples = frame.samples[0].as_ref().expect("oversized shader must remain active");
        assert!(samples.shift > 0, "the first pass should be coarse when the budget is exhausted");
    }
}

#[test]
fn overlapping_quads_keep_the_first_visible_triangle_across_a_block_boundary() {
    let line = [[0; 4], [2; 4], [2; 4], [2; 4], [1, 2, 3, 0], [2; 4]];
    let mut seen = Vec::new();
    visit_quads(&line, |x, index| {
        for i in x..(x + 4).min(line.len()) {
            if i == 4 && line[i].contains(&(index as u32 + 1)) {
                seen.push(index);
            }
        }
    });
    assert_eq!(seen, [1, 0, 2]);
}
