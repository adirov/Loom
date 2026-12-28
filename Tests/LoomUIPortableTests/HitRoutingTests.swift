import LoomCompiler
@testable import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class HitRoutingTests: XCTestCase {
    private final class View {
        let name: String
        var children: [View] = []
        weak var parent: View?
        var takes = true
        var policy: LoomNativeHitPolicy?
        var isClipped = false
        var raisedOwner: View?

        init(_ name: String, _ children: [View] = []) {
            self.name = name
            self.children = children
            for child in children { child.parent = self }
        }

        func hit() -> View? { children.reversed().lazy.compactMap { $0.hit() }.first ?? (takes ? self : nil) }
    }

    private final class Host: LoomHitRoutingHost {
        let ownHit = View("host")
        var isHosted = true
        var isHidden = false
        var isHiddenOrHasHiddenAncestor = false
        var bounds = CGRect(x: 0, y: 0, width: 100, height: 100)
        var allowsHitTest: ((CGPoint) -> Bool)?
        var hitTestRegions: [CGRect]?
        var claimsHitBeforeSubviews: ((CGPoint) -> Bool)?
        var claimsUnhandledHit: ((CGPoint) -> Bool)?
        var passesThroughNonInteractive = false
        var passesThroughUnpainted = false
        var painted = CGRect.zero
        let button = Element(node: 0, kind: .button, scope: .empty)

        func hitsControl(at p: CGPoint) -> Bool { painted.contains(p) }
        func takesClick(at p: CGPoint) -> Bool { painted.contains(p) }
    }

    private func find(_ id: String, _ e: Element) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap { self.find(id, $0) }.first }

    private let native = View("native"), child = View("child")

    private func route(_ host: Host, _ x: CGFloat, overflowing: View? = nil, native: View? = nil) -> String? {
        host.routeHit(at: CGPoint(x: x, y: 10), overflowing: { overflowing }, native: { native })?.name
    }

    func testNativesComeAfterTheChildThatDrawsOutsideItsFrame() {
        let host = Host()
        XCTAssertEqual(route(host, 10, overflowing: child, native: native), "child")
        XCTAssertEqual(route(host, 10, native: native), "native")
        XCTAssertNil(route(host, 10))
        host.claimsUnhandledHit = { $0.x < 50 }
        XCTAssertEqual(route(host, 10), "host")
        XCTAssertNil(route(host, 60))
        host.isHosted = false
        XCTAssertNil(route(host, 10))
    }

    func testAFilterAndRegionsComeFirst() {
        let host = Host()
        host.claimsUnhandledHit = { _ in true }
        host.hitTestRegions = [CGRect(x: 20, y: 0, width: 10, height: 20)]
        XCTAssertEqual(route(host, 25, native: native), "native")
        XCTAssertEqual(route(host, 5, native: native), "host")
        host.isHidden = true
        XCTAssertNil(route(host, 25, native: native))
        XCTAssertNil(route(host, 5, native: native))
        host.isHidden = false
        host.allowsHitTest = { $0.x > 30 }
        XCTAssertNil(route(host, 25, native: native))
        XCTAssertNil(route(host, 5))
    }

    func testTheHostCanClaimAPointBeforeItsSubviews() {
        let host = Host()
        host.claimsHitBeforeSubviews = { $0.x < 50 || $0.x > 100 }
        XCTAssertEqual(route(host, 10, overflowing: child, native: native), "host")
        XCTAssertEqual(route(host, 60, native: native), "native")
        XCTAssertEqual(route(host, 120, native: native), "native")
        host.isHiddenOrHasHiddenAncestor = true
        XCTAssertEqual(route(host, 10, native: native), "native")
    }

    func testAnInteractiveOverlayTakesOnlyItsOwnControls() {
        let host = Host()
        host.passesThroughNonInteractive = true
        host.painted = CGRect(x: 0, y: 0, width: 200, height: 20)
        XCTAssertEqual(route(host, 10, overflowing: child, native: native), "host")
        XCTAssertNil(route(host, 120, native: native))
        host.painted = .zero
        XCTAssertNil(route(host, 10, native: native))
        host.claimsUnhandledHit = { _ in true }
        XCTAssertEqual(route(host, 10, native: native), "host")
        host.isHiddenOrHasHiddenAncestor = true
        XCTAssertNil(route(host, 10, native: native))
    }

    func testUnpaintedPointsPassThroughOnlyWhenTheHostWasHit() {
        let host = Host()
        host.passesThroughUnpainted = true
        host.painted = CGRect(x: 0, y: 0, width: 20, height: 20)
        XCTAssertEqual(route(host, 10, native: host.ownHit), "host")
        XCTAssertNil(route(host, 60, native: host.ownHit))
        XCTAssertEqual(route(host, 60, native: native), "native")
        host.claimsUnhandledHit = { _ in true }
        XCTAssertEqual(route(host, 60, native: host.ownHit), "host")
    }

    private func walk(_ root: View, rootHit: View?, owner: View? = nil) -> LoomNativeHitWalk<View> {
        LoomNativeHitWalk(root: root, rootHit: rootHit, owner: owner ?? root, parent: { $0.parent }, children: { $0.children },
                          passes: { view, isHitItself in view.policy?.passes(isHitItself: isHitItself, isClipped: view.isClipped) },
                          hit: { child, _ in child.hit() }, raisedHit: { $0.raisedOwner })
    }

    func testAPolicyDecidesWhichHitsPass() {
        for isHitItself in [true, false] {
            XCTAssertTrue(LoomNativeHitPolicy.none.passes(isHitItself: isHitItself, isClipped: false))
            XCTAssertEqual(LoomNativeHitPolicy.subviews.passes(isHitItself: isHitItself, isClipped: false), isHitItself)
            XCTAssertFalse(LoomNativeHitPolicy.view.passes(isHitItself: isHitItself, isClipped: false))
            XCTAssertTrue(LoomNativeHitPolicy.view.passes(isHitItself: isHitItself, isClipped: true))
        }
    }

    func testAHitFallsThroughNativesToTheNextViewBelow() {
        let button = View("button"), top = View("top", [button]), middle = View("middle"), bottom = View("bottom"), root = View("root", [bottom, middle, top])
        for view in [top, middle, bottom] { view.policy = .view }
        XCTAssertEqual(walk(root, rootHit: root).resolve(button)?.name, "button")
        top.policy = .subviews
        XCTAssertEqual(walk(root, rootHit: root).resolve(button)?.name, "button")
        XCTAssertEqual(walk(root, rootHit: root).resolve(top)?.name, "middle")
        top.policy = LoomNativeHitPolicy.none
        XCTAssertEqual(walk(root, rootHit: root).resolve(button)?.name, "middle")
        middle.isClipped = true
        XCTAssertEqual(walk(root, rootHit: root).resolve(button)?.name, "bottom")
        bottom.takes = false
        XCTAssertEqual(walk(root, rootHit: root).resolve(button)?.name, "root")
        XCTAssertNil(walk(root, rootHit: nil).resolve(button))
    }

    func testARaisedViewGivesTheHitToItsOwner() {
        let button = View("button"), raised = View("raised", [button]), below = View("below"), root = View("root", [below, raised]), owner = View("owner")
        button.policy = LoomNativeHitPolicy.none
        raised.raisedOwner = owner
        XCTAssertEqual(walk(root, rootHit: root, owner: owner).resolve(button)?.name, "owner")
        raised.raisedOwner = nil
        XCTAssertEqual(walk(root, rootHit: root, owner: owner).resolve(button)?.name, "below")
    }

    func testAWalkStopsAfterSixteenNatives() {
        func top(of count: Int) -> (root: View, top: View) {
            let views = (0 ... count).map { View("\($0)") }
            for view in views.dropFirst() { view.policy = LoomNativeHitPolicy.none }
            return (View("root", views), views[count])
        }
        let reached = top(of: 16), deeper = top(of: 17)
        XCTAssertEqual(walk(reached.root, rootHit: reached.root).resolve(reached.top)?.name, "0")
        XCTAssertNil(walk(deeper.root, rootHit: deeper.root).resolve(deeper.top))
    }

    func testAPointOutsideARoundedClipIsCut() throws {
        let rect = CGRect(x: 10, y: 20, width: 100, height: 60)
        XCTAssertTrue(LoomHitClip.contains(CGPoint(x: 10, y: 20), in: rect, radius: 0))
        XCTAssertFalse(LoomHitClip.contains(CGPoint(x: 12, y: 22), in: rect, radius: 20))
        XCTAssertTrue(LoomHitClip.contains(CGPoint(x: 17, y: 27), in: rect, radius: 20))
        XCTAssertTrue(LoomHitClip.contains(CGPoint(x: 11, y: 50), in: rect, radius: 500))
        XCTAssertFalse(LoomHitClip.contains(CGPoint(x: 108, y: 78), in: rect, radius: 500))
        XCTAssertFalse(LoomHitClip.contains(CGPoint(x: 60, y: 80.5), in: rect, radius: 20))

        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        ZStack {
            ZStack { Rect().frame(width: 5, height: 5).id("leaf") }.id("inner")
        }.cornerRadius(20).id("outer")
        """), measurer: ZeroTextMeasurer())
        _ = session.layout(in: CGSize(width: 100, height: 60))
        let leaf = try XCTUnwrap(find("leaf", session.runtime.root)), inner = try XCTUnwrap(find("inner", session.runtime.root)), outer = try XCTUnwrap(find("outer", session.runtime.root))
        let frames = [ObjectIdentifier(outer): rect, ObjectIdentifier(inner): CGRect(x: 10, y: 20, width: 10, height: 10)]
        func cuts(_ x: CGFloat, _ y: CGFloat, _ owners: [Element]) -> Bool {
            LoomHitClip.cuts(CGPoint(x: x, y: y), off: leaf, owners: owners.map { ObjectIdentifier($0) }) { frames[ObjectIdentifier($0)] }
        }
        XCTAssertFalse(cuts(500, 500, []))
        XCTAssertTrue(cuts(12, 22, [outer]))
        XCTAssertFalse(cuts(12, 22, [inner]))
        XCTAssertTrue(cuts(60, 50, [inner]))
        XCTAssertFalse(cuts(60, 50, [outer]))
        XCTAssertFalse(cuts(500, 500, [leaf]))
    }
}
