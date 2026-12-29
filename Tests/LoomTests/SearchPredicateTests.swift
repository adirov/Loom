import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class SearchPredicateTests: XCTestCase {
    func testSimilarPredicatesKeepTheirOwnSemantics() throws {
        let station = row(1, "station gate", unread: true)
        let other = row(2, "elsewhere")
        let extra = row(3, "distant")
        let rows = [station, other, extra] + (4...7).map { row($0, "offline") }
        let cases: [(predicate: String, empty: [Value], station: [Value])] = [
            ("matches(r.text, q) && r.unread", [station], [station]),
            ("matches(r.text, q) || r.id == 3", rows, [station, extra]),
            ("!matches(r.text, q)", [], Array(rows.dropFirst())),
            ("excludes(r.text, q)", [], Array(rows.dropFirst())),
            ("matches(r.text, \"elsewhere\")", [other], [other]),
            ("matches(q, r.text)", [], []),
        ]

        for (predicate, empty, matching) in cases {
            let runtime = try makeRuntime(rows, action: """
            let q = lower(query)
            hits = filter(rows, r => \(predicate))
            """)
            search(runtime, "", expecting: empty, context: predicate)
            search(runtime, "station", expecting: matching, context: predicate)
        }
    }

    func testPredicateUsesTheCapturedQueryAfterAnotherLocal() throws {
        let station = row(1, "station entrance")
        let rows = [station, row(2, "coffee shop")]
        let runtime = try makeRuntime(rows, action: """
        let first = lower(alternate)
        let q = lower(query)
        hits = filter(rows, r => matches(r.text, q))
        otherHits = filter(rows, r => matches(r.text, first))
        """)

        search(runtime, "STATION", expecting: [station])
        XCTAssertEqual(runtime.value(of: "otherHits"), .list(rows))
    }

    func testChangingSearchFieldsKeepsAllMatches() throws {
        let both = row(1, "alpha harbor", author: "Alpine")
        let authorOnly = row(2, "subway", author: "Alpha")
        let runtime = try makeRuntime([both, authorOnly, row(3, "station"), row(4, "crossing")])

        search(runtime, "al", expecting: [both])
        search(runtime, "alp", expecting: [both, authorOnly], event: "byAuthor")
        search(runtime, "alp", expecting: [both])
        search(runtime, "alp", expecting: [both, authorOnly], event: "byAuthor")
    }

    func testQueryExtensionCanIntroduceNewGraphemeMatches() throws {
        let plain = row(1, "Cafe menu")
        let accented = row(2, "Cafe\u{301} menu")
        let cr = row(3, "Alpha\rOmega")
        let crlf = row(4, "Alpha\r\nOmega")
        let rows = [plain, accented, cr, crlf]
        let runtime = try makeRuntime(rows)

        search(runtime, "cafe", expecting: [plain])
        search(runtime, "cafe\u{301}", expecting: [accented])
        search(runtime, "alpha\r", expecting: [cr])
        search(runtime, "alpha\r\n", expecting: [crlf])
    }

    func testRepeatedSearchUsesCurrentContentAndRowOrder() throws {
        let first = row(1, "Docks west")
        let second = row(2, "Docks east")
        let other = row(3, "Market")
        let fillers = (4...7).map { row($0, "Harbor") }
        let runtime = try makeRuntime([first, other, second] + fillers)

        search(runtime, "doc", expecting: [first, second])
        runtime.set("rows", .list([second, other, first] + fillers))
        search(runtime, "doc", expecting: [second, first])

        let updated = row(3, "Docks central")
        let moved = row(1, "Market")
        runtime.set("rows", .list([updated, second, moved] + fillers))
        search(runtime, "docks", expecting: [updated, second])
    }

    private func makeRuntime(
        _ rows: [Value],
        action: String = """
        let q = lower(query)
        hits = filter(rows, r => matches(r.text, q))
        """
    ) throws -> LoomTestPage {
        let document = try LoomCompiler.compile("""
        state rows = []
        state query = ""
        state alternate = ""
        state hits = []
        state otherHits = []
        func matches(text, q) = q == "" || contains(lower(text), q)
        func excludes(text, q) = q != "" && !contains(lower(text), q)
        on run() {
            \(action)
        }
        on byAuthor() {
            let q = lower(query)
            hits = filter(rows, r => matches(r.author, q))
        }
        Text("x")
        """)
        return LoomTestPage(document: document, initialState: ["rows": .list(rows)], trust: .app)
    }

    private func row(_ id: Int, _ text: String, author: String = "", unread: Bool = false) -> Value {
        .record(["id": .int(id), "text": .string(text), "author": .string(author), "unread": .bool(unread)])
    }

    private func search(
        _ runtime: LoomTestPage,
        _ query: String,
        expecting rows: [Value],
        event: String = "run",
        context: String = "",
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        runtime.set("query", .string(query))
        XCTAssertTrue(runtime.handle(event), file: file, line: line)
        XCTAssertEqual(runtime.value(of: "hits"), .list(rows), "\(context) \(query.debugDescription)", file: file, line: line)
    }
}
