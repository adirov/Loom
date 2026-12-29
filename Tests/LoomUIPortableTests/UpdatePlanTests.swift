import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class UpdatePlanTests: XCTestCase {
    private var session: LoomLayoutSession!
    private let curve = LoomCurve(kind: .timing("easeIn"), duration: 0.3, delay: 0)

    private func update(_ source: String, _ name: String, _ value: Value) throws -> UpdateResult {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedTextMeasurer(text: CGSize(width: 40, height: 16)), visibleRowsOnly: true)
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200))
        settle(session.runtime.root)
        session.runtime.set(name, value)
        return session.runtime.flush()
    }

    private func settle(_ element: Element) {
        element.touched = false
        element.dirty = []
        element.children.forEach(settle)
    }

    private func change(_ result: UpdateResult = UpdateResult(), isForced: Bool = false, rowsChanged: Bool = false, fieldsChanged: Bool = false,
                        holdsStill: Bool = false, requested: Double? = nil) -> LoomUpdateChange {
        LoomUpdateChange(result, isForced: isForced, rowsChanged: rowsChanged, fieldsChanged: fieldsChanged, holdsStill: holdsStill, requested: requested, structuralDuration: 0.25)
    }

    func testAnUpdateIsEmptyOnlyWithoutAnyWork() {
        XCTAssertTrue(UpdateResult().isEmpty)
        var result = UpdateResult()
        result.animation = 1
        XCTAssertTrue(result.isEmpty)
        result.needsLayout = true
        XCTAssertFalse(result.isEmpty)
    }

    func testRemovedRowsAndNewChildrenAreStructural() throws {
        XCTAssertFalse(change().isStructural)
        XCTAssertTrue(change(rowsChanged: true).isStructural)
        let shown = try update("state open = false\nVStack { Rect() if open { Rect() } }", "open", .bool(true))
        XCTAssertTrue(change(shown).isStructural)
        XCTAssertFalse(change(shown, isForced: true, rowsChanged: true, fieldsChanged: true).isStructural)
        XCTAssertFalse(change(shown, isForced: true, fieldsChanged: true).grows)
        XCTAssertFalse(change(try update("state wide = 1\nRect().frame(width: wide)", "wide", .int(2))).isStructural)
    }

    func testTheAskedDurationWinsThenTheOneOfTheUpdate() {
        var animated = UpdateResult()
        animated.animation = 0.4
        XCTAssertEqual(change(animated, rowsChanged: true, requested: 0.1).duration, 0.1)
        XCTAssertEqual(change(animated, rowsChanged: true, requested: 0.001).duration, 0)
        XCTAssertEqual(change(animated, rowsChanged: true).duration, 0.4)
        XCTAssertEqual(change(rowsChanged: true).duration, 0.25)
        XCTAssertEqual(change(fieldsChanged: true).duration, 0.25)
        XCTAssertEqual(change().duration, 0)
        XCTAssertEqual(change(animated, rowsChanged: true, holdsStill: true, requested: 0.1).duration, 0)
    }

    func testAnUpdateWithoutACurveSlidesOnEaseOut() {
        XCTAssertEqual(LoomUpdateChange.curve(nil, duration: 0.4), LoomCurve(kind: .timing("easeOut"), duration: 0.4, delay: 0))
        XCTAssertEqual(LoomUpdateChange.curve(curve, duration: 0.4), curve)
    }
}
