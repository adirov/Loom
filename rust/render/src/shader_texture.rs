use crate::shader_fills::{Color, round_channel};
use std::{array::from_fn, sync::Arc};

pub const MAX_SIDE: usize = 2048;
pub const MAX_PIXELS: usize = 1 << 20;
pub const MAX_BYTES: usize = 32 << 20;

#[derive(Debug)]
enum Texels {
    Colors(Vec<[u8; 4]>),
    Numbers(Vec<f32>),
}

#[derive(Debug)]
struct Level {
    columns: usize,
    rows: usize,
    texels: Texels,
}

#[derive(Debug)]
pub struct Picture(Vec<Level>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wrap {
    Clamp,
    Repeat,
    Mirror,
    Zero,
}

#[derive(Clone, Debug)]
pub struct Texture {
    id: u32,
    picture: Arc<Picture>,
    wrap: Wrap,
    linear: bool,
}

pub type Inputs = [Option<Texture>; 2];

impl Wrap {
    pub fn new(code: u32) -> Option<Self> {
        [Self::Clamp, Self::Repeat, Self::Mirror, Self::Zero]
            .get(code as usize)
            .copied()
    }

    fn turn(self, v: f32) -> f32 {
        match self {
            Self::Clamp | Self::Zero => v.clamp(-1., 2.),
            Self::Repeat => v - v.floor(),
            Self::Mirror => v - 2. * (v / 2.).floor(),
        }
    }

    fn place(self, at: i32, side: i32) -> Option<usize> {
        let at = match self {
            Self::Clamp => at.clamp(0, side - 1),
            Self::Repeat => at.rem_euclid(side),
            Self::Mirror => {
                let at = at.rem_euclid(2 * side);
                at.min(2 * side - 1 - at)
            }
            Self::Zero => (0..side).contains(&at).then_some(at)?,
        };
        Some(at as usize)
    }
}

pub fn fits(columns: usize, rows: usize) -> bool {
    let sides = 1..=MAX_SIDE;
    sides.contains(&columns) && sides.contains(&rows) && columns * rows <= MAX_PIXELS
}

fn taps(from: usize, to: usize, goes_on: bool) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    (0..to)
        .map(|at| {
            if from <= to {
                let place = (at as f32 + 0.5) * step - 0.5;
                let place = if goes_on {
                    place
                } else {
                    place.clamp(0., (from - 1) as f32)
                };
                let first = (place as usize).min(from.saturating_sub(2));
                let right = place - first as f32;
                return (
                    first,
                    if from == 1 {
                        vec![1.]
                    } else {
                        vec![1. - right, right]
                    },
                );
            }
            let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
            let first = (start as usize).min(from - 1);
            let last = (end.ceil() as usize).clamp(first + 1, from);
            let covered: Vec<f32> = (first..last)
                .map(|i| (end.min((i + 1) as f32) - start.max(i as f32)).max(0.))
                .collect();
            let sum: f32 = covered.iter().sum();
            (first, covered.into_iter().map(|part| part / sum).collect())
        })
        .collect()
}

pub fn resized(cells: Vec<Color>, columns: usize, [wide, high]: [usize; 2], goes_on: bool) -> Vec<Color> {
    let rows = cells.len() / columns;
    if (columns, rows) == (wide, high) {
        return cells;
    }
    let across = taps(columns, wide, goes_on);
    let mut lines: Vec<Color> = Vec::with_capacity(wide * rows);
    for row in cells.chunks_exact(columns) {
        lines.extend(across.iter().map(|(first, weights)| -> Color {
            from_fn(|i| {
                weights
                    .iter()
                    .zip(&row[*first..])
                    .map(|(weight, cell)| weight * cell[i])
                    .sum()
            })
        }));
    }
    taps(rows, high, goes_on)
        .iter()
        .flat_map(|(first, weights)| {
            let lines = &lines[first * wide..];
            (0..wide).map(move |x| -> Color {
                from_fn(|i| {
                    weights
                        .iter()
                        .zip(lines[x..].iter().step_by(wide))
                        .map(|(weight, line)| weight * line[i])
                        .sum()
                })
            })
        })
        .collect()
}

impl Level {
    fn smaller(&self) -> Option<Self> {
        let Texels::Colors(colors) = &self.texels else {
            return None;
        };
        if self.columns.max(self.rows) == 1 {
            return None;
        }
        let [columns, rows] = [self.columns, self.rows].map(|side| (side / 2).max(1));
        let cells = colors.iter().map(|color| color.map(f32::from)).collect();
        let texels = Texels::Colors(
            resized(cells, self.columns, [columns, rows], false)
                .into_iter()
                .map(|cell| cell.map(round_channel))
                .collect(),
        );
        Some(Self {
            columns,
            rows,
            texels,
        })
    }
}

impl Picture {
    pub fn new(
        columns: usize,
        rows: usize,
        colors: &[u8],
        numbers: &[f32],
        is_reduced: bool,
    ) -> Option<Self> {
        if !fits(columns, rows) {
            return None;
        }
        let texels = match (colors.as_chunks::<4>(), numbers) {
            ((colors, []), []) if colors.len() == columns * rows => Texels::Colors(
                colors
                    .iter()
                    .map(|[b, g, r, a]| [*r, *g, *b, *a])
                    .collect(),
            ),
            (([], []), numbers) if numbers.len() == columns * rows => {
                Texels::Numbers(numbers.to_vec())
            }
            _ => return None,
        };
        let mut levels = vec![Level {
            columns,
            rows,
            texels,
        }];
        while is_reduced && let Some(next) = levels.last().and_then(Level::smaller) {
            levels.push(next);
        }
        Some(Self(levels))
    }

    pub fn bytes(&self) -> usize {
        self.0.iter().map(|level| level.columns * level.rows * 4).sum()
    }
}

impl Texture {
    pub fn new(id: u32, picture: Arc<Picture>, wrap: Wrap, linear: bool) -> Self {
        Self {
            id,
            picture,
            wrap,
            linear,
        }
    }

    pub fn wrap(&self) -> Wrap {
        self.wrap
    }

    pub fn sign(&self) -> [u32; 3] {
        [self.id, self.wrap as u32, u32::from(self.linear)]
    }

    pub fn is_reduced(&self) -> bool {
        self.picture.0.len() > 1
    }

    pub fn level(&self, across: [f32; 2], down: [f32; 2]) -> f32 {
        let sides = [
            self.picture.0[0].columns as f32,
            self.picture.0[0].rows as f32,
        ];
        let length = |step: [f32; 2]| -> f32 {
            from_fn::<f32, 2, _>(|axis| (step[axis] * sides[axis]).powi(2))
                .iter()
                .sum()
        };
        0.5 * length(across).max(length(down)).log2()
    }

    fn texel(&self, level: &Level, x: i32, y: i32) -> Color {
        let place = self
            .wrap
            .place(x, level.columns as i32)
            .zip(self.wrap.place(y, level.rows as i32))
            .map(|(x, y)| y * level.columns + x);
        match &level.texels {
            Texels::Colors(colors) => {
                place.map_or([0.; 4], |at| colors[at].map(|v| f32::from(v) / 255.))
            }
            Texels::Numbers(numbers) => [place.map_or(0., |at| numbers[at]), 0., 0., 1.],
        }
    }

    pub fn sample(&self, uv: [f32; 2], level: f32) -> Color {
        if !uv.iter().all(|v| v.is_finite()) {
            return [0.; 4];
        }
        let level = level.max(0.).min((self.picture.0.len() - 1) as f32);
        let (whole, part) = (level as usize, level.fract());
        let near = self.sample_level(uv, &self.picture.0[whole]);
        if part == 0. {
            return near;
        }
        let far = self.sample_level(uv, &self.picture.0[whole + 1]);
        from_fn(|i| near[i] + (far[i] - near[i]) * part)
    }

    fn sample_level(&self, uv: [f32; 2], level: &Level) -> Color {
        let sides = [level.columns as f32, level.rows as f32];
        let [x, y] = from_fn(|axis| self.wrap.turn(uv[axis]) * sides[axis]);
        if !self.linear {
            return self.texel(level, x.floor() as i32, y.floor() as i32);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (right, below) = (x - left, y - top);
        let row = |y: i32| -> Color {
            let (a, b) = (
                self.texel(level, left as i32, y),
                self.texel(level, left as i32 + 1, y),
            );
            from_fn(|i| a[i] + (b[i] - a[i]) * right)
        };
        let (a, b) = (row(top as i32), row(top as i32 + 1));
        from_fn(|i| a[i] + (b[i] - a[i]) * below)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(wrap: Wrap, linear: bool) -> Texture {
        Texture::new(
            0,
            Arc::new(Picture::new(4, 1, &[], &[1., 2., 3., 4.], false).unwrap()),
            wrap,
            linear,
        )
    }

    #[test]
    fn each_wrap_reads_its_own_texel_outside_the_picture() {
        for (wrap, expected) in [
            (Wrap::Clamp, [1., 1., 1., 4., 4., 4.]),
            (Wrap::Repeat, [4., 3., 1., 4., 1., 2.]),
            (Wrap::Mirror, [1., 2., 1., 4., 4., 3.]),
            (Wrap::Zero, [0., 0., 1., 4., 0., 0.]),
        ] {
            let shown = [-0.125, -0.375, 0.125, 0.875, 1.125, 1.375]
                .map(|x| numbers(wrap, false).sample([x, 0.5], 0.));
            assert_eq!(shown, expected.map(|v| [v, 0., 0., 1.]), "{wrap:?}");
        }
    }

    #[test]
    fn linear_reads_between_texels_and_over_the_edge() {
        for (wrap, x, expected) in [
            (Wrap::Clamp, 0.25, 1.5),
            (Wrap::Clamp, 0., 1.),
            (Wrap::Repeat, 0., 2.5),
            (Wrap::Repeat, 5., 2.5),
            (Wrap::Mirror, 1., 4.),
            (Wrap::Zero, 0., 0.5),
            (Wrap::Zero, 9., 0.),
        ] {
            assert_eq!(
                numbers(wrap, true).sample([x, 0.5], 0.)[0],
                expected,
                "{wrap:?} {x}"
            );
        }
        assert_eq!(
            numbers(Wrap::Repeat, true).sample([f32::NAN, 0.5], 0.),
            [0.; 4]
        );
        assert!(
            numbers(Wrap::Repeat, true).sample([f32::MAX, -f32::MAX], 0.)[0].is_finite()
        );
    }

    #[test]
    fn colors_come_as_blue_green_red_alpha() {
        let picture = Arc::new(Picture::new(1, 1, &[51, 102, 255, 255], &[], false).unwrap());
        assert_eq!(
            Texture::new(0, picture, Wrap::Clamp, true).sample([0.5; 2], 0.),
            [1., 0.4, 0.2, 1.]
        );
    }

    #[test]
    fn a_reduced_picture_blends_between_its_halves() {
        let colors: Vec<u8> = (0..16)
            .flat_map(|at| {
                if (at % 4 + at / 4) % 2 == 0 {
                    [255; 4]
                } else {
                    [0; 4]
                }
            })
            .collect();
        let texture = |is_reduced: bool| {
            Texture::new(
                0,
                Arc::new(Picture::new(4, 4, &colors, &[], is_reduced).unwrap()),
                Wrap::Zero,
                true,
            )
        };
        let red = |texture: &Texture, at: f32, level: f32| texture.sample([at; 2], level)[0];
        let reduced = texture(true);
        assert_eq!(
            (
                reduced.picture.0.len(),
                reduced.picture.bytes(),
                texture(false).picture.bytes()
            ),
            (3, 84, 64)
        );
        for (level, expected) in [
            (0., 1.),
            (1., 0.28235),
            (9., 0.19608),
            (-1., 1.),
            (f32::NAN, 1.),
        ] {
            assert!((red(&reduced, 0.125, level) - expected).abs() < 0.0001, "{level}");
        }
        let half = red(&reduced, 0.375, 0.5);
        assert!((half - (1. + 128. / 255.) / 2.).abs() < 0.001, "{half}");
        assert_eq!(red(&texture(false), 0.125, 2.), 1.);
        assert_eq!(
            [0.25, 0.5, 1.].map(|step| reduced.level([step, 0.], [0., 0.1])),
            [0., 1., 2.]
        );
    }
}
