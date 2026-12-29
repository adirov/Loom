use loom_vectors::geometry::{Point, Rect};
use loom_vectors::keyframe_mask::{MAX_VERTICES, Planar, mask_frames_with, pad_with};

fn near(a: Planar, b: [f64; 9]) {
    let a = [a.m11, a.m12, a.m14, a.m21, a.m22, a.m24, a.m41, a.m42, a.m44];
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9), "{a:?} {b:?}");
}

fn pad<const COUNT: usize>(points: &[Point], origin: Point) -> [Point; COUNT] {
    let mut out = [[0.0; 2]; COUNT];
    pad_with(COUNT, |place| points.get(place).copied(), origin, |place, point| out[place] = point);
    out
}

#[test]
fn an_unmoved_mask_is_cut_and_a_flat_one_is_empty() {
    let bounds = Rect { x: 0.0, y: 0.0, width: 100.0, height: 50.0 };
    let mask = Rect { x: 10.0, y: 5.0, width: 40.0, height: 20.0 };
    let (points, count) = Planar::IDENTITY.polygon_points(&mask, &bounds, [50.0, 25.0]);
    assert_eq!(count, 4);
    for corner in [[10.0, 5.0], [50.0, 5.0], [50.0, 25.0], [10.0, 25.0]] {
        assert!(
            points[..count].iter().any(|point| (0..2).all(|axis| (point[axis] - corner[axis]).abs() < 1e-3)),
            "{:?}",
            &points[..count]
        );
    }
    let flat = Planar { m11: 0.0, ..Planar::IDENTITY };
    assert_eq!(flat.polygon_points(&mask, &bounds, [50.0, 25.0]).1, 0);
}

#[test]
fn missing_vertices_repeat_the_last_one() {
    assert_eq!(pad::<MAX_VERTICES>(&[], [10.0, 20.0]), [[0.0; 2]; MAX_VERTICES]);
    let points = [[15.0, 25.0], [30.0, 40.0]];
    assert_eq!(pad::<4>(&points, [10.0, 20.0]), [[5.0, 5.0], [20.0, 20.0], [20.0, 20.0], [20.0, 20.0]]);
    assert_eq!(pad::<1>(&points, [10.0, 20.0]), [[5.0, 5.0]]);
}

#[test]
fn a_matrix_turns_around_a_pivot() {
    let pivot = [10.0, 20.0];
    near(Planar::IDENTITY.conjugated(pivot, [2.0, 4.0]), [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    let moved = Planar { m41: 5.0, m42: 3.0, ..Planar::IDENTITY };
    near(moved.conjugated(pivot, [2.0, 4.0]), [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 12.0, 1.0]);
    let doubled = Planar { m11: 2.0, m22: 2.0, ..Planar::IDENTITY };
    near(doubled.conjugated(pivot, [0.0, 0.0]), [2.0, 0.0, 0.0, 0.0, 2.0, 0.0, -10.0, -20.0, 1.0]);
    let leaning =
        Planar { m11: 1.5, m12: 0.25, m14: 0.002, m21: -0.5, m22: 2.0, m24: -0.004, m41: 8.0, m42: -12.0, m44: 1.25 };
    let turned = [1.49, -0.495, -0.001, 0.24, 2.005, -0.001, -17.2, -39.275, 1.255];
    near(leaning.conjugated([10.0, -5.0], [-2.0, 4.0]), turned);
}

#[test]
fn batched_frames_match_single_frame_polygon() {
    let bounds = Rect { x: 4.0, y: 8.0, width: 100.0, height: 60.0 };
    let anchor = [54.0, 38.0];
    let origin = [bounds.x, bounds.y];
    let tilted =
        Planar { m11: 0.8, m12: 0.1, m14: 0.001, m21: -0.2, m22: 0.7, m24: -0.0014, m41: 12.0, m42: -6.0, m44: 1.0 };
    let singular = Planar { m11: 0.0, ..Planar::IDENTITY };
    let rects = [
        Rect { x: 10.0, y: 12.0, width: 40.0, height: 24.0 },
        Rect { x: -1000.0, y: 30.0, width: 2000.0, height: 1000.0 },
        Rect { x: 500.0, y: 500.0, width: 20.0, height: 20.0 },
    ];
    let matrices = [Planar::IDENTITY, tilted, singular];
    let mut batch = [[0.0; 2]; MAX_VERTICES * 3];
    assert!(mask_frames_with(&rects, &bounds, anchor, &matrices, origin, batch.len(), |i, p| batch[i] = p));
    for (index, (rect, matrix)) in rects.iter().zip(&matrices).enumerate() {
        let (points, count) = matrix.polygon_points(rect, &bounds, anchor);
        let expected = pad::<MAX_VERTICES>(&points[..count], origin);
        assert_eq!(&batch[index * MAX_VERTICES..(index + 1) * MAX_VERTICES], &expected);
    }
    let mut shared = [[0.0; 2]; MAX_VERTICES * 3];
    assert!(mask_frames_with(&rects, &bounds, anchor, &[tilted], origin, shared.len(), |i, p| shared[i] = p));
    for (index, rect) in rects.iter().enumerate() {
        let (points, count) = tilted.polygon_points(rect, &bounds, anchor);
        assert_eq!(
            &shared[index * MAX_VERTICES..(index + 1) * MAX_VERTICES],
            &pad::<MAX_VERTICES>(&points[..count], origin)
        );
    }
    assert!(mask_frames_with(&[], &bounds, anchor, &[], origin, 0, |_, _| {}));
    assert!(!mask_frames_with(&rects, &bounds, anchor, &[], origin, batch.len(), |_, _| {}));
    assert!(!mask_frames_with(&rects, &bounds, anchor, &matrices, origin, MAX_VERTICES, |_, _| {}));
}
