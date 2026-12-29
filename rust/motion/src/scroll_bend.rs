use crate::transforms::Matrix;
use crate::{Point, Rect, Size};
use std::f64::consts::FRAC_PI_2;
use std::sync::LazyLock;

const DEPTH: f64 = 25.;
const LEAD: f64 = 4.;
const STRIPS: usize = 8;
const PERSPECTIVE: f64 = 1. / 240.;
pub const BAND: f64 = DEPTH - LEAD;
pub const FADE: f64 = 6.;
pub const ALPHAS: [f32; 6] = [1., 0.96, 0.84, 0.64, 0.36, 0.];
pub const MASK_LOCATIONS: [f64; 6] = [0., 0.2, 0.4, 0.6, 0.8, 1.];
pub const MASK_START: Point = Point { x: 0., y: 1. - FADE / DEPTH };
pub const MASK_END: Point = Point { x: 0., y: 1. };

#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    pub bounds: Rect,
    pub position: Point,
    pub transform: Matrix,
    pub portal: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub viewport: Rect,
    pub clip: Rect,
    pub edge: Rect,
    pub edge_mask: Rect,
    pub strip_length: f64,
    pub strips: Vec<Strip>,
}

impl Layout {
    pub fn new(size: Size, depth: f64, lead: f64, strip_count: usize, perspective: f64) -> Self {
        let start = (size.height - depth + lead).max(0.);
        let full = Rect::new(0., 0., size.width, size.height);
        let edge = Rect::new(0., size.height - depth, size.width, depth);
        let mask = Rect::new(0., 0., edge.width(), edge.height());
        if strip_count == 0 {
            return Self {
                viewport: full,
                clip: Rect::new(0., 0., size.width, start),
                edge,
                edge_mask: mask,
                strip_length: 0.,
                strips: Vec::new(),
            };
        }
        let step = std::f64::consts::FRAC_PI_2 / strip_count as f64;
        let length = 2. * (step / 2.).sin() * depth;
        let strips = (0..strip_count)
            .map(|index| {
                let angle = index as f64 * step;
                let mut transform = Matrix::IDENTITY
                    .translated(0., angle.sin() * depth, (1. - angle.cos()) * depth)
                    .rotated(angle + step / 2., [1., 0., 0.]);
                transform.0[11] = perspective;
                Strip {
                    bounds: Rect::new(0., 0., size.width, length),
                    position: Point { x: size.width / 2., y: lead },
                    transform,
                    portal: full.offset(0., -start - index as f64 * length),
                }
            })
            .collect();
        Self {
            viewport: full,
            clip: Rect::new(0., 0., size.width, start),
            edge,
            edge_mask: mask,
            strip_length: length,
            strips,
        }
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self::new(Size::default(), DEPTH, LEAD, STRIPS, PERSPECTIVE)
    }
}

pub struct Profile {
    pub length: f64,
    pub points: Vec<(f64, f64)>,
}

static PROFILE: LazyLock<Profile> = LazyLock::new(|| {
    let step = FRAC_PI_2 / STRIPS as f64;
    let length = 2. * (step / 2.).sin() * DEPTH;
    let mut lens = Matrix::IDENTITY;
    lens.0[11] = PERSPECTIVE;
    let mut profile = Profile { length: 0., points: Vec::new() };
    for strip in 0..STRIPS {
        let angle = strip as f64 * step;
        let [a, _, _, _, _, d, _, q, _, _, _, _, _, y, _, r] = lens
            .translated(0., angle.sin() * DEPTH, (1. - angle.cos()) * DEPTH)
            .rotated(angle + step / 2., [1., 0., 0.])
            .0;
        let place = |at: f64| ((d * at + y) / (q * at + r), a / (q * at + r));
        profile.points.extend([place(0.), place(length)]);
        profile.length = (strip + 1) as f64 * length;
        if place(length).0 >= BAND {
            break;
        }
    }
    profile
});

pub fn profile() -> &'static Profile {
    &PROFILE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_swift_strip_geometry() {
        let layout = Layout::new(Size { width: 120., height: 100. }, DEPTH, LEAD, STRIPS, PERSPECTIVE);
        assert_eq!(layout.viewport, Rect::new(0., 0., 120., 100.));
        assert_eq!(layout.clip, Rect::new(0., 0., 120., 79.));
        assert_eq!(layout.edge, Rect::new(0., 75., 120., 25.));
        assert_eq!(layout.edge_mask, Rect::new(0., 0., 120., 25.));
        assert_eq!(layout.strips.len(), STRIPS);
        assert_eq!(layout.strips[0].position, Point { x: 60., y: 4. });
        assert_eq!(layout.strips[0].bounds.width(), 120.);
        assert_eq!(layout.strips[0].portal.origin.y, -79.);
        assert_eq!(layout.strips[1].portal.origin.y, -79. - layout.strip_length);
        assert_eq!(layout.strips[0].transform.0[11], PERSPECTIVE);
    }

    #[test]
    fn layout_with_no_strips_keeps_the_clip_and_empty_strip_list() {
        let layout = Layout::new(Size { width: 30., height: 10. }, DEPTH, LEAD, 0, PERSPECTIVE);
        assert_eq!(layout.clip, Rect::new(0., 0., 30., 0.));
        assert!(layout.strips.is_empty());
        assert_eq!(layout.strip_length, 0.);
    }

    #[test]
    fn the_strips_cover_the_band_without_gaps_and_shrink_towards_the_edge() {
        let Profile { length, points } = profile();
        assert_eq!(points[0], (0., 1.));
        assert!(points.last().unwrap().0 >= BAND);
        assert!(points[points.len() - 3].0 < BAND);
        assert!(points.windows(2).all(|pair| pair[1].0 >= pair[0].0 - 1e-9 && pair[1].1 <= pair[0].1 + 1e-9));
        assert!(points[1..points.len() - 1].chunks(2).all(|pair| (pair[0].0 - pair[1].0).abs() < 1e-9));
        assert!(*length > BAND && *length < DEPTH * FRAC_PI_2);
    }
}
