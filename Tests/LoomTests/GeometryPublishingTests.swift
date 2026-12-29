import LoomCompiler
@testable import LoomCore
import XCTest

final class GeometryPublishingTests: XCTestCase {
    private func make(_ source: String, width: CGFloat = 100, rightToLeft: Bool = false) throws -> (LoomRustSession, () -> Void) {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(source))
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        engine.rightToLeft = rightToLeft
        let layout = {
            _ = runtime.flush()
            engine.placePage(runtime, in: CGSize(width: width, height: 60))
        }
        layout()
        return (runtime, layout)
    }

    private func field(_ runtime: LoomRustSession, _ state: String, _ name: String) -> Double? {
        guard case let .record(record)? = runtime.value(of: state) else { return nil }
        return record[name]?.asDouble
    }

    func testHorizontalOffsetsStartAtTheLeadingEdgeInBothDirections() throws {
        let source = """
        state offset = -1
        state box = null
        ScrollView(.horizontal, offset: $offset) { Rect().frame(width: 300, height: 10) }.frame(width: 100, height: 10).geometry($box)
        """
        for rightToLeft in [false, true] {
            let (runtime, _) = try make(source, rightToLeft: rightToLeft)
            let scroll = try XCTUnwrap(runtime.geometryTargets.first?.element)
            for leading: CGFloat in [0, 30, 200] {
                scroll.scrollOffset.x = rightToLeft ? 200 - leading : leading
                XCTAssertTrue(runtime.publishGeometry(scrolled: scroll))
                XCTAssertEqual(runtime.value(of: "offset")?.asDouble, Double(leading), "right to left \(rightToLeft)")
                XCTAssertEqual(field(runtime, "box", "x"), Double(leading), "right to left \(rightToLeft)")
                XCTAssertEqual(field(runtime, "box", "fromTrailing"), Double(200 - leading), "right to left \(rightToLeft)")
            }
            XCTAssertFalse(runtime.publishGeometry(scrolled: scroll))
        }
    }

    func testAnAlternativeThatDoesNotFitPublishesNothing() throws {
        let (runtime, _) = try make("""
        state wide = null
        state narrow = null
        ViewThatFits { Rect().frame(width: 200, height: 10).geometry($wide); Rect().frame(width: 50, height: 10).geometry($narrow) }
        """)
        XCTAssertTrue(runtime.publishGeometry())
        XCTAssertEqual(runtime.value(of: "wide"), .null)
        XCTAssertEqual(field(runtime, "narrow", "width"), 50)
    }

    func testChangeHandlersReceiveThePublishedFrame() throws {
        let (runtime, _) = try make("""
        state box = null
        state seen = []
        VStack(alignment: .leading) { Rect().frame(width: 40, height: 20).geometry($box).onChange { seen.append(newValue) }; Spacer() }.padding(leading: 7, top: 5).fillWidth().fillHeight()
        """)
        let expected = Value.record(["height": 20, "rootX": 7, "rootY": 5, "width": 40])
        XCTAssertTrue(runtime.publishGeometry())
        XCTAssertEqual(runtime.value(of: "box"), expected)
        XCTAssertEqual(runtime.value(of: "seen"), .list([expected]))
        XCTAssertFalse(runtime.publishGeometry())
    }

    func testAScrollViewHandsItsHandlerTheExtentsUnlessItsOffsetIsBound() throws {
        for bound in [false, true] {
            let (runtime, _) = try make("""
            state y = -1
            state box = null
            state seen = null
            ScrollView(\(bound ? "offset: $y" : ".vertical")) { Rect().frame(width: 100, height: 300) }.frame(width: 100, height: 100).geometry($box).onChange { seen = newValue }
            """)
            let scroll = try XCTUnwrap(runtime.geometryTargets.first?.element)
            for y in [0, 100] {
                scroll.scrollOffset.y = CGFloat(y)
                XCTAssertTrue(runtime.publishGeometry(scrolled: scroll))
                XCTAssertEqual(field(runtime, "box", "y"), Double(y))
                XCTAssertEqual(runtime.value(of: "seen"), bound ? .int(y) : runtime.value(of: "box"))
            }
        }
    }

    func testAViewInAHiddenOrRemovedContainerPublishesNothing() throws {
        let view = "Rect().frame(width: 40, height: 20).geometry($box).onChange { changes += 1 }"
        for container in ["VStack { \(view) }.hidden(!shown)", "VStack { if shown { VStack { \(view) }.transition(.fade) } }"] {
            let (runtime, layout) = try make("""
            state shown = false
            state box = null
            state changes = 0
            VStack(alignment: .leading) { Rect().frame(width: 40, height: 50); \(container); Spacer() }.padding(leading: 7, top: 5).fillWidth().fillHeight()
            """)
            for (shown, box, changes) in [(false, Value.null, 0), (true, ["height": 20, "rootX": 7, "rootY": 63, "width": 40], 1), (false, ["height": 20, "rootX": 7, "rootY": 63, "width": 40], 1)] {
                runtime.set("shown", .bool(shown))
                layout()
                XCTAssertEqual(runtime.publishGeometry(), shown, container)
                XCTAssertEqual(runtime.value(of: "box"), box, container)
                XCTAssertEqual(runtime.value(of: "changes"), .int(changes), container)
            }
        }
    }

    private func publish(_ steps: [(width: Int, feedback: LoomGeometryFeedback, publishes: Bool, seen: Double)]) throws {
        let (runtime, layout) = try make("""
        state box = null
        state width = 50
        VStack { Rect().frame(width: width, height: 10).geometry($box) }
        """)
        for step in steps {
            runtime.set("width", .int(step.width))
            layout()
            XCTAssertEqual(runtime.publishGeometry(feedback: step.feedback), step.publishes)
            XCTAssertEqual(field(runtime, "box", "width"), step.seen)
        }
    }

    func testAReturnToThePreviousFrameWaitsForTheHoldTime() throws {
        let at = { LoomGeometryFeedback.heldFor(seconds: 0.25, now: $0) }
        try publish([(50, at(1), true, 50), (80, at(1.1), true, 80), (50, at(1.2), false, 80), (50, at(1.4), true, 50)])
    }

    func testAReturnToThePreviousFrameWaitsUntilTheLayoutSettles() throws {
        let held = LoomGeometryFeedback.heldUntilSettled
        try publish([(50, held, true, 50), (80, held, true, 80), (50, held, false, 80), (80, held, false, 80), (50, held, true, 50)])
    }
}
