import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class MediaScrollGeometryTests: XCTestCase {
    func testRaisedBoundsAndClipping() {
        let bounds = CGRect(x: 0, y: 0, width: 100, height: 80)
        let document = CGRect(x: 1, y: 2, width: 90, height: 20)
        XCTAssertEqual(LoomMediaScrollGeometry.raisedBounds(documentBounds: document, containerBounds: bounds),
                       CGRect(x: 1, y: 2, width: 90, height: 80))
        var geometry = LoomMediaScrollGeometry()
        geometry.clip(to: bounds)
        XCTAssertNil(geometry.visibleClipMask(in: bounds))
        geometry.clip(to: document)
        XCTAssertEqual(geometry.visibleClipMask(in: bounds), document)
        geometry.clip(to: bounds.offsetBy(dx: 120, dy: 0))
        XCTAssertEqual(geometry.visibleClipMask(in: bounds), .zero)
        XCTAssertTrue(LoomMediaScrollPolicy.pruneRaisedDecision(live: false, empty: true))
        XCTAssertFalse(LoomMediaScrollPolicy.pruneRaisedDecision(live: true, empty: true))
    }

    func testHostedViewUsesNearestVerticalScrollOnly() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("ScrollView { ScrollView { Rect() } }"))
        let inner = try XCTUnwrap(runtime.root.children.first)
        let child = try XCTUnwrap(inner.children.first)
        let vertical = LoomMediaScrollPolicy.container(for: child, mediaFollowsScroll: false, hostedViewsFollowScroll: true) { _ in (1, false, true) }
        XCTAssertTrue(vertical?.0 === inner)
        XCTAssertNil(LoomMediaScrollPolicy.container(for: child, mediaFollowsScroll: true, hostedViewsFollowScroll: true) { (1, $0 === inner, true) })
        XCTAssertNil(LoomMediaScrollPolicy.container(for: child, mediaFollowsScroll: true, hostedViewsFollowScroll: false) { _ in (1, false, true) })
    }
}
