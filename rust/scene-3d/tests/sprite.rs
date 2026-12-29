#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_raster_3d::Texture;
use loom_scene_3d::*;
const SINGLE: V4 = [0., 1., 1., 0.];
const WHITE: V4 = [1.; 4];
const CENTER: [f32; 2] = [0.5; 2];
fn sheet() -> Texture {
    sprite(
        2,
        2,
        vec![
            0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 255,
        ],
    )
    .unwrap()
}
fn sample(t: &Texture, p: [f32; 2], extra: V4, tint: V4, level: usize) -> V4 {
    paint_sprite(t, extra, tint, false)
        .map_or([0.; 4], |brush| brush.sample(p, brush.aligned(level)))
}
fn check(a: V4, b: V4) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < 1e-5, "{a:?} {b:?}")
    }
}
#[test]
fn testSizeLimitsBeforeAllocationAndExactByteCount() {
    assert!(accepts_sprite(2048, 64) && accepts_sprite(1024, 1024));
    assert!(!accepts_sprite(2048, 513) && !accepts_sprite(1, 2049));
    for n in [isize::MIN as usize, usize::MAX, 0, isize::MAX as usize] {
        assert!(!accepts_sprite(n, n));
        assert!(sprite(1, n, vec![]).is_none())
    }
    for n in [3, 5] {
        assert!(sprite(1, 1, vec![0; n]).is_none())
    }
}
#[test]
fn testBilinearBGRAAtTexelCentersAndClampedEdges() {
    let t = sheet();
    for (p, c) in [
        ([0., 0.], [1., 0., 0., 1.]),
        ([0.75, 0.25], [0., 1., 0., 1.]),
        ([-1., 2.], [0., 0., 1., 1.]),
        ([0.375, 0.5], [0.5, 0.25, 0.5, 1.]),
    ] {
        check(sample(&t, p, SINGLE, WHITE, 0), c)
    }
}
#[test]
fn testFrameBlendCrossesRowsAndWrapsToFirstCell() {
    let t = sheet();
    for (f, c) in [(1.25, [0., 0.75, 0.25, 1.]), (3.75, [1., 0.25, 0.25, 1.])] {
        check(sample(&t, CENTER, [f, 2., 2., 0.], WHITE, 0), c)
    }
}
#[test]
fn testPremultipliedBlendBeforeLinearTintAndOpacity() {
    let t = sprite(2, 1, vec![128, 128, 128, 128, 0, 0, 0, 0]).unwrap();
    check(
        sample(&t, CENTER, [0.5, 2., 1., 0.], [0.5, 0.25, 1., 0.5], 0),
        [0.735357, 0.537099, 1., 1.].map(|v| v * (32. / 255.)),
    );
    check(sample(&t, CENTER, [1., 2., 1., 0.], WHITE, 0), [0.; 4]);
    check(sample(&t, CENTER, SINGLE, [0.; 4], 0), [0.; 4])
}
#[test]
fn testTintDecodesUnpremultipliedSRGBBeforeScalingIntensity() {
    let t = sprite(1, 1, vec![64, 64, 64, 128]).unwrap();
    check(
        sample(&t, CENTER, SINGLE, [0.01, 0.5, 2., 1.], 0),
        [0.0276541, 0.3607802, 0.6858361, 1.].map(|v| v * (128. / 255.)),
    )
}
#[test]
fn testNearestMipRespectsBothDerivativesAndSheetBoundaries() {
    let t = sheet();
    let b = paint_sprite(&t, SINGLE, WHITE, false).unwrap();
    assert_eq!(b.level([0.6, 0.], [0.; 2]), 0);
    assert_eq!(b.level([0.; 2], [0.6, 0.6]), 1);
    check(
        b.sample([0.; 2], 1),
        [128., 128., 128., 255.].map(|v| v / 255.),
    );
    let f = [2., 2., 2., 0.];
    assert_eq!(
        paint_sprite(&t, f, WHITE, false)
            .unwrap()
            .level([5., 0.], [0.; 2]),
        0
    );
    check(sample(&t, CENTER, f, WHITE, usize::MAX), [0., 0., 1., 1.])
}
#[test]
fn testStrongMinificationKeepsOneMipTexelPerFrame() {
    let t = sprite(
        4,
        1,
        vec![
            0, 0, 255, 255, 0, 0, 255, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ],
    )
    .unwrap();
    let f = [0., 2., 1., 0.];
    let l = paint_sprite(&t, f, WHITE, false)
        .unwrap()
        .level([10., 0.], [0.; 2]);
    assert_eq!(l, 1);
    check(sample(&t, CENTER, f, WHITE, l), [1., 0., 0., 1.]);
    check(
        sample(&t, CENTER, [1., 2., 1., 0.], WHITE, l),
        [0., 0., 1., 1.],
    );
}
#[test]
fn testInvalidCoordinatesAndExtremeFootprintsAreSafe() {
    let t = sheet();
    let b = paint_sprite(&t, SINGLE, WHITE, false).unwrap();
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        check(b.sample([v, 0.], 0), [0.; 4]);
        for (extra, c) in [
            ([v, 1., 1., 0.], WHITE),
            ([0., v, 1., 0.], WHITE),
            (SINGLE, [v, 1., 1., 1.]),
        ] {
            check(sample(&t, CENTER, extra, c, 0), [0.; 4])
        }
        assert_eq!(b.level([v, 0.], [0.; 2]), 0)
    }
    assert_eq!(b.level([f32::MAX, 0.], [0.; 2]), 1);
    check(b.sample([0., 0.], 0), [1., 0., 0., 1.])
}

#[test]
fn a_white_picture_shows_the_tint_itself() {
    let white = sprite(1, 1, vec![128; 4]).unwrap();
    for tint in [[0.25, 1., 3., 1.], [1., 0., 1e30, 0.5], [-1., 0.002, 0.9, 7.]] as [V4; 3] {
        let alpha = 128. / 255. * tint[3].min(1.);
        for linear in [false, true] {
            let channel = |c: f32| {
                let v = c.max(0.);
                let light = if linear || v == 1. {
                    v
                } else if v <= 0.0031308 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                (light * alpha).min(1.)
            };
            let brush = paint_sprite(&white, SINGLE, tint, linear).unwrap();
            assert_eq!(brush.sample(CENTER, 0), [channel(tint[0]), channel(tint[1]), channel(tint[2]), alpha]);
        }
    }
}
