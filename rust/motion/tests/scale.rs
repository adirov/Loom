#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_motion::{Point, Rect, Size, scale::*};
fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn s(width: f64, height: f64) -> Size {
    Size { width, height }
}
fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}
fn scale(v: i64) -> InterfaceScale {
    InterfaceScale::new(v, 2., Size::default())
}
fn scaled(v: i64) -> WindowScaleState {
    let mut a = WindowScaleState::new(2.);
    a.begin(scale(v));
    a.end();
    a
}
#[test]
fn testPercentIsClampedAndBadBackingFallsBackToOne() {
    for (v, t) in
        [(-100, 0.5), (10, 0.5), (100, 1.), (125, 1.25), (200, 2.), (500, 2.), (i64::MIN, 0.5), (i64::MAX, 2.)]
    {
        assert_eq!(scale(v).factor, t)
    }
    for b in [0., -1., f64::NAN, f64::INFINITY] {
        assert_eq!(InterfaceScale::new(100, b, Size::default()).backing, 1.)
    }
}
#[test]
fn testAutomaticFactorFollowsTheSmallerDisplaySide() {
    for (w, h, f) in [
        (0., 0., 1.),
        (1440., 900., 1.),
        (1584., 990., 1.1),
        (1800., 1125., 1.25),
        (2160., 1350., 1.5),
        (2520., 1575., 1.75),
        (2880., 1800., 2.),
        (5120., 900., 1.),
        (1920., 1200., 1.25),
    ] {
        assert_eq!(InterfaceScale::new(0, 2., s(w, h)).factor, f)
    }
}
#[test]
fn testLengthsSnapToDevicePixels() {
    let a = scale(125);
    assert_eq!((a.density(), a.pixel(), a.points(1.), a.viewport(s(100., 50.))), (2.5, 0.4, 1.5, s(80., 40.)));
    assert_eq!([0., -1., 0.5, 1.].map(|v| a.stroke(v)), [0., 0., 0.4, 1.2]);
    assert_eq!(scale(100).stroke(0.7), 0.7)
}
#[test]
fn testOnlyHairlineSlotsThinTheDivider() {
    let a = scale(200);
    let f = r(1., 2., 3., 4.);
    let t = s(0.5, 0.5);
    assert_eq!(a.divider(f, t, true), r(1., 2., 0.25, 4.));
    assert_eq!(a.divider(f, t, false), r(1., 2., 3., 0.25));
    for size in [Size::default(), s(0.6, 0.6)] {
        for v in [false, true] {
            assert_eq!(a.divider(f, size, v), f)
        }
    }
}
#[test]
fn testADividerIsEquallyThickOnEveryRow() {
    for (density, pixels) in [(1., 1.), (1.1, 1.), (1.25, 1.), (1.5, 1.), (1.75, 2.), (2., 2.), (2.25, 2.)] {
        let a = InterfaceScale { factor: 1., backing: density };
        assert_eq!(a.divider(r(21., 4., 300., 0.), s(1., 1.), false), r(21., 4., 300., 0.));
        assert_eq!(a.divider(r(21., 4., 300., 0.), s(0.4, 0.4), false), r(21., 4., 300., 1. / density));
        assert_eq!(a.divider(r(21., 4., 300., 1.), s(1., 1.), false), r(21., 4., 300., pixels / density));
        assert_eq!(a.divider(r(21., 4., 1., 300.), s(1., 1.), true), r(21., 4., pixels / density, 300.));
    }
}
#[test]
fn testFloorToScreenPixelsRoundsDown() {
    assert_eq!(floor_to_screen_pixels(2., 1.74), 1.5);
    assert_eq!(floor_to_screen_pixels(2., -0.1), -0.5);
    assert_eq!(floor_to_screen_pixels(1., 3.99), 3.);
    assert!(floor_to_screen_pixels(0., 3.).is_nan())
}
#[test]
fn testGeometryAndZoomMath() {
    assert_eq!(floor_pixels(10.75, 2.), 10.5);
    assert_eq!(content_frame(r(20., 40., 200., 100.), 2.), r(10., 20., 100., 50.));
    assert!(should_refocus(s(10., 10.), s(12., 10.)));
    assert!(!should_refocus(s(10., 10.), s(11., 10.)));
    assert_eq!(magnified_size(s(50.3, 25.4), 2., 2.), s(100.5, 50.5));
    assert_eq!(centered(s(200., 100.), s(100., 40.)), r(50., 30., 100., 40.));
    let a = s(100., 100.);
    let b = s(200., 200.);
    assert_eq!(smart_delta(s(400., 200.), a, 1.), 2.);
    assert_eq!(smart_delta(s(400., 200.), a, 2.5), -1.5);
    assert_eq!(clamped_magnify(1., -2., 1., 8.), 1.);
    assert_eq!(clamped_magnify(7., 5., 1., 8.), 8.);
    assert_eq!(clamped_origin(p(10., -300.), a, b, 1., true, true), p(0., -100.));
    assert_eq!(zoomed_origin(p(500., 500.), r(0., 0., 100., 100.), b, a, 1.), p(50., 50.));
    assert_eq!(wheel(1.05, -10., false, true), 1.)
}
#[test]
fn testTheMinimumFitsTheWindowAndItsScreen() {
    assert_eq!(clamped_minimum(s(400., 300.), s(500., 250.), s(600., 600.), s(350., 0.)), s(350., 250.))
}
#[test]
fn testAChangeStartsOnceAndReturnsTheOldScale() {
    let mut a = WindowScaleState::new(2.);
    assert_eq!(a.begin(scale(150)), Some(scale(100)));
    assert_eq!(a.metrics, scale(150));
    assert!(!a.follows_resize());
    assert_eq!(a.begin(scale(200)), None);
    assert_eq!(a.metrics, scale(150));
    a.end();
    assert!(a.follows_resize());
    assert!(!scaled(100).follows_resize())
}
#[test]
fn testTheMinimumIsSetOnlyWhenItChanges() {
    let mut a = WindowScaleState::new(1.);
    let f = |a: &mut WindowScaleState, w| a.take_minimum(s(w, 600.), s(5000., 5000.), s(1440., 900.));
    assert_eq!(f(&mut a, 800.), None);
    let m = s(400., 300.);
    a.set_minimum(m);
    assert_eq!(f(&mut a, 800.), Some(m));
    assert_eq!(f(&mut a, 800.), None);
    assert_eq!(f(&mut a, 350.), Some(s(350., 300.)));
    assert_eq!(f(&mut a, 800.), Some(m))
}
#[test]
fn testAResizeMeasuresFromTheLastViewport() {
    let mut a = scaled(200);
    let b = s(800., 600.);
    let c = s(1000., 600.);
    let q = s(500., 300.);
    let resize = |bounds, subviews_from| Resize { bounds, subviews_from };
    assert_eq!(a.resize(b, b, true, Some(b)), resize(Some(s(400., 300.)), Some(s(1200., 900.))));
    assert_eq!(a.resize(c, q, true, None), resize(None, Some(s(900., 600.))));
    assert_eq!(a.resize(c, q, true, None), resize(None, None));
    assert_eq!(a.resize(s(600., 600.), q, false, None), resize(Some(s(300., 300.)), None))
}
#[test]
fn testAnotherPassIsNeededWhenLayoutResizesTheRoot() {
    let mut a = scaled(200);
    let b = s(800., 600.);
    let c = s(820., 600.);
    a.resize(b, Size::default(), true, None);
    assert!(!a.needs_another_pass(b));
    assert!(a.needs_another_pass(c));
    assert!(!scaled(100).needs_another_pass(c))
}
#[test]
fn testLogicalViewportAndDevicePixels() {
    for backing in [1., 2.] {
        for percent in (50..=200).step_by(5) {
            let a = InterfaceScale::new(percent, backing, Size::default());
            assert!((a.viewport(s(800., 600.)).width * a.factor - 800.).abs() <= 0.0001);
            assert!((a.pixel() * a.density() - 1.).abs() <= 0.0001);
            assert_eq!(a.points(13.) * backing, (13. * backing * percent as f64 / 100.).round());
            assert!((a.stroke(1. / backing) * a.density() - 1.).abs() <= 0.0001);
            assert_eq!(a.points(-7.5), -a.points(7.5));
        }
    }
}

#[test]
fn scale_defaults_and_unchanged_window_updates() {
    let mut window = WindowScale::default();
    assert_eq!(window.percent(), 100);
    assert_eq!(window.set(100), None);
    assert_eq!(window.set(125), Some(125));
    assert_eq!(window.set(125), None);
    assert_eq!(window.percent(), 125);
    assert_eq!(ScreenScale::default().pixel(), 0.5);
    assert!(ScreenScale::default().supports_transparent_font_drawing(false));
    let unit = ScreenScale { backing: 1. };
    assert!(!unit.supports_transparent_font_drawing(false));
    assert!(unit.supports_transparent_font_drawing(true));
    assert!(ScreenScale::scroll_inverted(None));
    assert!(!ScreenScale::scroll_inverted(Some(false)));
}
