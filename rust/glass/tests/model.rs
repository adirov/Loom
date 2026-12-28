use loom_glass::disc_placement::{Ease, Placement, Term, Weighted};
use loom_glass::sdf::{self, Step};
use loom_glass::segments::{SegmentSize, SegmentedLayout};
use loom_glass::spring::{Spring, SpringValue};
use loom_glass::{Point, half_round, swift_max, swift_min};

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
    use loom_glass::glow::{NOISE, NOISE_SIDE, SHADOW_TEXELS};

    let metal = include_str!("../../../Sources/LoomUI/Shaders/LoomMetalGlass.metal");
    assert_eq!(NOISE.len(), NOISE_SIDE * NOISE_SIDE);
    assert_eq!(NOISE.len(), 1024);
    assert_eq!(&NOISE[..8], &[74, 170, 167, 178, 128, 128, 147, 117]);
    assert_eq!(SHADOW_TEXELS.len(), 21780);
    for (name, bytes) in [("gc_noise_a", NOISE), ("gc_shadow_a", SHADOW_TEXELS)] {
        let values = bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
        let declaration = format!("constant uchar {name}[{}] = {{{values}}};", bytes.len());
        assert!(metal.contains(&declaration), "{name}");
    }
}
