import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable @_spi(LoomTools) import LoomUI

final class PointerCensusTests: LoomUITestCase {
    static let behaviors = [
        "1. A pointer move over a document with no hover, cursor, link or selectable text looks nothing up, and the lookups come back as soon as an update adds such a view",
        "2. The same move delivered twice (the view's own tracking area and a host that forwards it) is handled once, and again after the document changed under a resting pointer",
        "3. Restyling a view that is already shown adds or drops its lookups, and a lookup stays while any view still needs it",
    ]

    private func makeView(_ source: String) throws -> LoomView {
        let frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        let window = makeWindow(frame: frame)
        let container = FlippedContainer(frame: frame)
        let view = LoomView(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: container.bounds, trust: .app)
        container.addSubview(view)
        window.contentView = container
        windows.append(window)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func move(_ view: LoomView, _ p: CGPoint, timestamp: TimeInterval) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(p, to: nil), modifierFlags: [],
            timestamp: timestamp, windowNumber: window.windowNumber, context: nil, eventNumber: 7, clickCount: 0, pressure: 0))
    }

    func testLookupsFollowWhatTheDocumentHolds() throws {
        let view = try makeView(Self.fixture("pointer-live-content"))
        XCTAssertEqual(view.pointerCensus, [], Self.behaviors[0])
        XCTAssertNil(view.elementCursor(at: CGPoint(x: 120, y: 110)), Self.behaviors[0])
        view.runtime.set("extras", .bool(true))
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [.cursor, .hoverColor, .selectableText], Self.behaviors[0])
        XCTAssertEqual(view.elementCursor(at: CGPoint(x: 120, y: 110)), .pointingHand, Self.behaviors[0])
        XCTAssertNil(view.elementCursor(at: CGPoint(x: 20, y: 20)), Self.behaviors[0])
        view.runtime.set("extras", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [], Self.behaviors[0])
        XCTAssertNil(view.elementCursor(at: CGPoint(x: 120, y: 110)), Self.behaviors[0])
    }

    func testPointerAndBusyChecksFollowRealizedRows() throws {
        let view = try makeView(Self.fixture("pointer-realized-busy"))
        let scroll = try XCTUnwrap(view.firstScroll())
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertNil(list.lazyRows?[400])
        XCTAssertEqual(view.pointerCensus, [])
        XCTAssertFalse(view.hasBusyElement)
        view.scroll(scroll, toOffset: 400 * 40, animated: false)
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        let row = try XCTUnwrap(list.lazyRows?[400])
        XCTAssertTrue(list.children.contains { $0 === row })
        XCTAssertEqual(view.pointerCensus, [.cursor])
        XCTAssertTrue(view.hasBusyElement)
        view.scroll(scroll, toOffset: 0, animated: false)
        view.runtime.unrealize(list, row: 400)
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertNil(list.lazyRows?[400])
        XCTAssertEqual(view.pointerCensus, [])
        XCTAssertFalse(view.hasBusyElement)
        view.scroll(scroll, toOffset: 400 * 40, animated: false)
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        let reused = try XCTUnwrap(list.lazyRows?[400])
        XCTAssertTrue(reused === row)
        XCTAssertEqual(view.pointerCensus, [.cursor])
        XCTAssertNil(view.elementCursor(at: CGPoint(x: 20, y: 20)), "a busy row takes no pointer")
        XCTAssertTrue(view.hasBusyElement)
    }

    func testEveryBehaviorIsFoundBesideBranchesThatCannotHoldIt() throws {
        let view = try makeView(Self.fixture("pointer-realized-behaviors"))
        view.runtime.set("tint", .string("#00ff00"))
        let expected: [(String, PointerCensus)] = [
            ("cursor", .cursor), ("hover", .hoverColor), ("markdown", .markupText), ("spans", .markupText), ("selectable", .selectableText), ("action", .textActions), ("slider", .cursor), ("", []),
        ]
        for (shown, census) in expected {
            view.runtime.set("shown", .string(shown))
            view.updateNow()
            XCTAssertEqual(view.pointerCensus, census, shown)
        }
        view.runtime.set("names", .list([]))
        view.runtime.set("shown", .string("cursor"))
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [])
        view.runtime.set("names", .list([.string("c")]))
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [.cursor])
    }

    func testARepeatedMoveIsHandledOnceUntilTheDocumentChanges() throws {
        let view = try makeView(Self.fixture("pointer-duplicate-hover"))
        let point = CGPoint(x: 50, y: 50)
        let first = try move(view, point, timestamp: 100)
        view.mouseMoved(with: first)
        view.mouseMoved(with: first)
        XCTAssertEqual(int(view, "enters"), 0, Self.behaviors[1])
        view.runtime.set("target", .bool(true))
        view.updateNow()
        view.mouseMoved(with: try move(view, point, timestamp: 100))
        XCTAssertEqual(int(view, "enters"), 1, Self.behaviors[1])
        view.mouseMoved(with: try move(view, point, timestamp: 100))
        XCTAssertEqual(int(view, "enters"), 1, Self.behaviors[1])
        view.mouseMoved(with: try move(view, CGPoint(x: 200, y: 150), timestamp: 101))
        view.mouseMoved(with: try move(view, point, timestamp: 102))
        XCTAssertEqual(int(view, "enters"), 2, Self.behaviors[1])
    }

    func testRestylesKeepTheCensusWhileAnyViewNeedsALookup() throws {
        let view = try makeView(Self.fixture("pointer-restyles"))
        XCTAssertEqual(view.pointerCensus, [], Self.behaviors[2])
        for (name, value) in [("hovers", Value.int(2)), ("pointer", .bool(true)), ("rich", .bool(true)), ("pick", .bool(true)), ("act", .bool(true))] {
            view.runtime.set(name, value)
        }
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [.hoverColor, .cursor, .markupText, .selectableText, .textActions], Self.behaviors[2])
        view.runtime.set("hovers", .int(1))
        view.runtime.set("rich", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [.hoverColor, .cursor, .selectableText, .textActions], Self.behaviors[2])
        for (name, value) in [("hovers", Value.int(0)), ("pointer", .bool(false)), ("pick", .bool(false)), ("act", .bool(false))] {
            view.runtime.set(name, value)
        }
        view.updateNow()
        XCTAssertEqual(view.pointerCensus, [], Self.behaviors[2])
    }
}
