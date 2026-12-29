use loom_glass::builder::{Builder, Frame, Glass, Member, Shape};
use loom_glass::disc_placement::{Ease, Placement, Term, Weighted};
use loom_glass::field_passes::FieldSoften;
use loom_glass::layout::{BACKDROP_CLARITY, COUNT};
use loom_glass::plan::Plan;
use loom_glass::program::{Entry, Program, Shader};
use loom_glass::sdf::{self, Step};
use loom_glass::segments::{SegmentSize, SegmentedLayout};
use loom_glass::spring::{Spring, SpringValue};
use loom_glass::{
    Element, Foreground, Number, Point, PyramidPlan, Recipe, Rect, Scene, Size, half_round, pack,
    swift_max, swift_min,
};

#[test]
fn half_precision_rounding() {
    assert_eq!(half_round(1.0), 1.0);
    assert_eq!(half_round(65520.0), f32::INFINITY);
    assert_eq!(half_round(0.1), 0.099975586);
    assert!(half_round(f32::NAN).is_nan());
    assert_eq!(sdf::half_bits(1.0), 0x3c00);
    assert_eq!(sdf::half_bits(-0.0), 0x8000);
    assert_eq!(sdf::half_bits(f32::NAN), 0x7e00);
    assert_eq!(sdf::half_bits(-f32::NAN), 0x7e00);
    let edges = [
        0.0f32,
        -0.0,
        f32::from_bits(0x32ff_ffff),
        f32::from_bits(0x3300_0000),
        f32::from_bits(0x3300_0001),
        f32::from_bits(0x3380_0000),
        f32::from_bits(0x33c0_0000),
        f32::from_bits(0x3400_0000),
        f32::from_bits(0x3440_0000),
        f32::from_bits(0x387f_e000),
        f32::from_bits(0x387f_f000),
        f32::from_bits(0x3880_0000),
        f32::from_bits(0x3f80_1000),
        f32::from_bits(0x3f80_3000),
        f32::from_bits(0x477f_efff),
        f32::from_bits(0x477f_f000),
        65504.0,
        65519.0,
        65520.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    let mut signed = Vec::with_capacity(edges.len() * 2);
    for x in edges {
        signed.push(x);
        signed.push(-x);
    }
    let expected: Vec<u8> = signed
        .iter()
        .flat_map(|&x| {
            let bits = if x.is_nan() {
                0x7e00
            } else {
                let r = half_round(x);
                if r == 0.0 {
                    if r.is_sign_negative() { 0x8000 } else { 0 }
                } else if r.is_infinite() {
                    if r < 0.0 { 0xfc00 } else { 0x7c00 }
                } else {
                    let sign: u16 = if r < 0.0 { 0x8000 } else { 0 };
                    let a = r.abs();
                    if a < loom_glass::HALF_NORMAL_MIN {
                        sign | (a / loom_glass::HALF_STEP).round() as u16
                    } else {
                        let b = a.to_bits();
                        sign | ((((b >> 23) as u16) - 112) << 10) | (((b & 0x7f_ffff) >> 13) as u16)
                    }
                }
            };
            bits.to_le_bytes()
        })
        .collect();
    assert_eq!(sdf::halves(&signed), expected);
}

#[test]
fn min_and_max_follow_the_swift_rule() {
    assert!(swift_min(f64::NAN, 1.0).is_nan());
    assert_eq!(swift_min(1.0, f64::NAN), 1.0);
    assert!(swift_max(f64::NAN, 1.0).is_nan());
    assert_eq!(swift_max(1.0, f64::NAN), 1.0);
}

#[test]
fn outlines_refuse_what_is_too_large_or_not_a_number() {
    let square = [
        Step::Move(Point::new(0.0, 0.0)),
        Step::Line(Point::new(10.0, 0.0)),
        Step::Line(Point::new(10.0, 10.0)),
        Step::Line(Point::new(0.0, 10.0)),
        Step::Close,
    ];
    let segments = sdf::segments(&square, 0.02, sdf::SEGMENT_LIMIT).expect("a square");
    assert_eq!(segments.len(), 16);
    assert_eq!(sdf::intersections(&segments, 10), Some(0));
    assert!(sdf::segments(&[Step::Move(Point::new(f64::NAN, 0.0))], 0.02, 8).is_none());
    assert!(sdf::segments(&[Step::Move(Point::new(2e6, 0.0))], 0.02, 8).is_none());
    assert!(sdf::segments(&square, 0.02, 2).is_none());
    let bow_tie = [
        Step::Move(Point::new(0.0, 0.0)),
        Step::Line(Point::new(10.0, 10.0)),
        Step::Line(Point::new(10.0, 0.0)),
        Step::Line(Point::new(0.0, 10.0)),
        Step::Close,
    ];
    assert!(sdf::fillable(&bow_tie, 2.0));
    let curve = [
        Step::Move(Point::new(0.0, 0.0)),
        Step::Quad(Point::new(5.0, 9.0), Point::new(10.0, 0.0)),
    ];
    assert!(sdf::fillable(&curve, 2.0));
    assert!(!sdf::fillable(&curve, f64::NAN));
}

#[test]
fn a_spring_settles_and_a_value_follows_it() {
    let spring = Spring::LIFT;
    let (d, v) = spring.evaluate(1.0, 0.0, 0.0);
    assert_eq!((d, v), (1.0, 0.0));
    assert!(spring.evaluate(1.0, 0.0, 10.0).0.abs() < 1e-9);
    let mut value = SpringValue::new(0.0, Spring::DROP);
    value.retarget(10.0, spring, 1.0, 0.0);
    assert_eq!(value.value(0.5), 0.0);
    assert!((value.value(5.0) - 10.0).abs() < 1e-6);
    assert!(spring.settle_time(1.0, 0.0, 1e-3) < 5.0);
}

#[test]
fn a_segmented_layout_covers_its_pills() {
    let layout = SegmentedLayout::new(&[40.0, 52.0, 30.0], SegmentSize::Large);
    assert_eq!(layout.count(), 3);
    assert_eq!(layout.segment_at(-100.0), 0);
    assert_eq!(layout.segment_at(1e6), 2);
    assert!(layout.control_size.width > layout.pill_frames[2].max_x());
}

#[test]
fn a_disc_is_placed_away_from_obstacles() {
    let (xs, ys) = loom_glass::disc_placement::grid(100.0, 100.0, 10.0, 5.0).expect("a grid");
    let placement = Placement::new(100.0, 100.0, &xs, &ys, &[0.0, 0.0, 50.0, 100.0], &[]);
    let spot = placement
        .nearest(0.0, 50.0, None, 5.0, 10.0)
        .expect("a free cell");
    assert!(spot.0 >= 60.0);
    let terms = [Weighted {
        term: Term::Size,
        weight: 1.0,
        times: 1.0,
    }];
    let ease = Ease {
        base: 1.0,
        more: 0.0,
        range: 1.0,
    };
    let (x, _, scale) = placement
        .best(30.0, 1.0, [1.0, 1.0, 1.0], ease, &terms)
        .expect("a best cell");
    assert!(x >= 50.0 && scale > 1.0);
    assert!(loom_glass::disc_placement::grid(100.0, 100.0, 0.0, 5.0).is_none());
}

#[test]
fn a_press_without_a_live_frame_grid_keeps_a_bounded_history() {
    use loom_glass::press::Press;
    let mut press = Press::sized(120.0, 44.0);
    for i in 0..20_000 {
        let t = f64::from(i) * 0.5;
        press.press(Point::new(10.0, 10.0), t);
        press.drag(Point::new(12.0, 10.0), t + 0.1);
        press.end_press(Point::new(12.0, 10.0), t + 0.2);
    }
    assert!(press.provisional_events() <= 4096);
}

#[test]
fn a_headroom_that_is_not_a_number_counts_as_none() {
    use loom_glass::{Inputs, Number, hdr_factor};
    let mut inputs = Inputs::default();
    inputs.numbers.set(Number::MaxHeadroom, f64::NAN);
    assert_eq!(hdr_factor(&inputs, 2.0), 1.0);
    inputs.numbers.set(Number::MaxHeadroom, 3.0);
    assert_eq!(hdr_factor(&inputs, 2.0), 0.5);
}

#[test]
fn metal_glow_tables_match_the_renderer() {
    use loom_glass::glow::{NOISE, NOISE_SIDE, SHADOW_TEXELS, SHADOWS};

    let metal = include_str!("../../../Sources/LoomUI/Shaders/LoomMetalGlass.metal");
    assert_eq!(NOISE.len(), NOISE_SIDE * NOISE_SIDE);
    assert_eq!(NOISE.len(), 1024);
    assert_eq!(&NOISE[..8], &[74, 170, 167, 178, 128, 128, 147, 117]);
    assert_eq!(SHADOW_TEXELS.len(), 21780);
    let mut end = 0;
    for shadow in &SHADOWS {
        assert_eq!(shadow.offset, end);
        end += shadow.side * shadow.side;
    }
    assert_eq!(end, SHADOW_TEXELS.len());
    for (name, bytes) in [("gc_noise_a", NOISE), ("gc_shadow_a", SHADOW_TEXELS)] {
        let values = bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
        let declaration = format!("constant uchar {name}[{}] = {{{values}}};", bytes.len());
        assert!(metal.contains(&declaration), "{name}");
    }
}

fn brute_best(
    width: f64,
    height: f64,
    xs: &[f64],
    ys: &[f64],
    rects: &[f64],
    discs: &[f64],
    limit: f64,
    minimum: f64,
    room_units: [f64; 3],
    ease: Ease,
    terms: &[Weighted],
) -> Option<(f64, f64, f64)> {
    if terms.is_empty() {
        return None;
    }
    let [edge_unit, rect_unit, disc_unit] = room_units;
    let mut best = -f64::MAX;
    let mut result = None;
    for (index, (&x, &y)) in xs.iter().zip(ys).enumerate() {
        let edge_room = swift_min(swift_min(x, width - x), swift_min(y, height - y));
        let mut obstacle_room = f64::MAX;
        for r in rects.as_chunks::<4>().0 {
            let dx = swift_min(swift_max(x, r[0]), r[0] + r[2]) - x;
            let dy = swift_min(swift_max(y, r[1]), r[1] + r[3]) - y;
            obstacle_room = swift_min(obstacle_room, dx.hypot(dy));
        }
        let mut sc = swift_min(limit, edge_room / edge_unit);
        sc = swift_min(sc, obstacle_room / rect_unit);
        for d in discs.as_chunks::<3>().0 {
            sc = swift_min(sc, (d[0] - x).hypot(d[1] - y) / disc_unit - d[2]);
        }
        let edge_gap = edge_room - edge_unit * sc;
        sc *= ease.base + ease.more * swift_min(1.0, swift_max(0.0, edge_gap / ease.range));
        if sc.partial_cmp(&minimum).is_none_or(|o| o.is_lt()) {
            continue;
        }
        let mut score = 0.0;
        for t in terms {
            let value = match t.term {
                Term::Size => sc,
                Term::Distance(px, py) => (x - px).hypot(y - py),
                Term::Room(cap) => swift_min(swift_min(edge_room, obstacle_room), cap),
                Term::Gap {
                    spacing,
                    overlap,
                    cap,
                } => {
                    let mut gap = if cap > 0.0 { cap } else { f64::MAX };
                    for d in discs.as_chunks::<3>().0 {
                        gap = swift_min(gap, (d[0] - x).hypot(d[1] - y) - spacing * (d[2] + sc));
                    }
                    if gap < 0.0 {
                        gap * overlap
                    } else {
                        swift_min(gap, cap)
                    }
                }
                Term::Balance(bx, by) => {
                    let mut sum = [x * sc * sc, y * sc * sc, sc * sc];
                    for d in discs.as_chunks::<3>().0 {
                        let w = d[2] * d[2];
                        sum[0] += d[0] * w;
                        sum[1] += d[1] * w;
                        sum[2] += w;
                    }
                    (sum[0] / sum[2] - bx).hypot(sum[1] / sum[2] - by)
                }
                Term::Align(w) => {
                    let mut aligned = 0.0;
                    for d in discs.as_chunks::<3>().0 {
                        let (dx, dy) = ((d[0] - x).abs(), (d[1] - y).abs());
                        if dy < w {
                            aligned += 1.0 - dy / w;
                        }
                        if dx < w {
                            aligned += 1.0 - dx / w;
                        }
                    }
                    aligned
                }
                Term::Noise(seed) => loom_glass::disc_placement::noise(seed.wrapping_add(index as i64)),
            };
            score += t.weight * value * t.times;
        }
        if score > best {
            best = score;
            result = Some((x, y, sc));
        }
    }
    result
}

fn brute_nearest(
    width: f64,
    height: f64,
    xs: &[f64],
    ys: &[f64],
    rects: &[f64],
    discs: &[f64],
    tx: f64,
    ty: f64,
    reach: Option<f64>,
    inset: f64,
    clearance: f64,
) -> Option<(f64, f64)> {
    let inner_width = width - 2.0 * inset;
    let inner_height = height - 2.0 * inset;
    if !(inner_width >= 0.0 && inner_height >= 0.0) {
        return None;
    }
    let max_x = inset + inner_width;
    let max_y = inset + inner_height;
    let mut best = None;
    let mut distance = f64::MAX;
    'candidates: for (&x, &y) in xs.iter().zip(ys) {
        let d = (x - tx).hypot(y - ty);
        if !(d < distance
            && reach.is_none_or(|limit| d <= limit)
            && x >= inset
            && x < max_x
            && y >= inset
            && y < max_y)
        {
            continue;
        }
        for r in rects.as_chunks::<4>().0 {
            let ex = swift_min(swift_max(x, r[0]), r[0] + r[2]) - x;
            let ey = swift_min(swift_max(y, r[1]), r[1] + r[3]) - y;
            if ex.hypot(ey) < clearance {
                continue 'candidates;
            }
        }
        for disc in discs.as_chunks::<3>().0 {
            if (disc[0] - x).hypot(disc[1] - y) < disc[2] {
                continue 'candidates;
            }
        }
        best = Some((x, y));
        distance = d;
    }
    best
}

fn assert_opt3_bits(actual: Option<(f64, f64, f64)>, expected: Option<(f64, f64, f64)>) {
    match (actual, expected) {
        (Some(a), Some(b)) => {
            assert_eq!(a.0.to_bits(), b.0.to_bits());
            assert_eq!(a.1.to_bits(), b.1.to_bits());
            assert_eq!(a.2.to_bits(), b.2.to_bits());
        }
        (None, None) => {}
        (a, b) => panic!("expected {b:?}, got {a:?}"),
    }
}

fn assert_opt2_bits(actual: Option<(f64, f64)>, expected: Option<(f64, f64)>) {
    match (actual, expected) {
        (Some(a), Some(b)) => {
            assert_eq!(a.0.to_bits(), b.0.to_bits());
            assert_eq!(a.1.to_bits(), b.1.to_bits());
        }
        (None, None) => {}
        (a, b) => panic!("expected {b:?}, got {a:?}"),
    }
}

#[test]
fn disc_placement_matches_brute_force_across_terms_ties_and_edges() {
    let mut state = 5u64;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let (xs, ys) = loom_glass::disc_placement::grid(1200.0, 800.0, 20.0, 8.0).expect("grid");
    let mut rects = Vec::new();
    let mut discs = Vec::new();
    for _ in 0..40 {
        rects.extend([
            next() * 1100.0,
            next() * 700.0,
            40.0 + next() * 120.0,
            30.0 + next() * 80.0,
        ]);
    }
    for _ in 0..60 {
        discs.extend([next() * 1200.0, next() * 800.0, 8.0 + next() * 30.0]);
    }
    let placement = Placement::new(1200.0, 800.0, &xs, &ys, &rects, &discs);
    let ease = Ease {
        base: 0.6,
        more: 0.4,
        range: 30.0,
    };
    let terms = [
        Weighted {
            term: Term::Size,
            weight: 1.0,
            times: 1.0,
        },
        Weighted {
            term: Term::Room(40.0),
            weight: 0.5,
            times: 1.0,
        },
        Weighted {
            term: Term::Gap {
                spacing: 1.2,
                overlap: 4.0,
                cap: 60.0,
            },
            weight: 0.8,
            times: 1.0,
        },
        Weighted {
            term: Term::Distance(600.0, 400.0),
            weight: -0.01,
            times: 1.0,
        },
        Weighted {
            term: Term::Balance(600.0, 400.0),
            weight: -0.02,
            times: 1.0,
        },
        Weighted {
            term: Term::Align(10.0),
            weight: 0.3,
            times: 1.0,
        },
        Weighted {
            term: Term::Noise(7),
            weight: 0.1,
            times: 1.0,
        },
    ];
    for k in 0..5 {
        let limit = 60.0 + k as f64;
        assert_opt3_bits(
            placement.best(limit, 6.0, [1.0, 1.1, 1.0], ease, &terms),
            brute_best(1200.0, 800.0, &xs, &ys, &rects, &discs, limit, 6.0, [1.0, 1.1, 1.0], ease, &terms),
        );
    }
    for k in [0, 75, 190, 340, 499] {
        let tx = 100.0 + k as f64;
        assert_opt2_bits(
            placement.nearest(tx, 300.0, None, 8.0, 12.0),
            brute_nearest(1200.0, 800.0, &xs, &ys, &rects, &discs, tx, 300.0, None, 8.0, 12.0),
        );
        assert_opt2_bits(
            placement.nearest(tx, 300.0, Some(35.0), 8.0, 12.0),
            brute_nearest(1200.0, 800.0, &xs, &ys, &rects, &discs, tx, 300.0, Some(35.0), 8.0, 12.0),
        );
    }
    assert_eq!(placement.nearest(600.0, 400.0, Some(-1.0), 8.0, 12.0), None);
    assert_eq!(placement.nearest(600.0, 400.0, Some(f64::NAN), 8.0, 12.0), None);
    assert_opt2_bits(
        placement.nearest(8.0, 8.0, Some(-0.0), 0.0, 0.0),
        brute_nearest(1200.0, 800.0, &xs, &ys, &rects, &discs, 8.0, 8.0, Some(-0.0), 0.0, 0.0),
    );
    assert_opt2_bits(
        placement.nearest(600.0, 400.0, None, 8.0, -5.0),
        brute_nearest(1200.0, 800.0, &xs, &ys, &rects, &discs, 600.0, 400.0, None, 8.0, -5.0),
    );

    let (sym_xs, sym_ys) = loom_glass::disc_placement::grid(400.0, 400.0, 20.0, 10.0).expect("sym grid");
    let sym_rects = [180.0, 180.0, 40.0, 40.0];
    let sym_discs = [
        100.0, 100.0, 15.0,
        300.0, 100.0, 15.0,
        100.0, 300.0, 15.0,
        300.0, 300.0, 15.0,
    ];
    let sym_terms = [
        Weighted {
            term: Term::Size,
            weight: 1.0,
            times: 1.0,
        },
        Weighted {
            term: Term::Room(40.0),
            weight: 0.5,
            times: 1.0,
        },
        Weighted {
            term: Term::Gap {
                spacing: 1.2,
                overlap: 0.25,
                cap: 60.0,
            },
            weight: 0.8,
            times: 1.0,
        },
        Weighted {
            term: Term::Distance(200.0, 200.0),
            weight: -0.01,
            times: 1.0,
        },
        Weighted {
            term: Term::Align(10.0),
            weight: 0.3,
            times: 1.0,
        },
    ];
    let sym = Placement::new(400.0, 400.0, &sym_xs, &sym_ys, &sym_rects, &sym_discs);
    assert_opt3_bits(
        sym.best(60.0, 6.0, [1.0, 1.1, 1.0], ease, &sym_terms),
        brute_best(400.0, 400.0, &sym_xs, &sym_ys, &sym_rects, &sym_discs, 60.0, 6.0, [1.0, 1.1, 1.0], ease, &sym_terms),
    );
    assert_opt2_bits(
        sym.nearest(200.0, 200.0, None, 10.0, 10.0),
        brute_nearest(400.0, 400.0, &sym_xs, &sym_ys, &sym_rects, &sym_discs, 200.0, 200.0, None, 10.0, 10.0),
    );

    let rev_xs: Vec<f64> = sym_xs.iter().copied().rev().collect();
    let rev_ys: Vec<f64> = sym_ys.iter().copied().rev().collect();
    let rev = Placement::new(400.0, 400.0, &rev_xs, &rev_ys, &sym_rects, &sym_discs);
    assert_opt3_bits(
        rev.best(60.0, 6.0, [1.0, 1.1, 1.0], ease, &sym_terms),
        brute_best(400.0, 400.0, &rev_xs, &rev_ys, &sym_rects, &sym_discs, 60.0, 6.0, [1.0, 1.1, 1.0], ease, &sym_terms),
    );
    assert_opt2_bits(
        rev.nearest(200.0, 200.0, None, 10.0, 10.0),
        brute_nearest(400.0, 400.0, &rev_xs, &rev_ys, &sym_rects, &sym_discs, 200.0, 200.0, None, 10.0, 10.0),
    );

    let edge_discs = [
        100.0, 100.0, -3.0,
        250.0, 150.0, 0.0,
        260.0, 150.0, 12.0,
    ];
    let edge_terms = [
        Weighted {
            term: Term::Size,
            weight: 1.0,
            times: 1.0,
        },
        Weighted {
            term: Term::Gap {
                spacing: 1.2,
                overlap: 0.0,
                cap: 40.0,
            },
            weight: 0.8,
            times: 1.0,
        },
        Weighted {
            term: Term::Gap {
                spacing: 0.0,
                overlap: -1.0,
                cap: 30.0,
            },
            weight: 0.2,
            times: 1.0,
        },
        Weighted {
            term: Term::Align(0.0),
            weight: 0.5,
            times: 1.0,
        },
        Weighted {
            term: Term::Align(f64::NAN),
            weight: 0.5,
            times: 1.0,
        },
        Weighted {
            term: Term::Align(10.0),
            weight: -0.3,
            times: 1.0,
        },
    ];
    let edge_place = Placement::new(400.0, 400.0, &sym_xs, &sym_ys, &sym_rects, &edge_discs);
    assert_opt3_bits(
        edge_place.best(60.0, 6.0, [1.0, 1.1, 1.0], ease, &edge_terms),
        brute_best(400.0, 400.0, &sym_xs, &sym_ys, &sym_rects, &edge_discs, 60.0, 6.0, [1.0, 1.1, 1.0], ease, &edge_terms),
    );
}

fn group_glass() -> Glass {
    let frames = [
        Rect::new(100.0, 110.0, 80.0, 40.0),
        Rect::new(160.0, 130.0, 110.0, 80.0),
    ];
    let scene = Recipe::default().scene(
        "group",
        Size::new(400.0, 300.0),
        2.0,
        &[(Rect::new(100.0, 110.0, 170.0, 100.0), 0.0)],
        1.0,
    );
    let mut glass = Glass::new(Plan::new(&scene, 8.0).unwrap());
    let boxed = |r: Rect| [r.x, r.y, r.width, r.height];
    glass.shape = Shape::Group {
        members: frames
            .iter()
            .map(|frame| Member::Rounded(Element::new(*frame, 20.0), boxed(*frame)))
            .collect(),
        rect: [80.0, 90.0, 210.0, 140.0],
        smoothness: 8.0,
        clamp: 52.0,
    };
    glass
}

fn program_of(glass: &Glass) -> Program {
    let mut builder = Builder::new(Frame::window(glass.plan.root_pixels));
    assert!(builder.glass(glass, None));
    builder.finish().unwrap().clone()
}

#[test]
fn an_outline_blur_softens_the_group_field_and_takes_new_normals() {
    let steps_of = |bytes: &[u8], entry: Entry| {
        let needle: Vec<u8> = [Shader::Sdf as u32, entry as u32]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        bytes.windows(needle.len()).filter(|w| *w == needle).count()
    };
    let mut glass = group_glass();
    let sharp = program_of(&glass).encoded().unwrap();
    glass.outline_blur = 0.1;
    assert_eq!(program_of(&glass).encoded().unwrap(), sharp);
    glass.outline_blur = 8.0;
    let soft = program_of(&glass).encoded().unwrap();
    for (entry, before, after) in [
        (Entry::UnionCS, 2, 2),
        (Entry::SoftenCS, 0, 2),
        (Entry::NormalsCS, 0, 1),
    ] {
        assert_eq!(steps_of(&sharp, entry), before, "{entry:?}");
        assert_eq!(steps_of(&soft, entry), after, "{entry:?}");
    }
    let soften = FieldSoften::new(8.0, 2.0).unwrap();
    assert_eq!(soften.parameters(false), [0.0, 1.0, 16.0, 3.0, 16.0]);
    assert!(FieldSoften::new(0.2, 2.0).is_none());
}

#[test]
fn clarity_stays_out_of_the_uniforms_a_program_binds() {
    let mut glass = group_glass();
    let count = |glass: &Glass, floats: usize| {
        let bytes = program_of(glass).encoded().unwrap();
        let needle: Vec<u8> = [5u32, floats as u32]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        bytes.windows(needle.len()).filter(|w| *w == needle).count()
    };
    assert_eq!(COUNT, 333);
    assert!(count(&glass, BACKDROP_CLARITY) > 0);
    assert_eq!(count(&glass, COUNT), 0);
    std::sync::Arc::make_mut(&mut glass.plan.root)
        .inputs
        .numbers
        .set(Number::BackdropClarity, 0.5);
    assert_eq!(count(&glass, COUNT), 0);
}

fn reference_scene(recipe: &Recipe, frame: Rect) -> Scene {
    recipe.scene("", Size::new(400.0, 300.0), 2.0, &[(frame, 12.0)], 1.0)
}

#[test]
fn elevation_sets_the_drop_shadow_instead_of_the_size() {
    let mut recipe = Recipe {
        elevation: Some(1.0),
        ..Recipe::default()
    };
    let lifted = recipe.inputs(40.0, 2.0);
    assert_eq!(lifted.num(Number::ShadowRadius), 24.0);
    assert!((lifted.num(Number::ShadowOpacity) - 0.4).abs() < 1e-9);
    recipe.elevation = Some(0.0);
    let flat = recipe.inputs(400.0, 2.0);
    assert_eq!(flat.num(Number::ShadowRadius), 4.0);
    assert!((flat.num(Number::ShadowOpacity) - 0.04).abs() < 1e-9);
    assert_eq!(
        flat.num(Number::BlurOpacity0),
        Recipe::default()
            .inputs(400.0, 2.0)
            .num(Number::BlurOpacity0)
    );
}

#[test]
fn the_margin_grows_only_for_a_shadow_that_outreaches_it() {
    for dark in [false, true] {
        for step in 0..=1120 {
            let m = 20.0 + f64::from(step) / 4.0;
            let mut recipe = Recipe {
                dark,
                ..Recipe::default()
            };
            let own = reference_scene(&recipe, Rect::new(0.0, 0.0, m, m));
            let margin = if own.inputs.num(Number::BleedOpacity) > 0.0 {
                own.inputs.num(Number::BleedAmount)
            } else {
                swift_max(16.0, m / 4.0)
            };
            assert_eq!(own.margin_width, margin, "{m}");
            recipe.elevation = Some(1.0);
            let lifted = reference_scene(&recipe, Rect::new(0.0, 0.0, m, m));
            assert_eq!(lifted.shadow_reach(), 56.0);
            assert!(lifted.margin_width >= 56.0);
            assert!(lifted.margin_width >= own.margin_width);
        }
    }
}

#[test]
fn backdrop_clarity_occupies_its_own_uniform() {
    let mut scene = reference_scene(&Recipe::default(), Rect::new(100.0, 75.0, 200.0, 150.0));
    let geometry = PyramidPlan::new(&scene).geometry();
    let plain = pack(&scene, &geometry);
    scene.inputs.numbers.set(Number::BackdropClarity, 0.5);
    let clear = pack(&scene, &geometry);
    let changed: Vec<usize> = (0..COUNT).filter(|&i| plain[i] != clear[i]).collect();
    assert_eq!(changed, [BACKDROP_CLARITY]);
    assert_eq!(clear[BACKDROP_CLARITY], 0.5);
    assert!(!PyramidPlan::new(&scene).no_base_mip);
}

#[test]
fn content_displacement_bends_to_the_given_depth_without_aberration() {
    let bend = Foreground::content_displacement(40.0);
    assert_eq!(
        (
            bend.refraction_amount,
            bend.refraction_height,
            bend.refraction_offset,
            bend.aberration_amount
        ),
        (-40.0, 40.0, 0.0, 0.0)
    );
    assert_eq!(
        Foreground::content_displacement(0.0).refraction_height,
        0.001
    );
}

#[test]
fn flattening_moves_the_face_toward_grey_and_dims_the_rim() {
    let plain = reference_scene(&Recipe::default(), Rect::new(100.0, 75.0, 200.0, 150.0));
    let mut scene = plain.clone();
    scene.flatten(0.0);
    assert_eq!(
        scene.inputs.num(Number::BleedOpacity),
        plain.inputs.num(Number::BleedOpacity)
    );
    scene.flatten(1.0);
    for (number, value) in [
        (Number::FaceColorMatrixBlack, 0.105),
        (Number::FaceColorMatrixWhite, 0.285),
        (Number::FaceColorMatrixSaturation, 1.0),
        (Number::BlurOpacity0, 0.0),
        (Number::BleedOpacity, 0.0),
        (Number::InnerRefractionAmount, 0.0),
    ] {
        assert!(
            (scene.inputs.num(number) - value).abs() < 1e-9,
            "{number:?}"
        );
    }
    let (before, after) = (plain.rim.unwrap(), scene.rim.unwrap());
    assert!((after.key_amount - before.key_amount * 0.45).abs() < 1e-9);
    assert!((after.fill_amount - before.fill_amount * 0.45).abs() < 1e-9);
}

#[test]
fn transactions_count_delivered_frames() {
    use loom_glass::frame_grid::FrameGrid;

    let all: Vec<_> = (0..20).map(|i| 1. + f64::from(i) * 0.00625).collect();
    let start = |lost: &[usize]| {
        let ticks: Vec<_> = all.iter().enumerate().filter_map(|(i, &t)| (!lost.contains(&i)).then_some(t)).collect();
        FrameGrid::from_targets(&ticks).unwrap().delivered_target(all[4] + 0.0006, 2)
    };
    for (lost, index) in [(&[][..], 7), (&[6], 8), (&[6, 7], 9), (&[9], 7), (&[5], 7)] {
        assert!((start(lost) - all[index]).abs() <= 1e-9);
    }
}
