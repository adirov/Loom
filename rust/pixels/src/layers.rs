use crate::blocks::{Colors, HALVES, LANES, alphas, colors, each, padded, spread};
use crate::canvas::{Area, Canvas, over_color, over_levels, over_runs, over_table, over_table_axial};
use crate::grid::{Color, Image, Level, Spot, Spots, levels, times};
use crate::number::{least, most};
use crate::outline::{Element, Pen, Point, chorded, dashed, oriented, outline, polylines, trimmed};
use crate::round::{Round, shaped};
use crate::runs::{Runs, fill};
use crate::sampler::sampled;
use crate::shape::Place;
use std::f64::consts::PI;
use std::ops::Range;

const STEPS: usize = 1024;

#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub image: Image<'a>,
    pub corner: Point,
    pub size: Point,
    pub is_nearest: bool,
    pub tint: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    Axial,
    Radial,
    Conic,
}

#[derive(Clone, Copy, Debug)]
pub struct Gradient<'a> {
    pub spread: Spread,
    pub size: Point,
    pub start: Point,
    pub end: Point,
    pub colors: &'a [[f32; 4]],
    pub places: Option<&'a [f64]>,
}

pub(crate) struct Picture<'a> {
    look: &'a Look<'a>,
    inverse: &'a Place,
    coverage: Runs,
    area: Area,
    scale: Point,
    spots: Vec<Spot>,
    is_whole: bool,
}

#[derive(Default)]
pub(crate) struct Mixed {
    rows: [Option<usize>; 2],
    lines: [Vec<Colors>; 2],
}

impl<'a> Picture<'a> {
    pub fn new(look: &'a Look, area: &Area, inverse: &'a Place, frame: &Round, clip: Option<&Round>) -> Self {
        let coverage = if look.size[0] > 0.0 && look.size[1] > 0.0 {
            let shapes: Vec<&Round> = std::iter::once(frame).chain(clip).collect();
            shaped(area, inverse, &shapes, |point| {
                let covered = frame.coverage(point);
                clip.map_or(covered, |clip| covered * clip.coverage(point))
            })
        } else {
            Runs::new(area.rows.start)
        };
        let scale = [look.image.width as f64 / look.size[0], look.image.height as f64 / look.size[1]];
        let area = coverage.area();
        let mut result = Self { look, inverse, coverage, area, scale, spots: Vec::new(), is_whole: false };
        if inverse.is_upright() {
            let spot = |column: i64| {
                let at = result.place(inverse.center(column, 0)[0], 0);
                Spot::new(at, look.image.width, look.is_nearest)
            };
            result.spots = result.area.columns.clone().map(spot).collect();
            result.is_whole = look.tint.is_none()
                && result.spots.iter().all(|spot| spot.blend == 0.0)
                && result.spots.windows(2).all(|pair| pair[1].first == pair[0].first + 1);
        }
        result
    }

    pub fn area(&self) -> &Area {
        &self.area
    }

    #[inline(always)]
    fn place(&self, at: f64, axis: usize) -> f64 {
        let at = (at - self.look.corner[axis]) * self.scale[axis];
        if self.look.is_nearest {
            most(0.0, least(at, [self.look.image.width, self.look.image.height][axis] as f64))
        } else {
            most(-1e9, least(1e9, at))
        }
    }

    pub fn paint(&self, state: &mut Mixed, row: i64, first: i64, out: &mut [Level]) {
        let (image, runs) = (&self.look.image, self.coverage.row(row));
        if !self.inverse.is_upright() {
            return over_runs(out, first, runs, |index| self.turned(first + index as i64, row));
        }
        let down = Spot::new(self.place(self.inverse.center(0, row)[1], 1), image.height, self.look.is_nearest);
        let spots = &self.spots[(first - self.area.columns.start) as usize..][..out.len()];
        if self.is_whole && down.blend == 0.0 && !spots.is_empty() {
            return over_levels(out, first, runs, &image.row(down.first)[spots[0].first..]);
        }
        for row in [down.first, down.second] {
            if state.rows[row % 2] != Some(row) {
                state.rows[row % 2] = Some(row);
                let levels = image.row(row);
                state.lines[row % 2].clear();
                state.lines[row % 2].extend(spots.chunks(LANES).map(|spots| {
                    let spots: [Spot; LANES] = padded(spots);
                    let parts = spread(&spots.map(|spot| spot.blend));
                    let left = colors(&spots.map(|spot| levels[spot.first]));
                    let right = colors(&spots.map(|spot| levels[spot.second]));
                    each(|index| left[index] * (1.0 - parts[index]) + right[index] * parts[index])
                }));
            }
        }
        let [upper, lower] = [down.first, down.second].map(|row| &state.lines[row % 2]);
        over_runs(out, first, runs, |index| {
            let (upper, lower) = (&upper[index / LANES], &lower[index / LANES]);
            self.tinted(each(|index| upper[index] * (1.0 - down.blend) + lower[index] * down.blend))
        });
    }

    fn turned(&self, first: i64, row: i64) -> Colors {
        let (left, y) = (first as f64, row as f64 + 0.5);
        let Place { a, b, c, d, tx, ty } = *self.inverse;
        let image = &self.look.image;
        let spots = |axis: usize, step: f64, shift: f64, origin: f64, count: usize| {
            let places = HALVES.map(|half| self.place(step * (left + half) + shift + origin, axis));
            Spots::new(&places, count, self.look.is_nearest)
        };
        self.tinted(sampled(image, &spots(0, a, c * y, tx, image.width), &spots(1, b, d * y, ty, image.height)))
    }

    fn tinted(&self, colors: Colors) -> Colors {
        match self.look.tint {
            Some(tint) => {
                let alphas = alphas(&colors);
                each(|index| tint[index % 4] * alphas[index])
            }
            None => colors,
        }
    }
}

impl Canvas {
    pub fn draw_image(&mut self, look: &Look, area: &Area, inverse: &Place, frame: &Round, clip: Option<&Round>) {
        let picture = Picture::new(look, area, inverse, frame, clip);
        self.change_with(picture.area(), 4, |state, row, first, line| picture.paint(state, row, first, line));
    }

    pub fn draw_bilinear(&mut self, image: Image, area: &Area, [l, t, r, b]: [f32; 4], opacity: f32) {
        let area = self.whole().shared(area);
        if area.is_empty() || !(r > l && b > t && opacity > 0.0) {
            return;
        }
        let sx = 1.0 / ((r - l) / image.width as f32);
        let sy = 1.0 / ((b - t) / image.height as f32);
        let shift = [-l * sx, -t * sy];
        if ![sx, sy, shift[0], shift[1], opacity].into_iter().all(f32::is_finite) || sx == 0.0 || sy == 0.0 {
            return;
        }
        let plan =
            crate::bilinear::Bilinear::new(area.columns.clone(), area.rows.clone(), image.size(), [sx, sy], shift);
        self.change_with(&area, 4, |lines, y, _, out| plan.paint(lines, y, |row| image.row(row), out, opacity, None));
    }

    pub fn shade_alpha(
        &mut self,
        colors: &[[f32; 4]],
        places: &[f64],
        parameter: impl Fn(f64, f64) -> Option<f64> + Sync,
    ) {
        let table = ramp(colors, Some(places));
        if table.is_empty() {
            return;
        }
        self.change_with(&self.whole().clone(), 4, |(), row, first, line| {
            for (x, pixel) in (first..).zip(line) {
                if pixel[3] != 0 {
                    let part = parameter(x as f64 + 0.5, row as f64 + 0.5);
                    *pixel = part.map_or([0; 4], |value| {
                        let index = (value.clamp(0., 1.) * (STEPS - 1) as f64).round() as usize;
                        crate::grid::levels(times(table[index], f32::from(pixel[3])))
                    });
                }
            }
        });
    }

    pub fn draw_gradient(&mut self, gradient: &Gradient, area: &Area, inverse: &Place, round: &Round) {
        let table = ramp(gradient.colors, gradient.places);
        if !(gradient.size[0] > 0.0 && gradient.size[1] > 0.0) || table.is_empty() {
            return;
        }
        let along: Point = std::array::from_fn(|axis| gradient.end[axis] - gradient.start[axis]);
        let coverage = shaped(area, inverse, &[round], |point| round.coverage(point));
        let (length, turn) = (along[0] * along[0] + along[1] * along[1], along[1].atan2(along[0]));
        let index = |column: i64, row: i64| {
            let point = inverse.center(column, row);
            let [x, y]: Point = std::array::from_fn(|axis| point[axis] / gradient.size[axis] - gradient.start[axis]);
            let part = match gradient.spread {
                Spread::Axial if length > 0.0 => (x * along[0] + y * along[1]) / length,
                Spread::Axial => 0.0,
                Spread::Radial if along[0] != 0.0 && along[1] != 0.0 => (x / along[0]).hypot(y / along[1]),
                Spread::Radial => 1.0,
                Spread::Conic => {
                    let angle = (y.atan2(x) - turn) / (2.0 * PI);
                    angle - angle.floor()
                }
            };
            step(part)
        };
        let color = |column: i64, row: i64| table[index(column, row)];
        let is_straight = gradient.spread == Spread::Axial && inverse.is_upright();
        let Area { columns, rows } = coverage.area();
        let by_parts = inverse.is_upright()
            && !columns.is_empty()
            && !rows.is_empty()
            && match gradient.spread {
                Spread::Axial => length > 0.0,
                Spread::Radial => along[0] != 0.0 && along[1] != 0.0,
                Spread::Conic => false,
            };
        let across: Vec<f64> = if by_parts {
            columns
                .clone()
                .map(|column| {
                    let x = inverse.center(column, rows.start)[0] / gradient.size[0] - gradient.start[0];
                    if gradient.spread == Spread::Axial { x * along[0] } else { x / along[0] }
                })
                .collect()
        } else {
            Vec::new()
        };
        let down = |row: i64| {
            let y = inverse.center(columns.start, row)[1] / gradient.size[1] - gradient.start[1];
            if gradient.spread == Spread::Axial { y * along[1] } else { y / along[1] }
        };
        let is_vertical = is_straight && along[0] == 0.0;
        let all_opaque = table.iter().all(|color| color[3] == 1.0);
        let precomputed: Option<Vec<Level>> = (!is_vertical && (columns.end - columns.start) * (rows.end - rows.start) >= 256)
            .then(|| table.iter().map(|&color| levels(times(color, 255.0))).collect());
        let shared: Vec<usize> = if is_straight && along[1] == 0.0 && !rows.is_empty() {
            columns.clone().map(|column| index(column, rows.start)).collect()
        } else {
            Vec::new()
        };
        let inv_length = if length > 0.0 { 1.0 / length } else { 0.0 };
        self.change_runs(&coverage, 2, |lut, row, first, value, out| {
            let base = (first - columns.start) as usize;
            if is_vertical {
                over_color(out, times(color(columns.start, row), value), None);
            } else if !shared.is_empty() {
                let row_ids = &shared[base..base + out.len()];
                over_table(out, value, &table, precomputed.as_deref(), all_opaque, Some(lut), |at| row_ids[at]);
            } else if by_parts {
                let down = down(row);
                let row_across = &across[base..base + out.len()];
                if gradient.spread == Spread::Axial {
                    over_table_axial(
                        out,
                        value,
                        &table,
                        precomputed.as_deref(),
                        all_opaque,
                        Some(lut),
                        row_across,
                        down,
                        inv_length,
                        step,
                    );
                } else {
                    let down_sq = down * down;
                    let safe_down = down.abs() < 1e100;
                    over_table(out, value, &table, precomputed.as_deref(), all_opaque, Some(lut), |at| {
                        let a = row_across[at];
                        let dist = if safe_down && a.abs() < 1e100 {
                            (a * a + down_sq).sqrt()
                        } else {
                            a.hypot(down)
                        };
                        step(dist)
                    });
                }
            } else {
                over_table(out, value, &table, precomputed.as_deref(), all_opaque, Some(lut), |at| {
                    index(first + at as i64, row)
                });
            }
        });
    }

    pub fn fill_path(&mut self, path: &[Element], color: [f32; 4], even_odd: bool, place: &Place, unit: f64) {
        if color[3] > 0.0 && unit > 0.0 && unit.is_finite() {
            let lines = polylines(path, unit);
            let polygons: Vec<Vec<Point>> =
                lines.iter().map(|line| line.points.iter().map(|&[x, y]| place.point(x, y)).collect()).collect();
            let coverage = fill(&polygons, even_odd, self.whole());
            self.fill(color, &coverage);
        }
    }

    pub fn stroke_path(
        &mut self,
        path: &[Element],
        color: [f32; 4],
        pen: &Pen,
        kept: Range<f64>,
        dash: &[f64],
        place: &Place,
        unit: f64,
    ) {
        if color[3] > 0.0 && pen.width > 0.0 && unit > 0.0 && unit.is_finite() {
            let mut lines = trimmed(polylines(path, unit), kept.start, kept.end);
            if !dash.is_empty() {
                lines = dashed(lines, dash, &polylines(&chorded(path), 1.0));
            }
            let coverage = fill(&placed(&outline(&lines, pen, unit), place), false, self.whole());
            self.fill(color, &coverage);
        }
    }
}

pub(crate) fn placed(polygons: &[Vec<Point>], place: &Place) -> Vec<Vec<Point>> {
    polygons.iter().map(|polygon| oriented(polygon.iter().map(|&[x, y]| place.point(x, y)).collect())).collect()
}

fn step(part: f64) -> usize {
    let at = most(0.0, least(1.0, part)) * (STEPS - 1) as f64;
    let whole = at as usize;
    whole + usize::from(at - whole as f64 >= 0.5)
}

fn ramp(colors: &[Color], places: Option<&[f64]>) -> Vec<Color> {
    let (Some(&first), Some(&last)) = (colors.first(), colors.last()) else { return Vec::new() };
    let even = || (0..colors.len()).map(|index| index as f64 / (colors.len() - 1).max(1) as f64).collect();
    let places = places.filter(|places| places.len() == colors.len()).map_or_else(even, <[f64]>::to_vec);
    let mut segment = 0;
    (0..STEPS)
        .map(|step| {
            let at = step as f64 / (STEPS - 1) as f64;
            while segment + 1 < places.len() && at >= places[segment + 1] {
                segment += 1;
            }
            let mut color = if at < places[0] { first } else { last };
            if at >= places[0] && segment + 1 < colors.len() {
                let span = places[segment + 1] - places[segment];
                let part = if span > 0.0 { (at - places[segment]) / span } else { 1.0 } as f32;
                color = crate::grid::mix(colors[segment], colors[segment + 1], part);
            }
            crate::ramp::premultiplied(color)
        })
        .collect()
}
