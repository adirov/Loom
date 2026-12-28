use crate::{
    Frame,
    list::Error,
    page_text::{BlockPart, TextBackground},
};

pub const LINE_WIDTH: f64 = 2.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub rect: Frame,
    pub radius: f64,
    pub kind: u64,
}

pub fn radius(height: f64) -> f64 {
    if height.is_finite() && height > 0. { height * 0.25 } else { 0. }
}

pub fn band(baseline: f64, height: f64, descent: f64) -> (f64, f64) {
    (baseline - height + height * 0.12, height + descent.ceil())
}

type Pair = (f64, f64);
fn mid_y(r: Frame) -> f64 {
    r.y + r.height * 0.5
}
pub fn groups(rects: &[Frame], min_width: f64) -> Vec<Mark> {
    let mut sorted = rects
        .iter()
        .copied()
        .filter_map(|mut r| {
            if r.height <= 0.
                || ![r.x, r.y, r.x + r.width, r.y + r.height]
                    .into_iter()
                    .all(f64::is_finite)
            {
                return None;
            }
            r.width = r.width.max(min_width);
            Some(Mark {
                rect: r,
                kind: 1,
                ..Mark::default()
            })
        })
        .collect::<Vec<_>>();
    sorted.sort_by(|a, b| mid_y(a.rect).total_cmp(&mid_y(b.rect)));
    for i in 1..sorted.len() {
        let (previous, next) = sorted.split_at_mut(i);
        let a = &mut previous[i - 1].rect;
        let r = &mut next[0].rect;
        let end = a.y + a.height;
        if r.y - end <= a.height.min(r.height) * 0.5
            && r.x < a.x + a.width
            && r.x + r.width > a.x
            && mid_y(*r) > mid_y(*a)
        {
            let middle = ((end + r.y) / 2.).max(mid_y(*a)).min(mid_y(*r));
            a.height = middle - a.y;
            r.height = (r.y + r.height) - middle;
            r.y = middle;
            next[0].kind = 0;
        }
    }
    sorted
}
fn at(p: Pair) -> Mark {
    Mark {
        rect: Frame {
            x: p.0,
            y: p.1,
            ..Frame::default()
        },
        ..Mark::default()
    }
}
fn cross(a: Pair, b: Pair, c: Pair) -> f64 {
    (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
}
pub fn outline(rects: &[Frame]) -> Vec<Mark> {
    let distinct = |a: Pair, b: Pair| (a.0 - b.0).abs() > 0.001 || (a.1 - b.1).abs() > 0.001;
    let mut pts = Vec::with_capacity(rects.len() * 4);
    for p in rects
        .iter()
        .flat_map(|r| [(r.x + r.width, r.y), (r.x + r.width, r.y + r.height)])
        .chain(
            rects
                .iter()
                .rev()
                .flat_map(|r| [(r.x, r.y + r.height), (r.x, r.y)]),
        )
    {
        if pts.last().is_none_or(|&last| distinct(last, p)) {
            pts.push(p);
        }
    }
    if pts.len() > 1 && !distinct(pts[0], pts[pts.len() - 1]) {
        pts.pop();
    }
    let mut changed = true;
    while changed && pts.len() > 3 {
        changed = false;
        let n = pts.len();
        let mut kept = 0;
        for i in 0..n {
            let a = pts[if kept == 0 { n - 1 } else { kept - 1 }];
            let c = pts[if i + 1 == n { 0 } else { i + 1 }];
            if n - i + kept > 3 && cross(a, pts[i], c).abs() <= 0.0001 {
                changed = true;
            } else {
                pts[kept] = pts[i];
                kept += 1;
            }
        }
        pts.truncate(kept);
    }
    pts.into_iter().map(at).collect()
}
pub fn segments(input: &[Frame], outer: f64, inner: f64) -> Vec<Mark> {
    let n = input.len();
    if n < 3 {
        return Vec::new();
    }
    let point = |i: usize| (input[i].x, input[i].y);
    let distance = |a: Pair, b: Pair| (a.0 - b.0).hypot(a.1 - b.1);
    let mut result = Vec::with_capacity(n + 2);
    let first = point(0);
    let last = point(n - 1);
    result.push(at(((first.0 + last.0) / 2., (first.1 + last.1) / 2.)));
    for i in 0..n {
        let (a, b, c) = (point((i + n - 1) % n), point(i), point((i + 1) % n));
        let radius = if cross(a, b, c) > 0. { outer } else { inner }
            .min(distance(a, b) / 2.)
            .min(distance(b, c) / 2.);
        result.push(Mark {
            rect: Frame {
                x: b.0,
                y: b.1,
                width: c.0,
                height: c.1,
            },
            radius,
            kind: if radius > 0.01 { 2 } else { 1 },
        });
    }
    result.push(Mark {
        kind: 3,
        ..Mark::default()
    });
    result
}

pub enum Step {
    Move([f64; 2]),
    Line([f64; 2]),
    Curve([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

/// The outline through the corners, each with its radius.
pub fn contour(corners: &[TextBackground], mut step: impl FnMut(Step)) {
    const ARC: f64 = 0.5522847498;
    let point = |i: usize| [corners[i].frame.x, corners[i].frame.y];
    let toward = |from: [f64; 2], to: [f64; 2], by: f64| {
        let (x, y) = (to[0] - from[0], to[1] - from[1]);
        let length = x.hypot(y).max(1e-6);
        [from[0] + x / length * by, from[1] + y / length * by]
    };
    let n = corners.len();
    if n < 3 {
        return;
    }
    let (first, last) = (point(0), point(n - 1));
    step(Step::Move([(first[0] + last[0]) / 2., (first[1] + last[1]) / 2.]));
    for i in 0..n {
        let (before, at, next) = (point((i + n - 1) % n), point(i), point((i + 1) % n));
        let radius = f64::from(corners[i].radius);
        if radius <= 0.01 {
            step(Step::Line(at));
            continue;
        }
        let handle = radius * (1. - ARC);
        step(Step::Line(toward(at, before, radius)));
        step(Step::Curve(toward(at, before, handle), toward(at, next, handle), toward(at, next, radius)));
    }
    step(Step::Close);
}

/// The band behind marked lines, as corners in the order of their outlines.
pub fn corners(lines: &[Frame], color: u32, mut add: impl FnMut(TextBackground) -> Result<(), Error>) -> Result<(), Error> {
    let Some(height) = lines.iter().map(|line| line.height).reduce(f64::min) else { return Ok(()) };
    let radius = radius(height);
    let marks = groups(lines, LINE_WIDTH);
    let mut start = 0;
    while start < marks.len() {
        let end = marks[start + 1..].iter().position(|mark| mark.kind == 1).map_or(marks.len(), |next| start + 1 + next);
        let rects: Vec<Frame> = marks[start..end].iter().map(|mark| mark.rect).collect();
        let points: Vec<Frame> = outline(&rects).iter().map(|mark| mark.rect).collect();
        let path = segments(&points, radius, radius);
        let shown = path.iter().filter(|mark| matches!(mark.kind, 1 | 2)).count();
        for (i, mark) in path.iter().filter(|mark| matches!(mark.kind, 1 | 2)).enumerate() {
            add(TextBackground {
                frame: Frame { width: 0., height: 0., ..mark.rect },
                radius: mark.radius as f32,
                color,
                covers_text: false,
                block: Some(BlockPart::Corner { closes: i + 1 == shown, group: u32::MAX }),
            })?;
        }
        start = end;
    }
    Ok(())
}

#[cfg(test)]
mod mark_tests {
    use super::*;
    #[test]
    fn adjoining_lines_form_a_single_rounded_rectangle() {
        let r = Frame {
            x: 3.,
            y: 7.,
            width: 10.,
            height: 20.,
        };
        let rects = [
            Frame { y: 28., ..r },
            r,
            Frame {
                x: f64::INFINITY,
                ..r
            },
        ];
        let grouped = groups(&rects, 2.);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].kind, 1);
        assert_eq!(grouped[1].kind, 0);
        assert_eq!(grouped[1].rect.y, 27.5);
        let points = outline(&[grouped[0].rect, grouped[1].rect]);
        assert_eq!(points.len(), 4);
        let path = segments(&points.iter().map(|p| p.rect).collect::<Vec<_>>(), 8., 3.);
        assert_eq!(path.len(), 6);
        assert_eq!(path[1].radius, 5.);
        assert_eq!(path[5].kind, 3);
    }

    #[test]
    fn two_lines_that_touch_have_one_outline_with_the_corners_of_both() {
        let line = |x, y, width| Frame { x, y, width, height: 16. };
        let mut corners = Vec::new();
        super::corners(&[line(40., 0., 60.), line(0., 16., 70.)], 7, |corner| {
            corners.push(corner);
            Ok(())
        })
        .unwrap();
        let at: Vec<_> = corners.iter().map(|c| [c.frame.x, c.frame.y]).collect();
        assert_eq!(at, [[100., 0.], [100., 16.], [70., 16.], [70., 32.], [0., 32.], [0., 16.], [40., 16.], [40., 0.]]);
        assert!(corners.iter().all(|c| c.radius == 4. && c.color == 7));
        let closes = |c: &TextBackground| matches!(c.block, Some(BlockPart::Corner { closes: true, .. }));
        assert_eq!(corners.iter().position(closes), Some(7));
        let (mut lines, mut bends) = (0, 0);
        contour(&corners, |step| match step {
            Step::Line(_) => lines += 1,
            Step::Curve(..) => bends += 1,
            Step::Move(p) => assert_eq!(p, [70., 0.]),
            Step::Close => {}
        });
        assert_eq!([lines, bends], [8, 8]);
    }

    #[test]
    fn lines_apart_have_an_outline_each() {
        let line = |y| Frame { x: 0., y, width: 30., height: 10. };
        let mut ends = 0;
        super::corners(&[line(0.), line(40.)], 1, |corner| {
            ends += u32::from(matches!(corner.block, Some(BlockPart::Corner { closes: true, .. })));
            Ok(())
        })
        .unwrap();
        assert_eq!(ends, 2);
    }
}
