import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class StringOutputLimitTests: XCTestCase {
    private func runtime() throws -> LoomTestPage {
        return try testPage("""
        state output = nil
        on merge(items, separator) { output = join(items, separator) }
        on countItems(n, form) { output = plural(n, form) }
        on translate(template, text) { output = l10n(template, text) }
        Text("")
        """, trust: .app)
    }

    func testJoinCountsOnlyInsertedSeparators() throws {
        let runtime = try runtime()
        let limit = VM.stringLimit
        let full = String(repeating: "é", count: limit / 2)
        XCTAssertTrue(runtime.handle("merge", [.list([.string(full)]), .string("\r\n")]))
        XCTAssertEqual(runtime.value(of: "output")?.asString?.utf8.count, limit)
        let almost = String(full.dropLast())
        XCTAssertTrue(runtime.handle("merge", [.list([.string(almost), .string("")]), .string("\r\n")]))
        XCTAssertTrue(runtime.value(of: "output") == .string(almost + "\r\n"))
        XCTAssertTrue(runtime.handle("merge", [.list([.string(almost), .string("x")]), .string("\r\n")]))
        XCTAssertEqual(runtime.value(of: "output"), .null)
        XCTAssertTrue(runtime.handle("merge", [.list([.int(1), .int(2), .int(3)]), .string(" · ")]))
        XCTAssertEqual(runtime.value(of: "output"), .string("1 · 2 · 3"))
        XCTAssertTrue(runtime.handle("merge", [.list([]), .string("\r\n")]))
        XCTAssertEqual(runtime.value(of: "output"), .string(""))
    }

    func testPluralUsesRenderedCountLength() throws {
        let runtime = try runtime()
        let full = String(repeating: "x", count: VM.stringLimit - 2)
        XCTAssertTrue(runtime.handle("countItems", [.int(42), .string(full + "#")]))
        XCTAssertTrue(runtime.value(of: "output") == .string(full + "42"))
        XCTAssertTrue(runtime.handle("countItems", [.int(420), .string(full + "#")]))
        XCTAssertEqual(runtime.value(of: "output"), .null)
        XCTAssertTrue(runtime.handle("countItems", [.int(5), .string("# of #")]))
        XCTAssertEqual(runtime.value(of: "output"), .string("5 of 5"))
    }

    func testLocalizationAccountsForConsumedPlaceholders() throws {
        let runtime = try runtime()
        let full = String(repeating: "x", count: VM.stringLimit - 3)
        XCTAssertTrue(runtime.handle("translate", [.string(full + "{0}"), .string("end")]))
        XCTAssertTrue(runtime.value(of: "output") == .string(full + "end"))
        XCTAssertTrue(runtime.handle("translate", [.string(full + "{0}"), .string("over")]))
        XCTAssertEqual(runtime.value(of: "output"), .null)
        XCTAssertTrue(runtime.handle("translate", [.string("Ticket %@"), .string("42")]))
        XCTAssertEqual(runtime.value(of: "output"), .string("Ticket 42"))
    }
}
