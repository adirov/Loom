#![forbid(unsafe_code)]
#![allow(non_snake_case)]
use loom_motion::{Point, Rect, Size, menu::*};
fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn s(width: f64, height: f64) -> Size {
    Size { width, height }
}
fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}
const B: Rect = Rect::new(0., 0., 200., 100.);
const BODY: Rect = Rect::new(10., 5., 180., 90.);
const C: Rect = Rect::new(30., 20., 80., 40.);
const V: Rect = Rect::new(100., 50., 800., 600.);
const S: Size = Size { width: 240., height: 140. };
fn frame(x: f64, y: f64) -> Rect {
    Rect { origin: p(x, y), size: S }
}
#[test]
fn testPlainPanelFillsItsBounds() {
    let a = PanelLayout::new(B, None, None, false, false);
    assert_eq!([a.shape, a.backdrop, a.effect, a.content_host, a.content], [B; 5]);
    assert_eq!(a.hairline(), r(-0.5, -0.5, 201., 101.))
}
#[test]
fn testBodyMovesTheContentAndBackdropButKeepsTheOuterShape() {
    let a = PanelLayout::new(B, Some(BODY), None, false, false);
    assert_eq!([a.shape, a.backdrop, a.effect, a.content], [B, BODY, BODY, BODY])
}
#[test]
fn testGlassPlacesTheEffectAtTheClipOriginAndOffsetsHostedContent() {
    let a = PanelLayout::new(B, Some(BODY), Some(C), true, true);
    assert_eq!(
        [a.shape, a.backdrop, a.effect, a.content_host, a.content],
        [C, C, r(0., 0., 80., 40.), a.effect, r(-20., -15., 180., 90.)]
    );
    assert_eq!(PanelLayout::new(B, Some(BODY), Some(C), true, false).content, BODY)
}
#[test]
fn testCornerNeverExceedsHalfOfTheShorterSide() {
    assert_eq!([B, r(0., 0., 200., 10.), r(0., 0., 0., 10.)].map(|x| PanelLayout::corner(12., x)), [12., 5., 0.])
}
#[test]
fn testCollapsedBackdropBlocksHitsOutsideItWithoutAskingForTheMask() {
    for x in [29., 110.] {
        assert_eq!(hit(p(x, 30.), Some(BODY), Some(C), false, || unreachable!()), Hit::Panel)
    }
    let mut asked = 0;
    for (x, reveal, back, glass, y) in [
        (30., true, Some(C), false, Hit::Content),
        (30., false, Some(C), false, Hit::Panel),
        (29., false, Some(C), true, Hit::Siblings),
        (29., false, Some(BODY), false, Hit::Siblings),
        (29., true, None, false, Hit::Content),
    ] {
        assert_eq!(
            hit(p(x, 30.), Some(BODY), back, glass, || {
                asked += 1;
                reveal
            }),
            y
        )
    }
    assert_eq!(asked, 5)
}
#[test]
fn testSurfaceKeepsTheInsetAroundThePanelAndNeverGoesNegative() {
    assert_eq!(surface_size(s(120., 60.)), s(160., 100.));
    assert_eq!(panel_frame(s(160., 100.)), r(20., 20., 120., 60.));
    assert_eq!(panel_frame(s(30., 40.)), r(20., 20., 0., 0.))
}
#[test]
fn testTopPanelContentIsCenteredOnWholePointsAboveTheExtraSpace() {
    let f = r(300., 400., 101., 110.);
    assert_eq!(top_panel_content_frame(f, s(60., 70.), 40., false), r(20., 40., 60., 70.));
    assert_eq!(top_panel_content_frame(f, s(120., 70.), 0., false).min_x(), -10.)
}
#[test]
fn testHostCoversEveryFrameWithRoomForTheShadowOnWholePoints() {
    let m = r(100.25, 200.5, 160., 100.);
    assert_eq!(host_frame(&[]), None);
    assert_eq!(host_frame(&[m]), Some(r(60., 160., 241., 181.)));
    assert_eq!(host_frame(&[m, r(240., 150., 120., 80.)]), Some(r(60., 110., 340., 231.)))
}
#[test]
fn testRootFollowsTheTriggerOrTheLeadingEdgeOfTheButton() {
    let t = p(400., 400.);
    let b = Some(r(380., 380., 100., 30.));
    assert_eq!(root_frame(t, None, S, false, false), frame(382., 280.));
    assert_eq!(root_frame(t, b, S, false, false).origin, p(362., 255.));
    assert_eq!(root_frame(t, b, S, true, true).origin, p(258., 355.))
}
#[test]
fn testRootAdjustsToAnOffsetScreenButCanExtendAboveFullScreen() {
    let l = frame(90., 30.);
    let h = frame(800., 540.);
    for (a, rtl, full, q) in [
        (l, false, false, p(140., 50.)),
        (l, true, false, p(290., 50.)),
        (h, false, false, p(600., 510.)),
        (h, false, true, p(600., 540.)),
    ] {
        assert_eq!(adjusted(a, V, full, None, rtl).origin, q)
    }
}
#[test]
fn testSubmenuFlipsAtEitherEdgeAndOpensFromTheSideFacingItsParent() {
    for (rtl, x, y, z, w) in [(false, 670., 825., 475., 200.), (true, 110., -85., 290., 0.)] {
        let parent = r(x, 250., 220., 260.);
        let item = r(x + 20., 400., 180., 30.);
        let proposed = submenu_frame(item, s(160., 25.), S, rtl);
        assert_eq!(proposed.origin, p(y, 315.));
        let f = adjusted(proposed, V, false, Some(parent), rtl);
        assert_eq!(f.origin, p(z, 315.));
        assert_eq!(submenu_anchor(f, item, r(20., 20., 200., 100.)), p(w, 80.))
    }
}
#[test]
fn testAnchorUsesTheNearButtonEdgeOrClampsTheCursorToThePanel() {
    let a = |b| anchor(frame(200., 300.), p(100., 500.), b);
    assert_eq!(a(Some(r(260., 390., 40., 20.))), p(60., 70.));
    assert_eq!(a(Some(r(260., 330., 40., 20.))), p(60., 30.));
    assert_eq!(a(None), p(0., 100.))
}
#[test]
fn testTopPanelAlignsToTheVisibleOrOuterEdgeAndStaysInsideTheTopRightCorner() {
    let f = |outer| top_panel_frame(r(760., 350., 240., 300.), s(260., 70.), 40., outer);
    assert_eq!(f(false), r(760., 585., 260., 110.));
    assert_eq!(f(true), f(false).moved(20., 0.));
    assert_eq!(constrained(f(true), V, true).origin, p(640., 540.))
}
#[test]
fn testTopPanelAnchorSwitchesAtTheOverlapAndClampsToBothEdges() {
    let a = |x, y| top_panel_anchor(frame(200., 300.), r(250., y, 200., 80.), p(x, 420.));
    assert_eq!(a(240., 400.), Point::default());
    assert_eq!(a(480., 399.5), p(200., 80.));
    assert_eq!(a(300., 410.), p(50., 0.))
}
#[test]
fn testAppearanceOriginFlipsBeforeClampingAndUsesTheLayerAnchor() {
    for flip in [false, true] {
        assert_eq!(appearance_origin(p(220., 25.), B, p(0.25, 0.5), flip), p(150., if flip { 25. } else { -25. }))
    }
}
#[test]
fn testResizingKeepsTheTopLeftCornerAndAddsInsetsAroundTheContent() {
    assert_eq!(resized_frame(frame(-50., 300.), s(120., 180.)), r(-50., 220., 160., 220.))
}
#[test]
fn testOnlyTheResizedMenuIsRaisedToTheLowerScreenEdge() {
    for top in [false, true] {
        assert_eq!(constrained(frame(70., 20.), V, top).origin, p(100., if top { 20. } else { 50. }))
    }
}
#[test]
fn testConstrainedShrinksMenusWiderThanTheVisibleFrame() {
    let wide = r(100., 200., 900., S.height);
    assert_eq!(constrained(wide, V, false), r(100., 200., V.width(), S.height));
    assert_eq!(constrained(frame(200., 200.), V, false), frame(200., 200.))
}
#[test]
fn testSubmenuPlacementStaysInsideANarrowVisibleFrame() {
    let narrow = r(100., 50., 300., 600.);
    let reach = narrow.inset(-INSET, -INSET);
    for size in [S, s(500., 140.)] {
        let proposed = submenu_frame(r(270., 400., 80., 30.), s(80., 30.), size, false);
        let turned = adjusted(proposed, narrow, false, Some(r(250., 250., 120., 260.)), false);
        let frame = constrained(turned, reach, false);
        assert!(frame.min_x() >= reach.min_x() && frame.max_x() <= reach.max_x(), "{frame:?}")
    }
}
#[test]
fn testAMenuTurnsBackAtTheEdgeOfItsWindow() {
    assert_eq!(fit(40., 120., 400., 0.), 40.);
    assert_eq!(fit(350., 120., 400., 0.), 230.);
    assert_eq!(fit(80., 120., 150., 4.), 26.)
}
#[test]
fn testFlippedTopPanelContentCentersHorizontally() {
    assert_eq!(top_panel_content_frame(r(0., 0., 200., 110.), s(120., 40.), 30., true), r(40., 40., 120., 40.))
}
