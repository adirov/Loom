use loom_glass::{Point, Rect, rect_ops};
use rect_ops::{intersects, union};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub frame: Rect,
    pub bounds: Rect,
    pub concealed: bool,
}

pub fn place(
    rect: Rect,
    origin: Point,
    bounds: Option<Rect>,
    spoiler: bool,
    revealed: bool,
) -> Placement {
    let frame = rect_ops::offset_by(rect, origin.x, origin.y);
    Placement {
        frame,
        bounds: bounds.map_or(frame, |previous| union(previous, frame)),
        concealed: spoiler && !revealed,
    }
}

pub fn concealed(frame: Rect, spoiler: Rect) -> bool {
    intersects(Rect::new(rect_ops::mid_x(frame), rect_ops::mid_y(frame), 1., 1.), spoiler)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    pub all: bool,
    pub partial: bool,
}

pub fn visibility(bounds: Rect, visible: Rect) -> Visibility {
    let padded = rect_ops::inset(bounds, -0.01, -0.01);
    let all = !rect_ops::is_null(padded)
        && !rect_ops::is_null(visible)
        && rect_ops::min_x(padded) >= rect_ops::min_x(visible)
        && rect_ops::min_y(padded) >= rect_ops::min_y(visible)
        && rect_ops::max_x(padded) <= rect_ops::max_x(visible)
        && rect_ops::max_y(padded) <= rect_ops::max_y(visible);
    Visibility {
        all,
        partial: !all && intersects(padded, visible),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_tracks_the_union_and_the_spoiler_state_without_rounding() {
        let start = Point { x: 1.25, y: -3.5 };
        for scale in [1., 1.5, 2.] {
            let item = Rect::new(4. / scale, 8. / scale, 12. / scale, 16. / scale);
            let first = place(item, start, None, true, false);
            let frame = Rect::new(
                1.25 + 4. / scale, -3.5 + 8. / scale, 12. / scale, 16. / scale,
            );
            assert_eq!(first.frame, frame);
            assert_eq!(first.bounds, frame);
            assert!(first.concealed);
            let next = place(
                Rect::new(-8., -16., 4., 4.), start, Some(first.bounds), false, false,
            );
            assert_eq!(next.frame, Rect::new(-6.75, -19.5, 4., 4.));
            assert_eq!(
                next.bounds,
                Rect::new(-6.75, -19.5, frame.max_x() + 6.75, frame.max_y() + 19.5)
            );
            let revealed = place(item, start, None, true, true);
            assert!(!revealed.concealed && !next.concealed);
            assert_eq!(revealed.bounds, frame);
        }
    }

    #[test]
    fn a_null_item_does_not_expand_the_playback_bounds() {
        let origin = Point::default();
        let frame = Rect::new(20., -18., 36., 24.);
        let first = place(rect_ops::NULL, origin, None, false, false);
        assert!(rect_ops::is_null(first.bounds));
        let next = place(frame, origin, Some(first.bounds), false, true);
        assert_eq!(next.bounds, frame);
        assert_eq!(place(rect_ops::NULL, origin, Some(frame), false, false).bounds, frame);
        assert_eq!(visibility(rect_ops::NULL, frame), Visibility::default());
        assert_eq!(visibility(frame, rect_ops::NULL), Visibility::default());
    }

    #[test]
    fn touching_edges_follow_the_host_rectangle_rules() {
        let frame = Rect::new(10., 0., 20., 20.);
        let touching = !cfg!(target_vendor = "apple");
        assert_eq!(intersects(frame, Rect::new(30., 0., 8., 20.)), touching);
        assert_eq!(concealed(frame, Rect::new(0., 0., 20., 20.)), touching);
        assert!(intersects(frame, Rect::new(29.99, 0., 8., 20.)));
        assert!(!intersects(frame, Rect::new(30.01, 0., 8., 20.)));
    }

    #[test]
    fn spoilers_cover_a_one_point_square_at_the_center() {
        let frame = Rect::new(10., 0., 20., 20.);
        for scale in [1., 1.5, 2.] {
            let step = 1. / scale;
            assert!(concealed(frame, Rect::new(20.75, 10.75, step, step)));
            assert!(!concealed(frame, Rect::new(20., 11. + step, step, step)));
            assert!(!concealed(frame, Rect::new(0., 0., 20. - step, 20.)));
            assert!(concealed(frame, Rect::new(15., 0., 20., 20.)));
        }
        assert!(!concealed(frame, rect_ops::NULL));
    }

    #[test]
    fn visibility_uses_the_transformed_group_and_checks_individual_frames_at_the_edge() {
        let left = Rect::new(4., 2., 12., 12.);
        let right = Rect::new(54., 2., 12., 12.);
        let group = union(left, right);
        let all = Visibility { all: true, partial: false };
        let partial = Visibility { all: false, partial: true };
        for scale in [1., 1.5, 2.] {
            let delta = 1. / scale;
            let bounds = group.offset(delta, 100.);
            let clip = Rect::new(0., 100., 30., 50.);
            assert_eq!(visibility(bounds, Rect::new(0., 0., 100., 50.)), Visibility::default());
            assert_eq!(visibility(bounds, Rect::new(0., 100., 100., 50.)), all);
            assert_eq!(visibility(bounds, clip), partial);
            assert!(intersects(left.offset(delta, 100.), clip));
            assert!(!intersects(right.offset(delta, 100.), clip));
            assert_eq!(visibility(bounds, bounds), partial);
            assert_eq!(visibility(bounds, bounds.inset(-0.02, -0.02)), all);
        }
    }
}
