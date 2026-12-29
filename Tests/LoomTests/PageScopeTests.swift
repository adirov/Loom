import XCTest
@testable import LoomCore
import LoomCompiler
import LoomBridge

final class PageScopeTests: XCTestCase {
    func testHeadlessPageReadsTheUpdatedTreeAndCallsItsLibrary() throws {
        let libs = LoomLibraries([LoomLibrary(name: "api", summary: "", functions: [LoomFunction("save", ["value"], kind: .action, summary: "")])])
        var saved: [Value] = []
        libs.implementAction("api.save") { args, _ in saved += args }
        let doc = try LoomCompiler.compile("import api\nstate n = 1\nText(str(n)).id(\"label\")\non add() { n += 1; api.save(n) }", libraries: libs, trust: .app)
        let page = LoomTestPage(document: doc, initialState: ["n": 5], libraries: libs, trust: .app)
        XCTAssertEqual(page.element("label")?.style.text, "5")
        XCTAssertTrue(page.handle("add"))
        XCTAssertEqual(page.element("label")?.style.text, "6")
        XCTAssertEqual(saved, [try XCTUnwrap(page.value(of: "n"))])
    }

    func testStandaloneActionsAndReadsUseOnePage() throws {
        let document = try LoomCompiler.compile("state n = 1\nRect().height(n)\non add() { n = n + 1 }")
        let runtime = LoomRuntime(document: document, trust: .app)
        let page = try XCTUnwrap(runtime.pageSession)
        XCTAssertTrue(runtime.handle("add"))
        XCTAssertEqual(page.read(0), .int(2))
        XCTAssertTrue(runtime.set(slot: 0, .int(3)))
        XCTAssertEqual(page.read(0), runtime.value(of: "n"))
    }

    func testMalformedEffectsDoNotPublishChanges() throws {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("state n = 0\nRect()"), trust: .app)
        let page = try XCTUnwrap(runtime.pageSession)
        page.dirty = false
        var reader = LoomRustReader([0,0,0,0, 0,0,0,0,0,0,240,127, 1,0,0,0, 0,0,0,0, 1,0,0,0, 3])
        XCTAssertNil(page.deliver(&reader, nil, [], nil))
        XCTAssertEqual(page.failure as? LoomPageFailure, .invalid)
        XCTAssertFalse(page.dirty)
    }

    func testScopeBelongsToOneLivePage() throws {
        let document = try LoomCompiler.compile(#"VStack { Rect().frame(height: 10).id("label") Rect().frame(height: 10).id("label") }.id("stack")"#)
        let first = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        let second = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        XCTAssertTrue(first.pageSession?.render([.int(120), .int(80), .int(1), .int(1), .int(1), .int(0), .null, .int(0)], []) == true)
        let a = try XCTUnwrap(first.pageSession?.handle), b = try XCTUnwrap(second.pageSession?.handle)
        let current = try a.scope(), stack = try a.resolve(current, name: "stack")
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
