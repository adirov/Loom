import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HostedClipPlanTests: XCTestCase {
    private let frame = CGRect(x: 100, y: 50, width: 40, height: 20)

    private func plan(flipsY: Bool = false, overflows: Bool = false) -> HostedClipPlan {
        HostedClipPlan(frame: frame, flipsY: flipsY, overflows: overflows)
    }

    func testClippingViewsAndHorizontalViewportsClip() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        VStack {
            ZStack {}.id("clip").clip()
            ZStack {}.id("plain")
            ScrollView(.horizontal) { Rect() }.id("strip")
            Pager(selection: 0) { Rect() }.id("pager")
        }
        """), trust: .app)
        var found: [String: Element] = [:]
        runtime.root.forEachDescendant { if !$0.style.id.isEmpty { found[$0.style.id] = $0 } }
        func clip(_ id: String, _ viewports: Bool) throws -> HostedClipPlan.Clip? { HostedClipPlan.clip(of: try XCTUnwrap(found[id], id), viewports: viewports) }
        XCTAssertEqual(try clip("clip", false), .bounds)
        XCTAssertEqual(try clip("clip", true), .bounds)
        XCTAssertNil(try clip("plain", true))
        XCTAssertNotEqual(try clip("strip", false), .viewport)
        XCTAssertEqual(try clip("strip", true), .viewport)
        XCTAssertNotEqual(try clip("pager", true), .viewport)
    }

    func testTheRadiusStopsAtHalfOfTheShortSide() {
        let size = CGSize(width: 30, height: 12)
        XCTAssertEqual(HostedClipPlan.radius(4, in: size, unlimited: false), 4)
        XCTAssertEqual(HostedClipPlan.radius(40, in: size, unlimited: false), 6)
        XCTAssertEqual(HostedClipPlan.radius(40, in: size, unlimited: true), 40)
    }

    func testAViewInsideTheRoundedBoundsNeedsNoClip() {
        var inside = plan()
        XCTAssertNil(inside.addBounds(frame.insetBy(dx: -8, dy: 0), radius: 8, uniform: true, continuous: false))
        XCTAssertNil(inside.addBounds(frame.insetBy(dx: 0, dy: -8), radius: 8, uniform: true, continuous: false))
        XCTAssertNotNil(inside.addBounds(frame.insetBy(dx: -4, dy: -4), radius: 8, uniform: true, continuous: false), "it reaches into a corner")
        XCTAssertNotNil(inside.addBounds(frame.insetBy(dx: 1, dy: 0), radius: 0, uniform: true, continuous: false))
        var overflowing = plan(overflows: true)
        XCTAssertNotNil(overflowing.addBounds(frame.insetBy(dx: -50, dy: -50), radius: 0, uniform: true, continuous: false))
    }

    func testTheClipIsInTheCoordinatesOfTheView() {
        let rect = CGRect(x: 90, y: 45, width: 30, height: 10)
        var down = plan(), up = plan(flipsY: true)
        XCTAssertEqual(down.addBounds(rect, radius: 0, uniform: true, continuous: false), CGRect(x: -10, y: -5, width: 30, height: 10))
        XCTAssertEqual(up.addBounds(rect, radius: 0, uniform: true, continuous: false), CGRect(x: -10, y: 15, width: 30, height: 10))
        XCTAssertEqual(down.place(rect).origin, CGPoint(x: -10, y: -5))
        XCTAssertEqual(down.place(rect).scaleY, 1)
        XCTAssertEqual(up.place(rect).origin, CGPoint(x: -10, y: 25))
        XCTAssertEqual(up.place(rect).scaleY, -1)
    }

    func testALayerWithTheSameCornersNeedsNoMask() {
        func drawn(_ rect: CGRect, radius: CGFloat = 6, uniform: Bool = true, overflows: Bool = false, extraPath: Bool = false, layer: CGFloat = 6) -> Bool {
            var plan = plan(overflows: overflows)
            _ = plan.addBounds(rect, radius: radius, uniform: uniform, continuous: false)
            if extraPath { plan.addPath() }
            return plan.isDrawn(byCornerRadius: layer)
        }
        XCTAssertTrue(drawn(frame))
        XCTAssertTrue(drawn(frame.offsetBy(dx: 0.4, dy: 0), layer: 6.4))
        XCTAssertFalse(drawn(frame, layer: 7))
        XCTAssertFalse(drawn(frame.offsetBy(dx: 1, dy: 0)))
        XCTAssertFalse(drawn(frame, uniform: false))
        XCTAssertFalse(drawn(frame, overflows: true))
        XCTAssertFalse(drawn(frame, extraPath: true))
        XCTAssertFalse(plan().isDrawn(byCornerRadius: 0))
    }

    func testOnlyASingleSmoothClipOfAnOverflowingViewIsAContinuousShape() {
        func shape(overflows: Bool = true, radius: CGFloat = 6, uniform: Bool = true, continuous: Bool = true, before: Bool = false, after: Bool = false) -> HostedClipPlan.Shape? {
            var plan = plan(overflows: overflows)
            if before { plan.addPath() }
            _ = plan.addBounds(frame, radius: radius, uniform: uniform, continuous: continuous)
            if after { plan.addPath() }
            return plan.continuous
        }
        XCTAssertEqual(shape(), HostedClipPlan.Shape(rect: CGRect(origin: .zero, size: frame.size), radius: 6))
        for other in [shape(overflows: false), shape(radius: 0), shape(uniform: false), shape(continuous: false), shape(before: true), shape(after: true)] { XCTAssertNil(other) }
    }
}
