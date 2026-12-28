use loom_vectors::geometry::Rect;
use loom_vectors::text_path::{
    Cluster, Glyph, Pen, RoundedPath, TextBox, TextPath, animation_steps, layouts, wrapped_start,
};
use std::f64::consts::PI;

const BOX: Rect = Rect { x: 0.0, y: 0.0, width: 100.0, height: 60.0 };

#[test]
fn letters_get_their_rank_their_copies_and_their_place() {
    let pen = |line, location, x, advance, line_start| Pen { line, location, x, advance, line_start };
    let pens = [pen(1, 0, 0.0, 10.0, 40.0), pen(0, 1, 12.0, 8.0, 0.0), pen(0, 0, 0.0, 10.0, 0.0)];
    let glyph = |line, location, [x, y, width, height]: [f64; 4], origin| {
        let frame = Rect { x, y, width, height };
        Glyph { line, location, frame, origin }
    };
    let glyphs = [
        glyph(0, 1, [20.0, 10.0, 8.0, 10.0], [2.0, 3.0]),
        glyph(0, 0, [0.0, 10.0, 0.0, 10.0], [2.0, 3.0]),
        glyph(0, 9, [5.0, 10.0, 6.0, 10.0], [2.0, 3.0]),
        glyph(1, 0, [10.0, 30.0, 10.0, 20.0], [4.0, 20.0]),
    ];
    let text = TextBox { lines: 2, height: 40.0, origin: [10.0, 5.0], is_centered: true };
    let found = layouts(&text, &pens, &glyphs, 2, 4.0);
    assert_eq!(
        found.iter().map(|layout| (layout.glyph, layout.copy)).collect::<Vec<_>>(),
        [(0, 0), (3, 0), (0, 1), (3, 1)]
    );
    assert_eq!((found[0].center, found[0].anchor, found[0].distance), ([28.0, 15.0], [1.0, 0.5], 22.0));
    assert_eq!((found[1].center, found[1].distance), ([19.0, 35.0], 55.0));
    let text = TextBox { is_centered: false, ..text };
    let heights = layouts(&text, &pens, &glyphs, 1, 0.0).iter().map(|layout| layout.center[1]).collect::<Vec<_>>();
    assert_eq!(heights, [8.0, 25.0]);
    assert!(layouts(&TextBox { lines: 0, ..text }, &pens, &glyphs, 0, 0.0).is_empty());
}

#[test]
fn wrapped_locations_keep_visual_rank_and_match_the_full_key() {
    let text = TextBox { lines: 2, height: 40.0, origin: [0.0; 2], is_centered: false };
    let pen = |location, x| Pen { line: 1, location, x, advance: 2.0, line_start: 0.0 };
    let pens = [pen(9, 4.0), pen(7, 4.0), pen(8, 1.0)];
    let glyph = |line, location| Glyph { line, location, frame: BOX, origin: [0.0; 2] };
    let glyphs = [glyph(1, 9), glyph(1, 1), glyph(0, 8), glyph(1, 7), glyph(1, 8)];
    let found = layouts(&text, &pens, &glyphs, 1, 2.0);
    assert_eq!(found.iter().map(|p| (p.glyph, p.distance)).collect::<Vec<_>>(), [(0, 10.0), (3, 8.0), (4, 3.0)]);
}

#[test]
fn zero_tracking_preserves_the_sign_of_zero() {
    let text = TextBox { lines: 1, height: 10.0, origin: [0.0; 2], is_centered: false };
    let pen = Pen { line: 0, location: i64::MIN, x: -0.0, advance: -0.0, line_start: -0.0 };
    let glyph = Glyph { line: 0, location: pen.location, frame: BOX, origin: [0.0; 2] };
    for tracking in [-0.0, 0.0] {
        let found = layouts(&text, &[pen], &[glyph], 1, tracking);
        assert_eq!(found[0].distance.to_bits(), tracking.to_bits());
    }
}

#[test]
fn pens_at_the_same_position_and_location_keep_their_order_across_lines() {
    let text = TextBox { lines: 2000, height: 3000.0, origin: [0.0; 2], is_centered: true };
    let pens: Vec<_> = (0..text.lines)
        .map(|line| Pen { line, location: 0, x: (line % 11) as f64, advance: 2.0, line_start: 0.0 })
        .collect();
    let glyph = |line| Glyph { line, location: 0, frame: BOX, origin: [0.0; 2] };
    let found = layouts(&text, &pens, &[glyph(0), glyph(11)], 1, 1.0);
    assert_eq!((found[0].distance, found[1].distance), (1.5, 2.5));
}

#[test]
fn a_path_goes_around_the_box_once() {
    let path = RoundedPath::new(&BOX, 10.0);
    assert!((path.length() - (240.0 + 20.0 * PI)).abs() < 1e-9);
    assert_eq!((path.place(0.0, 0.0).point, path.place(80.0, 0.0).angle), ([10.0, 0.0], 0.0));
    assert_eq!(path.place(-1e-20, 3.0).angle, path.place(path.length(), 3.0).angle + 2.0 * PI);
    assert_eq!(RoundedPath::new(&Rect { width: 0.0, height: 0.0, ..BOX }, 5.0).place(7.0, 2.0).point, [0.0, 2.0]);
}

#[test]
fn a_moving_text_turns_without_jumps() {
    let path = TextPath { rect: BOX, radius: 10.0, offset: -5.0, speed: 20.0, inset: 2.0, copies: 2 };
    let clusters = [Cluster { distance: 0.0, copy: 0 }, Cluster { distance: 30.0, copy: 1 }];
    let plan = path.plan(&clusters, true, 1e6);
    let animation = plan.animation.unwrap();
    let length = RoundedPath::new(&BOX, 10.0).length();
    assert_eq!((animation.duration, animation.steps.len()), (length / 20.0, animation_steps(length) + 1));
    assert!(animation.steps.windows(2).all(|pair| (0.0..0.3).contains(&(pair[1].angle - pair[0].angle))));
    assert!((animation.steps.last().unwrap().angle - 2.0 * PI).abs() < 1e-9);
    assert!(animation.offsets.iter().all(|offset| (0.0..animation.duration).contains(offset)));
    let still = path.plan(&clusters, false, 1e6);
    assert_eq!((still.carried, still.animation, still.places.len()), (0.0, None, 2));
}

#[test]
fn numbers_without_an_end_stay_bounded() {
    for (length, steps) in
        [(-10.0, 8), (0.0, 8), (16.0, 8), (17.0, 9), (1e20, 4096), (f64::INFINITY, 4096), (f64::NAN, 8)]
    {
        assert_eq!(animation_steps(length), steps, "{length}");
    }
    for (offset, length, start) in
        [(f64::INFINITY, 100.0, 0.0), (10.0, f64::INFINITY, 0.0), (f64::NAN, 100.0, 0.0), (-10.0, 100.0, 90.0)]
    {
        assert_eq!(wrapped_start(offset, length), start, "{offset} {length}");
    }
}

#[test]
fn start_offsets_wrap_to_positive_distances() {
    for (offset, length, start) in [
        (10.0, 0.0, 0.0_f64),
        (10.0, -50.0, 0.0),
        (0.0, 100.0, 0.0),
        (100.0, 100.0, 0.0),
        (-100.0, 100.0, 0.0),
        (-25.0, 100.0, 75.0),
        (235.5, 100.0, 35.5),
    ] {
        assert_eq!(wrapped_start(offset, length).to_bits(), start.to_bits());
    }
}
