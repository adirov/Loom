#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_motion::{
    follow::{anchor, CENTER},
    placement::*,
    transforms::*,
    Point, Rect, Size,
};
use std::f64::consts::PI;
fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn s(width: f64, height: f64) -> Size {
    Size { width, height }
}
fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}
const O: Point = Point { x: 0., y: 0. };
const I: Matrix = Matrix::IDENTITY;
const B: Rect = Rect::new(0., 0., 40., 40.);
const Z: [f64; 3] = [0., 0., 1.];

#[test]
fn pixel_pivot_matches_swift_rounding_and_scale_conjugation() {
    let pivot = PixelPivot::new(s(101.25, 50.5), 2., p(0.25, 0.75));
    assert_eq!(pivot.point, p(25.1875, -12.875));
    let scaled = pivot.scaled(0.5);
    assert_eq!(scaled.0[0], 0.5);
    assert_eq!(scaled.0[5], 0.5);
    assert_eq!(scaled.0[12], 12.59375);
    assert_eq!(scaled.0[13], -6.4375);
}

fn check(t: Matrix, a: Point, b: Point) {
    let m = t.0;
    let w = a.x * m[3] + a.y * m[7] + m[15];
    let x = (a.x * m[0] + a.y * m[4] + m[12]) / w;
    let y = (a.x * m[1] + a.y * m[5] + m[13]) / w;
    assert!((x - b.x).abs() <= 1e-9 && (y - b.y).abs() <= 1e-9)
}
#[test]
fn testRoundTripWithLargeAndSmallDeterminants() {
    let q = p(3., -4.);
    for v in [f64::MAX.sqrt() * 2., f64::MIN_POSITIVE] {
        let a = Affine([v, v, -v, v, v, -v]);
        let x = a.inverted().apply(a.apply(q));
        assert!((x.x - q.x).abs() <= 1e-6 && (x.y - q.y).abs() <= 1e-6)
    }
}
#[test]
fn testFiniteInverseTranslationWithOverflowingNumerators() {
    let v = f64::MAX * 0.75;
    for (a, x) in [(Affine([2., 0., 0., 2., v, -v]), -v / 2.), (Affine([0., 2., -2., 0., v, -v]), v / 2.)] {
        let b = a.inverted();
        assert_eq!((b.0[4], b.0[5]), (x, v / 2.));
        assert_eq!(b.apply(a.apply(O)), O)
    }
}
#[test]
fn testUnrepresentableInverseTranslationKeepsItsInfinity() {
    assert_eq!(Affine([0., 0.125, 2., 4., f64::MAX * 0.75, f64::MAX * 0.25]).inverted().0[4], f64::INFINITY)
}
#[test]
fn testSingularMatrixStillReturnsItself() {
    let a = Affine([2., 4., 1., 2., 5., 6.]);
    assert_eq!(a.inverted(), a)
}
#[test]
fn testCorner() {
    let t = I.scaled(2., 3., 1.).anchored(p(1., 1.), 0., r(0., 0., 100., 50.));
    check(t, p(100., 50.), p(100., 50.));
    check(t, O, p(-100., -100.));
    check(t, p(50., 50.), p(0., 50.))
}
#[test]
fn testOffsetCenter() {
    let b = r(10., 20., 100., 50.);
    let c = p(60., 45.);
    assert_eq!(anchor(b, CENTER), c);
    let t = I.rotated(PI / 2., Z).anchored(CENTER, 0., b);
    check(t, c, c);
    check(t, p(110., 45.), p(60., 95.));
    check(t, p(60., 20.), p(85., 45.));
    let a = I.scaled(0.5, 2., 1.).anchored(CENTER, 0., b);
    check(a, c, c);
    check(a, p(10., 20.), p(35., -5.))
}
#[test]
fn testExternalAnchor() {
    let b = r(-20., 40., 80., 40.);
    let a = p(1.5, -0.25);
    let c = p(100., 30.);
    assert_eq!(anchor(b, a), c);
    let t = I.rotated(PI / 2., Z).scaled(2., 2., 1.).anchored(a, 0., b);
    check(t, c, c);
    check(t, p(110., 30.), p(100., 50.));
    let q = t.concat(I.translated(7., -3., 0.));
    check(q, c, p(107., 27.));
    check(q, p(110., 30.), p(107., 47.))
}
#[test]
fn testUniformAxisScalingPreservesRotation() {
    let t = |v| Matrix::rotation(PI / 3., [v, -2. * v, 2. * v]);
    let m = t(1.);
    for v in [f64::MAX / 4., f64::MIN_POSITIVE] {
        for i in [0, 1, 8] {
            assert!((m.0[i] - t(v).0[i]).abs() <= 1e-6)
        }
    }
}
#[test]
fn testInvalidAxesStillProduceIdentity() {
    for x in [0., f64::INFINITY, f64::NAN] {
        assert_eq!(Matrix::rotation(1., [x, 0., 0.]), I)
    }
}
#[test]
fn testWholeTurnsAndBrokenAnglesAreNoTurn() {
    for v in [0., 360., -720., f64::NAN, f64::INFINITY] {
        assert!(ViewTurn::new(v).is_none())
    }
}
#[test]
fn testQuarterTurnsAreExactAndComeBack() {
    let q = p(40., 50.);
    let c = p(30., 30.);
    for (d, b) in [(90., p(10., 40.)), (180., p(20., 10.)), (-90., p(50., 20.)), (450., p(10., 40.))] {
        let t = ViewTurn::new(d).unwrap();
        assert_eq!(t.apply(q, c), b);
        assert_eq!(t.undo(b, c), q);
        assert_eq!(t.transform(c).apply(q), b)
    }
}
#[test]
fn testAClipIsTheBoxAroundTheTurnedOne() {
    let clip = r(10., 20., 40., 20.);
    let f = |r: Rect, d| r.box_of(|q| ViewTurn::new(d).unwrap().undo(q, p(30., 30.)));
    assert_eq!(f(clip, 90.), r(20., 10., 20., 40.));
    let a = f(clip, 45.);
    assert!((a.width() - 60. * 0.5f64.sqrt()).abs() <= 0.001 && (a.mid_x() - 30.).abs() <= 0.001);
    assert!(f(Rect::NULL, 90.).is_null())
}
#[test]
fn testAffineCompositionAndBounds() {
    let a = Affine::IDENTITY.scaled(-2., 3.).concat(Affine::IDENTITY.translated(4., 5.));
    let q = p(3., 2.);
    assert_eq!(a.apply(q), p(-2., 11.));
    assert!((a.inverted().apply(a.apply(q)).y - q.y).abs() <= 1e-5);
    let size = s(5., 4.);
    assert_eq!(a.size(size), s(-10., 12.));
    let b = Rect { origin: q, size };
    assert_eq!(a.rect(b), r(-12., 11., 10., 12.));
    assert!(a.rect(Rect::NULL).is_null());
    assert!(b.contains(q) && !b.contains(p(8., 6.)));
    let v = Affine::rotation(PI / 2.).rect(b);
    assert!((v.min_x() + 6.).abs() <= 1e-5 && (v.max_y() - 8.).abs() <= 1e-5);
    assert_eq!(b.inset(1., 1.).size, s(3., 2.));
    assert_eq!(Matrix::affine(a).0[12], 4.)
}
#[test]
fn testFoundationValuesPreserveOriginAndSignedDimensions() {
    let v = r(4.5, -2., -9., 7.25);
    assert_eq!(v.origin, p(4.5, -2.));
    assert_eq!(v.size, s(-9., 7.25));
    assert!(Rect::NULL.is_null())
}
#[test]
fn testPlacementMatchesEveryGravity() {
    use Gravity::*;
    for (g, x, y) in [
        (Resize, 10., 15.),
        (Center, 10., 15.),
        (Top, 10., 30.),
        (Bottom, 10., 0.),
        (Left, 0., 15.),
        (Right, 20., 15.),
        (TopLeft, 0., 30.),
        (TopRight, 20., 30.),
        (BottomLeft, 0., 0.),
        (BottomRight, 20., 0.),
    ] {
        assert_eq!(placed(s(20., 10.), g, B), r(x, y, 20., 10.))
    }
    assert_eq!(placed(s(20., 10.), Aspect, B), r(0., 10., 40., 20.));
    assert_eq!(placed(s(20., 10.), Fill, B), r(-20., 0., 80., 40.))
}
#[test]
fn testOverflowAreaUsesDrawingBeforeImageContents() {
    use Gravity::*;
    let pixels = s(80., 40.);
    let f = |a, b, c| area(a, b, pixels, r(0., 0., 1., 1.), 1., c, B);
    assert_eq!(f(Some((s(50., 12.), Center)), true, Resize), Some(r(-5., 14., 50., 12.)));
    assert_eq!(f(None, true, Center), None);
    assert_eq!(f(None, false, Center), Some(r(-20., 0., 80., 40.)));
    assert_eq!(natural_size(pixels, r(0., 0., 0.5, 1.), 2.), s(20., 20.))
}
#[test]
fn testRippleRadiusUsesTheFarthestCornerAndKeepsAVisibleMinimum() {
    let bounds = r(10., 20., 80., 40.);
    assert_eq!(ripple_radius(p(10., 20.), bounds), 80.0_f64.hypot(40.));
    let radius = 40.0_f64.hypot(20.);
    assert_eq!(ripple_radius(p(50., 40.), bounds), radius);
    assert_eq!(ripple_radius(p(20., 30.), r(20., 30., 0., 0.)), 0.);
    assert_eq!(ripple_frame(p(20., 30.), r(20., 30., 0., 0.)), None);
    assert_eq!(ripple_frame(p(50., 40.), bounds), Some(r(50. - radius, 40. - radius, radius * 2., radius * 2.)));
    assert_eq!(ripple_frame(p(0., 0.), r(0., 0., 0., 10.)), None);
}
#[test]
fn testClipNeedsMasksAndEitherRadiusOrAPartialViewport() {
    assert!(!clips(false, 8., B, B));
    let a = r(-10., -10., 80., 80.);
    assert!(clips(true, 8., B, a) && clips(true, 0., B, a));
    assert!(!clips(true, 0., B, r(8., 8., 16., 16.)));
    assert!(clips(true, 0., B, r(10., 10., 80., 80.)))
}
#[test]
fn testARoundedClipCutsOnlyWhatReachesIntoItsCorners() {
    let c = RoundedClip { rect: r(10., 10., 100., 100.), corners: [20., 0., 0., 10.], continuous: false };
    for (a, b) in [
        (r(0., 0., 200., 200.), true),
        (r(10., 10., 5., 5.), true),
        (r(17., 17., 20., 20.), false),
        (r(60., 10., 50., 60.), false),
        (r(10., 60., 60., 50.), false),
        (r(60., 60., 80., 80.), true),
        (r(200., 200., 10., 10.), false),
    ] {
        assert_eq!(c.cuts(a), b)
    }
    let test = r(35., 10., 20., 20.);
    assert!(RoundedClip { continuous: true, ..c }.cuts(test));
    assert!(!c.cuts(test));
    let d = c.placed(p(5., 0.), s(2., 2.));
    assert_eq!(d.rect, r(25., 20., 200., 200.));
    assert_eq!(d.corners, [40., 0., 0., 20.]);
    assert_eq!(c.radius(c.rect), None);
    let u = RoundedClip { corners: [8.; 4], ..c };
    assert_eq!(u.radius(c.rect.moved(0.2, 0.)), Some(8.));
    assert_eq!(u.radius(c.rect.inset(0., 3.)), None)
}
