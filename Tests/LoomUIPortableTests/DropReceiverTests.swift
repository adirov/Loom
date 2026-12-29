import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class DropReceiverTests: XCTestCase {
    private struct Operation: OptionSet, Equatable {
        let rawValue: Int
        static let copy = Operation(rawValue: 1)
        static let link = Operation(rawValue: 2)
    }

    private struct Drag {
        var id = ""
        var files = ["/a"]
    }

    private final class Receiver: LoomDropReceiver {
        static var dropCopy: Operation { .copy }
        let runtime: LoomRustSession
        var dropSession: LoomDropSession?
        var hasDropInput = false
        var host: Operation?
        var input: Operation?
        var calls: [String] = []

        init() throws {
            runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
            state log = []
            HStack {
                Rect().frame(width: 40, height: 20).id("a").onDropHover { log = log + [hovering ? "in" : "out"] }.onDrop { log = log + ["drop"] }
                Rect().frame(width: 40, height: 20).id("b")
            }
            """, trust: .app), trust: .app))
            _ = runtime.flush()
        }

        var log: [String] { (runtime.value(of: "log")?.asList ?? []).map(\.text) }

        func dropContents(_ drag: Drag) -> LoomDropContents { LoomDropContents(kinds: drag.files.isEmpty ? 0 : DropKinds.files, files: drag.files) }
        func dropElement(under drag: Drag, where accepts: (Element) -> Bool) -> Element? {
            runtime.root.children.first { $0.style.id == drag.id && accepts($0) }
        }
        func hostDropOperation(_ drag: Drag) -> Operation? { host }
        func performHostDrop(_ drag: Drag) -> Bool? { host.map { _ in calls.append("host drop"); return true } }
        func inputDropOperation(_ drag: Drag) -> Operation? { input }
        func performInputDrop(_ drag: Drag) -> Bool? { input.map { _ in calls.append("input drop"); return false } }
        func endHostDrop() { calls.append("host end") }
        func endInputDrop() { calls.append("input end") }
        func relayoutDrop() { _ = runtime.flush() }
    }

    func testADragIsFollowedAndLandsOnItsElement() throws {
        let receiver = try Receiver()
        XCTAssertEqual(receiver.dropEntered(Drag(id: "b")), [])
        XCTAssertTrue(receiver.dropPrepared(Drag(id: "a")))
        XCTAssertEqual(receiver.dropMoved(Drag(id: "a")), .copy)
        XCTAssertTrue(receiver.dropPerformed(Drag(id: "a")))
        XCTAssertEqual(receiver.log, ["in", "drop", "out"])
        XCTAssertNil(receiver.dropSession)
        XCTAssertFalse(receiver.dropPerformed(Drag(id: "a")))
        XCTAssertFalse(receiver.dropPrepared(Drag(id: "a")))
    }

    func testLeavingEndsEveryPartOnce() throws {
        let receiver = try Receiver()
        XCTAssertEqual(receiver.dropEntered(Drag(id: "a")), .copy)
        receiver.dropEnded()
        receiver.dropEnded()
        XCTAssertEqual(receiver.log, ["in", "out"])
        XCTAssertEqual(receiver.calls, ["host end", "input end", "host end", "input end"])
        XCTAssertEqual(receiver.dropMoved(Drag(id: "a")), [])
    }

    func testTheHostComesBeforeTheInputAndBothBeforeTheDocument() throws {
        let receiver = try Receiver()
        receiver.input = .link
        XCTAssertEqual(receiver.dropEntered(Drag(id: "a")), .link)
        XCTAssertNil(receiver.dropSession)
        XCTAssertFalse(receiver.dropPerformed(Drag(id: "a")))
        XCTAssertEqual(receiver.calls, ["input drop", "input end"])
        receiver.host = []
        XCTAssertEqual(receiver.dropMoved(Drag(id: "a")), [])
        receiver.hasDropInput = true
        XCTAssertFalse(receiver.dropPrepared(Drag(id: "a")))
        receiver.host = nil
        XCTAssertTrue(receiver.dropPrepared(Drag(id: "a")))
        receiver.host = .copy
        XCTAssertTrue(receiver.dropPerformed(Drag(id: "a")))
        XCTAssertEqual(receiver.calls.last, "host drop")
        XCTAssertTrue(receiver.log.isEmpty)
    }

    func testANewDragEndsTheOneBefore() throws {
        let receiver = try Receiver()
        XCTAssertEqual(receiver.dropEntered(Drag(id: "a")), .copy)
        XCTAssertEqual(receiver.dropEntered(Drag(id: "a", files: [])), [])
        XCTAssertEqual(receiver.log, ["in", "out"])
    }
}
