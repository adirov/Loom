use crate::{
    Frame, TableRange,
    geometry::Affine,
    list::{BoxShape, Command, DisplayList, Error, Path, PathStyle, Picture},
    page_images::ImageAsset,
    page_text::TextOutput,
};
use loom_runtime::controls::Point;
use std::{
    f64::consts::{FRAC_PI_4, TAU},
    sync::LazyLock,
};

const MOVE: u8 = 0;
const LINE: u8 = 1;
const CUBIC: u8 = 3;
const CLOSE: u8 = 4;
pub const PAINT: u8 = 5;
const LINE_WIDTH: f64 = 1.5;
const ROUND: f64 = 0.5522847498;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchIcon {
    Magnifier,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconMark {
    pub icon: SearchIcon,
    pub frame: Frame,
    pub color: u32,
}

#[derive(Default)]
struct Outline {
    verbs: Vec<u8>,
    points: Vec<f64>,
    parts: Vec<(TableRange, TableRange)>,
}

impl Outline {
    fn part(&mut self, draw: impl FnOnce(&mut Self)) {
        let (verbs, points) = (self.verbs.len(), self.points.len());
        draw(self);
        let range = |start: usize, end: usize| TableRange {
            start: start as u32,
            count: (end - start) as u32,
        };
        self.parts.push((
            range(verbs, self.verbs.len()),
            range(points, self.points.len()),
        ));
    }

    fn put<const COUNT: usize>(&mut self, verb: u8, points: [[f64; 2]; COUNT]) {
        self.verbs.push(verb);
        self.points.extend(points.as_flattened());
    }

    fn magnifier() -> Self {
        let mut outline = Self::default();
        let (center, radius) = (8.5, 4.5);
        outline.part(|o| {
            let k = 4. / 3. * (FRAC_PI_4 / 4.).tan() * radius;
            o.put(MOVE, [[center + radius, center]]);
            for i in 0..(TAU / FRAC_PI_4) as usize {
                let a = i as f64 * FRAC_PI_4;
                let b = a + FRAC_PI_4;
                let [from, to] = [a, b].map(|v| [center + v.cos() * radius, center + v.sin() * radius]);
                o.put(
                    CUBIC,
                    [
                        [from[0] - a.sin() * k, from[1] + a.cos() * k],
                        [to[0] + b.sin() * k, to[1] - b.cos() * k],
                        to,
                    ],
                );
            }
        });
        outline.part(|o| {
            o.put(MOVE, [[11.5, 11.5]]);
            o.put(LINE, [[15.5, 15.5]]);
        });
        outline
    }

    fn clear() -> Self {
        let mut outline = Self::default();
        let (c, r, k) = (8., 7., 7. * ROUND);
        outline.part(|o| {
            o.put(MOVE, [[c + r, c]]);
            o.put(CUBIC, [[c + r, c + k], [c + k, c + r], [c, c + r]]);
            o.put(CUBIC, [[c - k, c + r], [c - r, c + k], [c - r, c]]);
            o.put(CUBIC, [[c - r, c - k], [c - k, c - r], [c, c - r]]);
            o.put(CUBIC, [[c + k, c - r], [c + r, c - k], [c + r, c]]);
            o.put(CLOSE, []);
            let half = LINE_WIDTH / 2.;
            let bend = half * ROUND;
            for (i, [dx, dy]) in [[-2.5, -2.5], [2.5, -2.5], [2.5, 2.5], [-2.5, 2.5_f64]]
                .into_iter()
                .enumerate()
            {
                let length = dx.hypot(dy);
                let (ux, uy) = (dx / length, dy / length);
                let at = |along: f64, across: f64| {
                    [
                        c + ux * along - uy * across,
                        c + uy * along + ux * across,
                    ]
                };
                o.put(if i == 0 { MOVE } else { LINE }, [at(half, -half)]);
                o.put(LINE, [at(length, -half)]);
                o.put(
                    CUBIC,
                    [
                        at(length + bend, -half),
                        at(length + half, -bend),
                        at(length + half, 0.),
                    ],
                );
                o.put(
                    CUBIC,
                    [
                        at(length + half, bend),
                        at(length + bend, half),
                        at(length, half),
                    ],
                );
            }
            o.put(CLOSE, []);
        });
        outline
    }
}

impl SearchIcon {
    pub const fn side(self) -> f64 {
        match self {
            Self::Magnifier => 20.,
            Self::Clear => 16.,
        }
    }

    pub fn size(self, picture: Option<&ImageAsset>) -> Point {
        picture.map_or(
            Point {
                x: self.side(),
                y: self.side(),
            },
            |asset| Point {
                x: asset.size.width,
                y: asset.size.height,
            },
        )
    }

    pub fn place(
        self,
        picture: Option<&ImageAsset>,
        frame: Frame,
        color: u32,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        let Some(asset) = picture else {
            return output.icon(IconMark {
                icon: self,
                frame,
                color,
            });
        };
        output.attachment(Picture {
            handle: asset.handle,
            time: asset.time,
            shape: BoxShape {
                frame,
                ..Default::default()
            },
            image: frame,
            tint: asset.tint,
            opacity: 1.,
            grows: asset.grows,
        })
    }

    pub fn step(self, index: usize) -> Option<(u8, [f64; 6])> {
        let outline = self.outline();
        let mut left = index;
        for (verbs, points) in &outline.parts {
            let mut at = points.start as usize;
            for &verb in &outline.verbs[verbs.start as usize..][..verbs.count as usize] {
                let count = match verb {
                    MOVE | LINE => 2,
                    CUBIC => 6,
                    _ => 0,
                };
                if left == 0 {
                    let mut step = [0.; 6];
                    step[6 - count..].copy_from_slice(&outline.points[at..at + count]);
                    return Some((verb, step));
                }
                left -= 1;
                at += count;
            }
            if left == 0 {
                return Some((PAINT, [0.; 6]));
            }
            left -= 1;
        }
        None
    }

    fn outline(self) -> &'static Outline {
        static MAGNIFIER: LazyLock<Outline> = LazyLock::new(Outline::magnifier);
        static CLEAR: LazyLock<Outline> = LazyLock::new(Outline::clear);
        match self {
            Self::Magnifier => &MAGNIFIER,
            Self::Clear => &CLEAR,
        }
    }
}

impl IconMark {
    pub fn valid(self) -> bool {
        crate::list::frame_ok(self.frame)
    }

    pub fn draw<R>(self, outer: Affine, paint: impl FnOnce(DisplayList<'_>) -> R) -> R {
        let outline = self.icon.outline();
        let fit = self.frame.width / self.icon.side();
        let place = Affine {
            a: fit,
            d: fit,
            tx: self.frame.x,
            ty: self.frame.y,
            ..Affine::IDENTITY
        }
        .then(outer);
        let points = outline.points.chunks_exact(2);
        let placed: Vec<_> = points
            .map(|point| place.apply(point[0], point[1]))
            .flat_map(|(x, y)| [x as f32, y as f32])
            .collect();
        let style = match self.icon {
            SearchIcon::Magnifier => PathStyle::Stroke {
                width: (LINE_WIDTH * place.magnitude()) as f32,
                miter: 4.,
                cap: 1,
                join: 1,
                dash: TableRange { start: 0, count: 0 },
            },
            SearchIcon::Clear => PathStyle::Fill { even_odd: true },
        };
        let path = |&(verbs, coordinates): &(TableRange, TableRange)| Path {
            verbs,
            coordinates,
            transform: Affine::IDENTITY,
            style,
            color: self.color,
            gradient: None,
        };
        let paths: Vec<_> = outline.parts.iter().map(path).collect();
        paint(DisplayList {
            commands: &[Command::Path(0), Command::Path(1)][..paths.len()],
            paths: &paths,
            verbs: &outline.verbs,
            coordinates: &placed,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(icon: SearchIcon, frame: Frame) -> ([f64; 4], Vec<Path>) {
        let mark = IconMark {
            icon,
            frame,
            color: 0x112233ff,
        };
        mark.draw(Affine::IDENTITY, |list| {
            list.validate().unwrap();
            assert_eq!(list.commands.len(), list.paths.len());
            let mut edges = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for path in list.paths {
                let points = path.coordinates.slice(list.coordinates).unwrap();
                for point in points.chunks_exact(2) {
                    let (x, y) = path.transform.apply(point[0].into(), point[1].into());
                    edges = [
                        edges[0].min(x),
                        edges[1].min(y),
                        edges[2].max(x),
                        edges[3].max(y),
                    ];
                }
            }
            (edges, list.paths.to_vec())
        })
    }

    fn near(left: [f64; 4], right: [f64; 4]) {
        for (a, b) in left.into_iter().zip(right) {
            assert!((a - b).abs() < 1e-5, "{left:?} {right:?}");
        }
    }

    #[test]
    fn icons_fill_their_frame_like_the_swift_shapes() {
        let frame = Frame {
            x: 100.,
            y: 50.,
            width: 13.,
            height: 13.,
        };
        let fit = 13. / 16.;
        let (edges, paths) = bounds(SearchIcon::Clear, frame);
        near(
            edges,
            [
                100. + fit,
                50. + fit,
                100. + 15. * fit,
                50. + 15. * fit,
            ],
        );
        assert_eq!(paths.len(), 1);
        assert!(matches!(
            paths[0].style,
            PathStyle::Fill { even_odd: true }
        ));

        let frame = Frame {
            width: 40.,
            height: 40.,
            ..frame
        };
        let (edges, paths) = bounds(SearchIcon::Magnifier, frame);
        near(edges, [108., 58., 131., 81.]);
        assert_eq!(paths.len(), 2);
        for path in paths {
            assert_eq!(path.color, 0x112233ff);
            assert!(matches!(
                path.style,
                PathStyle::Stroke { width: 3., cap: 1, join: 1, .. }
            ));
        }
    }

    #[test]
    fn steps_walk_every_part_and_end_each_with_its_paint() {
        let walk = |icon: SearchIcon| (0..).map_while(|index| icon.step(index)).collect::<Vec<_>>();
        let (magnifier, clear) = (walk(SearchIcon::Magnifier), walk(SearchIcon::Clear));
        let verbs = |steps: &[(u8, [f64; 6])]| steps.iter().map(|step| step.0).collect::<Vec<_>>();
        assert_eq!(verbs(&magnifier), [vec![MOVE], vec![CUBIC; 8], vec![PAINT, MOVE, LINE, PAINT]].concat());
        assert_eq!(magnifier[0].1, [0., 0., 0., 0., 13., 8.5]);
        assert_eq!((magnifier[10].1, magnifier[11].1), ([0., 0., 0., 0., 11.5, 11.5], [0., 0., 0., 0., 15.5, 15.5]));
        let arm = [MOVE, LINE, CUBIC, CUBIC];
        let arms = [arm, [LINE, LINE, CUBIC, CUBIC], [LINE, LINE, CUBIC, CUBIC], [LINE, LINE, CUBIC, CUBIC]].concat();
        assert_eq!(verbs(&clear), [vec![MOVE], vec![CUBIC; 4], vec![CLOSE], arms, vec![CLOSE, PAINT]].concat());
        assert_eq!((clear[0].1, &clear[4].1[4..]), ([0., 0., 0., 0., 15., 8.], &[15., 8.][..]));
        assert_eq!(clear[1].1, [15., 8. + 7. * ROUND, 8. + 7. * ROUND, 15., 8., 15.]);
        assert_eq!(SearchIcon::Clear.step(clear.len()), None);
    }

    #[test]
    fn points_are_rounded_once_after_they_are_placed() {
        for step in 0..32 {
            let frame = Frame {
                x: step as f64 * 3.7,
                y: step as f64 * 0.9,
                width: 13.,
                height: 13.,
            };
            let mark = IconMark {
                icon: SearchIcon::Magnifier,
                frame,
                color: 0x112233ff,
            };
            mark.draw(Affine::IDENTITY, |list| {
                let circle = list.paths[0].coordinates.slice(list.coordinates).unwrap();
                let ends = circle[2..].chunks_exact(6).map(|cubic| [cubic[4], cubic[5]]);
                assert_eq!(ends.len(), 8);
                for (i, end) in ends.enumerate() {
                    let angle = i as f64 * FRAC_PI_4 + FRAC_PI_4;
                    let place = |turn: f64, at: f64| ((8.5 + turn * 4.5) * (13. / 20.) + at) as f32;
                    assert_eq!(end, [place(angle.cos(), frame.x), place(angle.sin(), frame.y)]);
                }
            });
        }
    }
}
