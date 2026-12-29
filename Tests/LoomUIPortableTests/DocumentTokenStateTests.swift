import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class DocumentTokenStateTests: XCTestCase {
    private func compiled(_ slot: String?, _ initial: String = "null") throws -> Document {
        try LoomCompiler.compile("""
        \(slot.map { "meta tokensState = \"\($0)\"" } ?? "")
        state palette = \(initial)
        state other = "x"
        Text("a")
        """)
    }

    func testTheFirstThemeReadsTheGivenStateBeforeTheDocumentDefault() throws {
        let document = try compiled("palette", "\"day\"")
        XCTAssertEqual(LoomDocumentTokenState(document: document, initialState: [:]).value, .string("day"))
        XCTAssertEqual(LoomDocumentTokenState(document: document, initialState: ["palette": .string("night")]).value, .string("night"))
        XCTAssertNil(LoomDocumentTokenState(document: try compiled("missing"), initialState: [:]).value)
    }

    func testOnlyAChangeOfTheTokenSlotMakesTheThemeStale() throws {
        let document = try compiled("palette", "\"day\"")
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        var tokens = LoomDocumentTokenState(document: document, initialState: [:])
        XCTAssertFalse(tokens.isStale(in: runtime))
        runtime.set("other", .string("y"))
        XCTAssertFalse(tokens.isStale(in: runtime))
        runtime.set("palette", .string("night"))
        XCTAssertTrue(tokens.isStale(in: runtime))
        tokens.read(from: runtime)
        XCTAssertEqual(tokens.value, .string("night"))
        XCTAssertFalse(tokens.isStale(in: runtime))
    }

    func testADocumentWithoutATokenSlotIsNeverStale() throws {
        let document = try compiled(nil, "\"day\"")
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        var tokens = LoomDocumentTokenState(document: document, initialState: ["palette": .string("night")])
        XCTAssertNil(tokens.value)
        XCTAssertFalse(tokens.isStale(in: runtime))
        tokens.read(from: runtime)
        XCTAssertNil(tokens.value)
    }

    func testAReplacedDocumentIsComparedWithTheTokensThatAreApplied() throws {
        let first = try compiled("palette", "\"day\""), next = try compiled("other")
        var tokens = LoomDocumentTokenState(document: first, initialState: [:])
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: next, trust: .untrusted))
        tokens.follow(next)
        XCTAssertEqual(tokens.value, .string("day"))
        XCTAssertTrue(tokens.isStale(in: runtime))
        tokens.read(from: runtime)
        XCTAssertEqual(tokens.value, .string("x"))
        XCTAssertFalse(tokens.isStale(in: runtime))
    }
}
