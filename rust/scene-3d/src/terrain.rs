#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
use super::apple_math::inverse;
use super::*;
use loom_terrain_particles::{
    Error,
    terrain::{Grid, GridParams, HeightField},
};
pub struct Terrain<'a> {
    grid: HeightField<'a>,
    size: [usize; 2],
    origin: [f32; 2],
    cell: f32,
    blocks: bool,
}
impl<'a> Terrain<'a> {
    pub fn new(p: GridParams<'_>, heights: &'a [f32]) -> Result<Self, Error> {
        Ok(Self::from_grid(p, Grid::new(p, heights)?.into_field()))
    }
    #[inline]
    pub fn borrow_samples(p: GridParams<'_>, heights: &'a [f32]) -> Result<Self, Error> {
        Ok(Self::from_grid(p, HeightField::borrow(p, heights)?))
    }
    #[inline]
    fn from_grid(p: GridParams<'_>, grid: HeightField<'a>) -> Self {
        Self {
            grid,
            size: [p.width, p.depth],
            origin: p.origin(),
            cell: p.cell,
            blocks: p.blocks,
        }
    }
    #[inline]
    pub fn surface(&self, x: f32, z: f32) -> Option<(f32, V)> {
        let hit = self.grid.surface_with_normal(x, z, normalized)?;
        Some((hit.height, hit.normal))
    }
    #[inline]
    pub fn ray(&self, o: V, d: V) -> Option<(f32, V)> {
        if !o.into_iter().chain(d).all(f32::is_finite) {
            return None;
        }
        if d[0] == 0. && d[2] == 0. {
            let (height, normal) = self.surface(o[0], o[2])?;
            let t = (height - o[1]) / d[1];
            return (t >= 0. && t.is_finite()).then_some((t, normal));
        }
        if self.blocks {
            self.traverse::<true>(o, d)
        } else {
            self.traverse::<false>(o, d)
        }
    }

    #[inline(always)]
    fn traverse<const BLOCKS: bool>(&self, o: V, d: V) -> Option<(f32, V)> {
        let (mut start, mut end) = (0f32, f32::MAX);
        for (k, lo) in [0, 2].into_iter().zip(self.origin) {
            if d[k] == 0. {
                if o[k] < lo || o[k] > -lo {
                    return None;
                }
            } else {
                let a = (lo - o[k]) / d[k];
                let b = (-lo - o[k]) / d[k];
                start = start.max(a.min(b));
                end = end.min(a.max(b))
            }
        }
        if start > end || !start.is_finite() {
            return None;
        }
        let entry = add(o, scale(d, start));
        if !entry[0].is_finite() || !entry[2].is_finite() {
            return None;
        }
        let cell = self.cell;
        let [x, z] = self.origin;
        let [w, h] = self.size;
        let mut i = (((entry[0] - x) / cell) as usize).min(w - 1);
        let mut j = (((entry[2] - z) / cell) as usize).min(h - 1);
        let [dx, dz] = [d[0], d[2]].map(|v| if v > 0. { 1isize } else { -1 });
        let boundary = |k: usize, index: usize, origin: f32, delta: isize| {
            if d[k] == 0. {
                f32::INFINITY
            } else {
                (origin + (index + (delta > 0) as usize) as f32 * cell - o[k]) / d[k]
            }
        };
        let mut tx = boundary(0, i, x, dx);
        let mut tz = boundary(2, j, z, dz);
        let mut previous: Option<f32> = None;
        let mut wall = [0.; 3];
        while i < w && j < h {
            let a = [
                x + i as f32 * cell,
                self.grid.sample(i, j)?,
                z + j as f32 * cell,
            ];
            let next = tx.min(tz).min(end);
            if BLOCKS {
                let y = o[1] + d[1] * start;
                if let Some(p) = previous {
                    if p != a[1] && y >= p.min(a[1]) && y <= p.max(a[1]) {
                        return Some((start, if p < a[1] { wall } else { wall.map(|x| 0. - x) }));
                    }
                }
                if d[1] != 0. {
                    let t = (a[1] - o[1]) / d[1];
                    if t >= start && t <= next {
                        return Some((t, [0., 1., 0.]));
                    }
                }
                previous = Some(a[1])
            } else {
                let b = self.grid.raw(i + 1, j)?;
                let c = self.grid.raw(i, j + 1)?;
                let far = self.grid.raw(i + 1, j + 1)?;
                let mut best: Option<(f32, V)> = None;
                for upper in [false, true] {
                    let n = if upper {
                        [c - far, cell, b - far]
                    } else {
                        [a[1] - b, cell, a[1] - c]
                    };
                    let denom = dot(d, n);
                    if denom == 0. {
                        continue;
                    }
                    let anchor = if upper {
                        [x + (i + 1) as f32 * cell, far, z + (j + 1) as f32 * cell]
                    } else {
                        a
                    };
                    let t = dot(sub(anchor, o), n) / denom;
                    if !(t >= start && t <= next) {
                        continue;
                    }
                    let p = add(o, scale(d, t));
                    let diag = (p[0] - a[0]) + (p[2] - a[2]);
                    if (if upper { diag >= cell } else { diag <= cell })
                        && best.is_none_or(|b| t < b.0)
                    {
                        best = Some((t, normalized(n)))
                    }
                }
                if best.is_some() {
                    return best;
                }
            }
            if next >= end {
                break;
            }
            let cross_z = tz <= tx;
            if tx <= tz {
                i = i.wrapping_add_signed(dx);
                tx = boundary(0, i, x, dx);
                wall = [-dx as f32, 0., 0.]
            }
            if cross_z {
                j = j.wrapping_add_signed(dz);
                tz = boundary(2, j, z, dz);
                wall = [0., 0., -dz as f32]
            }
            start = next
        }
        None
    }
}

pub struct Ground<'g, 'a> {
    terrain: &'g Terrain<'a>,
    matrix: Matrix,
    inverse: Matrix,
    direction: V,
    start: f32,
    vertical: bool,
}

impl Ground<'_, '_> {
    #[inline]
    pub fn height(&self, x: f32, z: f32) -> Option<f32> {
        let origin = xyz(transform(self.inverse, [x, self.start, z, 1.]));
        let [x, y, z] = if self.vertical {
            let hit = self
                .terrain
                .grid
                .surface_with_normal(origin[0], origin[2], |n| n)?;
            [origin[0], hit.height, origin[2]]
        } else {
            let (distance, _) = self.terrain.ray(origin, self.direction)?;
            add(origin, scale(self.direction, distance))
        };
        Some(transform(self.matrix, [x, y, z, 1.])[1])
    }
}

impl<'a> Terrain<'a> {
    pub fn placed(&self, matrix: Matrix) -> Option<Ground<'_, 'a>> {
        let inverse = inverse(matrix)?;
        let direction = xyz(inverse[1]).map(|n| -n);
        let vertical = direction[0] == 0. && direction[2] == 0.;
        let start = if vertical {
            0.
        } else {
            let extent = matrix[0][1].abs() * -self.origin[0]
                + matrix[1][1].abs() * 1100.
                + matrix[2][1].abs() * -self.origin[1];
            let top = matrix[3][1] + extent;
            top + (top.abs() * f32::EPSILON * 2.).max(1.)
        };
        Some(Ground {
            terrain: self,
            matrix,
            inverse,
            direction,
            start,
            vertical,
        })
    }
}
