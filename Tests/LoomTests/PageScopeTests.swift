import XCTest
@testable import LoomCore
import LoomCompiler
import LoomBridge

final class PageScopeTests: XCTestCase {
    func testHeadlessPageReadsTheUpdatedTreeAndCallsItsLibrary() throws {
        let libs = LoomLibraries([LoomLibrary(name: "api", summary: "", functions: [LoomFunction("save", ["value"], kind: .action, summary: "")])])
        var saved: [Value] = []
        libs.implementAction("api.save") { args, call in XCTAssertTrue(call.origin === self); saved += args }
        let doc = try LoomCompiler.compile("import api\nstate n = 1\nText(str(n)).id(\"label\")\non add() { n += 1; api.save(n) }", libraries: libs, trust: .app)
        XCTAssertNil(LoomHeadlessPage.start(document: doc, libraries: libs, trust: .app, defaultAwaitTimeout: 0))
        let page = try XCTUnwrap(LoomHeadlessPage.start(document: doc, initialState: ["n": 5], libraries: libs, trust: .app, defaultAwaitTimeout: 2))
        page.origin = self
        XCTAssertEqual(page.element("label")?.style.text, "5")
        XCTAssertTrue(page.handle("add"))
        XCTAssertEqual(page.element("label")?.style.text, "6")
        XCTAssertEqual(saved, [try XCTUnwrap(page.value(of: "n"))])
    }

    func testStepReadsTheFrameAfterAScheduledAction() throws {
        let page = LoomTestPage(document: try LoomCompiler.compile("state h = 10\nVStack { Rect().height(h).id(\"box\") }\non run() { after(2) { h = 20 } }"))
        let size = CGSize(width: 90, height: 40)
        XCTAssertTrue(page.step(in: size))
        XCTAssertTrue(page.handle("run"))
        XCTAssertTrue(page.step(by: 1, in: size))
        XCTAssertEqual(page.frame("box")?.height, 10)
        XCTAssertTrue(page.step(by: 1, in: size))
        XCTAssertEqual(page.frame("box")?.height, 20)
    }

    func testStandaloneActionsAndReadsUseOnePage() throws {
        let document = try LoomCompiler.compile("state n = 1\nRect().height(n)\non add() { n = n + 1 }")
        let runtime = LoomTestPage(document: document, trust: .app)
        let page = try XCTUnwrap(runtime.pageSession)
        XCTAssertNil(page.request([.string("present"), .int(0), .int(0), .bool(true)]))
        XCTAssertEqual(page.failure as? LoomPageFailure, .stale)
        XCTAssertNil(runtime.exceeded)
        XCTAssertTrue(runtime.handle("add"))
        XCTAssertEqual(page.read(0), .int(2))
        XCTAssertTrue(runtime.set(slot: 0, .int(3)))
        XCTAssertEqual(page.read(0), runtime.value(of: "n"))
    }

    func testMalformedEffectsDoNotPublishChanges() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("state n = 0\nRect()"), trust: .app)
        let page = try XCTUnwrap(runtime.pageSession)
        page.dirty = false
        var reader = LoomRustReader([0,0,0,0, 0,0,0,0,0,0,240,127, 1,0,0,0, 0,0,0,0, 1,0,0,0, 3])
        XCTAssertNil(page.deliver(&reader, nil, [], nil))
        XCTAssertEqual(page.failure as? LoomPageFailure, .invalid)
        var packet: [UInt8] = [0,0,0,0, 3, 4,0,0,0]
        XCTAssertFalse(page.acceptInput(&packet, events: []))
        XCTAssertEqual(packet, [0,0,0,0, 3, 4,0,0,0])
        XCTAssertFalse(page.dirty)
    }

    func testScopeBelongsToOneLivePage() throws {
        let document = try LoomCompiler.compile(#"VStack { Rect().frame(height: 10).id("label") Rect().frame(height: 10).id("label") }.id("stack")"#)
        let first = try XCTUnwrap(LoomHeadlessPage.start(document: document, trust: .app))
        let second = try XCTUnwrap(LoomHeadlessPage.start(document: document, trust: .app))
        XCTAssertTrue(first.pageSession?.render([.int(120), .int(80), .int(1), .int(1), .int(1), .int(0), .null, .int(0)], []) == true)
        let a = try XCTUnwrap(first.pageSession?.handle), b = try XCTUnwrap(second.pageSession?.handle)
        let current = try a.scope(), stack = try a.resolve(current, name: "stack")
        XCTAssertThrowsError(try a.observation([.string("frame"), .string("label")])) { XCTAssertEqual($0 as? LoomPageFailure, .ambiguous) }
        XCTAssertNil(first.pageSession?.request([.string("drawnFrame"), .string("gone")], observing: true))
        XCTAssertEqual(first.pageSession?.failure as? LoomPageFailure, .absent)
        XCTAssertTrue(try a.observation([.string("glideOwner")]).isEmpty)
        XCTAssertNotEqual(current.generation, try b.scope().generation)
        XCTAssertEqual(try a.resolve(stack).identity, stack.identity)
        XCTAssertThrowsError(try b.resolve(stack)) { XCTAssertEqual($0 as? LoomPageFailure, .stale) }
        XCTAssertThrowsError(try a.resolve(stack, name: "label")) { XCTAssertEqual($0 as? LoomPageFailure, .ambiguous) }
        XCTAssertThrowsError(try a.resolve(stack, name: "none")) { XCTAssertEqual($0 as? LoomPageFailure, .absent) }
        XCTAssertEqual(try a.present(current, success: false).presented, 0)
        XCTAssertThrowsError(try a.scope(presented: true)) { XCTAssertEqual($0 as? LoomPageFailure, .pending) }
        XCTAssertEqual(try a.present(current, success: true).presented, current.revision)
        XCTAssertEqual(try a.scope(presented: true).revision, current.revision)
    }
}
