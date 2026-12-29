import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RowMotionLayersTests: XCTestCase {
    private final class Layer {
        var top: CGFloat?
        weak var parent: Layer?
        var children: [Layer] = []

        init(_ top: CGFloat? = 0, _ children: [Layer] = []) {
            self.top = top
            self.children = children
            for child in children { child.parent = self }
        }
    }

    private let motion = LoomRowInnerMotion<Layer>(children: { $0.children }, top: { $0.top })

    private func capture(_ frame: CGRect, drawn: [ObjectIdentifier: CGRect] = [:]) -> LoomRowCapture {
        LoomRowCapture(frame: frame, wasClipping: false, drawnFrames: drawn, nativeFrames: [:], inner: [:])
    }

    func testAnAnchorHoldsByItsRowOrByItsFirstKnownLayer() {
        let old = CGRect(x: 0, y: 50, width: 10, height: 10), target = CGRect(x: 0, y: 80, width: 10, height: 10)
        let fresh = Layer(0), detached = Layer(nil), known = Layer(95)
        let row = capture(old, drawn: [ObjectIdentifier(detached): old, ObjectIdentifier(known): CGRect(x: 0, y: 55, width: 5, height: 5)])
        let settled: (Layer) -> CGRect? = { $0.top.map { CGRect(x: 0, y: $0, width: 5, height: 5) } }
        XCTAssertEqual(row.heldShift(to: target, drawnBy: nil, settled: settled), -30)
        XCTAssertEqual(row.heldShift(to: target, drawnBy: [fresh, detached, known], settled: settled), -40)
        XCTAssertNil(row.heldShift(to: target, drawnBy: [fresh, detached], settled: settled))
        XCTAssertEqual(row.innerStart(of: known, from: old, to: target, settled: CGRect(x: 0, y: 95, width: 5, height: 5)), 55)
        XCTAssertEqual(row.innerStart(of: fresh, from: old, to: target, settled: CGRect(x: 0, y: 95, width: 5, height: 5)), 65)
    }

    func testADrawnPartSlidesByItsMiddleWhereSizesChange() {
        let old = CGRect(x: 10, y: 100, width: 40, height: 20), new = CGRect(x: 50, y: 160, width: 60, height: 80)
        for (resizes, grows, from, to) in [(false, false, CGPoint(x: 80, y: 100), CGPoint(x: 80, y: 160)), (true, false, CGPoint(x: 30, y: 100), CGPoint(x: 80, y: 160)), (true, true, CGPoint(x: 30, y: 110), CGPoint(x: 80, y: 200))] {
            let path = LoomRowCapture.drawnPath(from: old, to: new, resizes: resizes, grows: grows)
            XCTAssertEqual(path.from, from, "\(resizes) \(grows)")
            XCTAssertEqual(path.to, to, "\(resizes) \(grows)")
        }
    }

    func testAClipCoversTheRowFromItsTopEdge() {
        let row = CGRect(x: 10, y: 100, width: 50, height: 40)
        XCTAssertEqual(LoomRowCapture.clipRegion(of: row, height: 60, down: 1), CGRect(x: -40, y: 100, width: 150, height: 60))
        XCTAssertEqual(LoomRowCapture.clipRegion(of: row, height: 60, down: -1), CGRect(x: -40, y: 80, width: 150, height: 60))
        XCTAssertEqual(LoomRowCapture.clipRegion(of: row, height: 0, down: -1).minY, 140)
    }

    func testInnerLayersStayWhereTheyWereOnScreen() {
        let deep = Layer(140), moved = Layer(130, [deep]), close = Layer(110.4), new = Layer(150, [Layer(155)]), lost = Layer(nil, [Layer(1)])
        let root = Layer(100, [moved, close, new, lost])
        var tops: [ObjectIdentifier: CGFloat] = [:]
        tops[ObjectIdentifier(moved)] = 20
        tops[ObjectIdentifier(deep)] = 45
        tops[ObjectIdentifier(close)] = 10
        var settled: [(Layer, Layer, CGFloat)] = []
        motion.hold(root, start: 0, end: 100, captured: tops, movesItself: { _ in false }) { settled.append(($0, $1, $2)) }
        XCTAssertEqual(settled.map(\.2), [-10, 15, 0])
        XCTAssertTrue(settled[0].0 === moved && settled[0].1 === root)
        XCTAssertTrue(settled[1].0 === deep && settled[1].1 === moved)
        XCTAssertTrue(settled[2].0 === close)
        settled = []
        motion.hold(root, start: 0, end: 100, captured: tops, movesItself: { $0 === moved }) { settled.append(($0, $1, $2)) }
        XCTAssertEqual(settled.map(\.2), [15, 0])
        XCTAssertTrue(settled[0].0 === deep && settled[1].0 === close)
    }

    func testCaptureStopsAtItsDepthAndItsCount() {
        var chain = Layer(99)
        for top in (0 ..< 20).reversed() { chain = Layer(CGFloat(top), [chain]) }
        var tops: [ObjectIdentifier: CGFloat] = [:]
        motion.capture(chain, into: &tops)
        XCTAssertEqual(tops.values.sorted(), (1 ... 12).map { CGFloat($0) })
        tops = [:]
        motion.capture(Layer(0, [Layer(nil)] + (0 ..< 200).map { Layer(CGFloat($0)) }), into: &tops)
        XCTAssertEqual(tops.count, 160)
    }

    func testOnlyPositionTransformAndBoundsMoveALayer() {
        for path in ["position", "position.y", "transform.scale", "bounds", "bounds.size.height"] { XCTAssertTrue(LoomRowLayers.movesLayer(path), path) }
        for path in ["opacity", "boundsKey", "contents", ""] { XCTAssertFalse(LoomRowLayers.movesLayer(path), path) }
    }

    func testARowCollectsItsTopmostLayersAndTheHostedOnesOutsideThem() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        VStack {
            VStack { Rect().id("inside") Rect().id("lifted") }.id("card")
            Rect().id("hidden")
            Rect().id("loose")
            Media("a").id("own")
            Media("b").id("covered")
            Media("c").id("again")
        }
        """), trust: .app)
        let root = try XCTUnwrap(runtime.root)
        var elements: [String: Element] = [:]
        root.forEachDescendant { elements[$0.style.id] = $0 }
        let inside = Layer(), card = Layer(0, [inside]), lifted = Layer(), hidden = Layer(), loose = Layer(), own = Layer(), covered = Layer()
        let stage = Layer(0, [card, lifted, hidden, own])
        card.children.append(covered)
        covered.parent = card
        for (id, layer) in ["inside": inside, "card": card, "lifted": lifted, "hidden": hidden, "loose": loose] {
            let element = try XCTUnwrap(elements[id])
            element.renderObject = layer
            element.rendered = id != "hidden"
        }
        let drawn = LoomRowLayers.drawn(in: root, parent: \Layer.parent)
        XCTAssertEqual(drawn.map(ObjectIdentifier.init), [card, lifted].map(ObjectIdentifier.init))
        let hosts = ["own": own, "covered": covered, "again": own]
        let hosted = LoomRowLayers.hosted(in: root, outside: drawn, parent: \Layer.parent) { hosts[$0.style.id] }
        XCTAssertEqual(hosted.map(ObjectIdentifier.init), [ObjectIdentifier(own)])
        XCTAssertTrue(own.parent === stage)
    }

    func testANativeStartsWhereItWasUnlessItsRowEnters() {
        let native = Layer(), other = Layer(), place = CGRect(x: 4, y: 60, width: 8, height: 8)
        let row = LoomRowCapture(frame: CGRect(x: 0, y: 50, width: 40, height: 20), wasClipping: false, drawnFrames: [:], nativeFrames: [ObjectIdentifier(native): place], inner: [:])
        for entry in [.stays, [.stays, .fades]] as [LoomRowEntry] {
            XCTAssertEqual(entry.nativeStart(of: native, in: row), place)
            XCTAssertNil(entry.nativeStart(of: other, in: row))
            XCTAssertNil(entry.nativeStart(of: native, in: nil))
        }
        for entry in [[], .fades, .enters, [.stays, .enters]] as [LoomRowEntry] { XCTAssertNil(entry.nativeStart(of: native, in: row), "\(entry.rawValue)") }
    }

    func testAFollowKeepsShiftsOrReplacesItsTrack() throws {
        func step(_ current: LoomGlideTrail?, _ times: [TimeInterval], _ values: [CGFloat], base: CGFloat) -> LoomGlideTrail.Step {
            LoomGlideTrail.step(from: current, times: times, values: values, base: base) { $0 + 5 }
        }
        XCTAssertEqual(step(nil, [], [], base: 0), .stop)
        XCTAssertEqual(step(nil, [1, 2], [0, 0.01], base: 9), .stop)
        guard case let .install(trail) = step(nil, [10, 10.5, 12], [0, 20, 40], base: 100) else { return XCTFail("install") }
        XCTAssertEqual(trail.begin, 15)
        XCTAssertEqual(trail.span, 2)
        XCTAssertEqual(trail.keyTimes, [0, 0.25, 1])
        XCTAssertEqual(trail.positions, [100, 120, 140])
        XCTAssertEqual(step(trail, [10, 10.5, 12], [0, 20, 40.0005], base: 100), .keep)
        XCTAssertEqual(step(trail, [10, 10.5, 12], [-10, 10, 30], base: 110), .shift(-10, trail))
        XCTAssertEqual(step(trail, [10, 10.5, 12], [0, 0, 0], base: 100), .stop)
        for (times, values) in [([10, 10.6, 12], [0, 20, 40]), ([10, 10.5, 12], [0, 21, 40]), ([10, 12], [0, 40])] as [([TimeInterval], [CGFloat])] {
            guard case let .install(next) = step(trail, times, values, base: 100) else { return XCTFail("\(times) \(values)") }
            XCTAssertEqual(next.times, times)
        }
        guard case let .install(still) = step(nil, [3], [7], base: 0) else { return XCTFail("single") }
        XCTAssertEqual(still.span, 1.0 / 240)
        XCTAssertEqual(still.keyTimes, [0])
    }
}
