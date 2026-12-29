import XCTest
import LoomCompiler
@testable import LoomCore

final class CorePerfOptimizationTests: XCTestCase {
    func testRichMarkdownAndSpansFastPathsPreserveOutput() {
        let samples = [
            "plain text without markers",
            "hello **bold** and *italic* and ~~strike~~ and ||spoiler||",
            "empty `` ticks then `code [not](link)` and [real](https://example.com)!",
            "unclosed *star and **double and ||pipe and ~~tilde",
            #"escaped \*star and \[bracket] and \\**bold**"#,
            "mix `a` `b` `` `c` and [label *i*](https://ex.com/(a))",
        ]
        for sample in samples {
            let direct = LoomRichMarkdown.parse(sample)
            let spans: Value = .list([
                .record(["text": .string("prefix ")]),
                .record(["text": .string(sample)]),
                .record(["text": .string(" suffix")]),
            ])
            let combined = LoomSpans.parse(spans, markdown: LoomRichMarkdown.mode, boldInk: nil)
            XCTAssertEqual(combined.string, "prefix " + direct.string + " suffix", sample)
        }
        let plainSpans: Value = .list([
            .record(["text": .string("one ")]),
            .record(["text": .string("two")]),
        ])
        let parsedPlain = LoomSpans.parse(plainSpans, markdown: LoomRichMarkdown.mode, boldInk: nil)
        XCTAssertEqual(parsedPlain.string, "one two")
        XCTAssertEqual(parsedPlain.runs.count, 2)
    }

    func testDetachedLazyGridRowsAreParkedAndReusedAfterFilter() throws {
        let source = """
        state items = []
        state query = ""
        VStack {
            let shown = filter(items, it => query == "" || contains(it.tags, query))
            ScrollView {
                LazyGrid(columns: 4, spacing: 4, cellHeight: 40) {
                    for it in shown key it.id {
                        ZStack { Text(it.title) }.background(it.premium ? "accent@0.1" : "clear").cornerRadius(10)
                    }
                }
            }
        }
        """
        let items: [Value] = (0..<24).map { i in
            .record([
                "id": .int(i),
                "title": .string("E\(i)"),
                "tags": .string(i % 2 == 0 ? "heart smile" : "rocket star"),
                "premium": .bool(i % 3 == 0),
            ])
        }
        let rt = try loomRuntime(source, state: ["items": .list(items)], trust: .app)
        let rows = try XCTUnwrap(rt.lazyForEaches.first)
        for i in 0..<24 { _ = rt.realize(rows, row: i) }
        _ = rt.flush()
        rt.set("query", .string("heart"))
        let first = rt.flush()
        XCTAssertEqual(rows.rowCount, 12)
        XCTAssertEqual(first.removed.count, 12)
        final class StubRenderObject {}
        let retained = StubRenderObject()
        first.removed[0].renderObject = retained
        let parkedCandidate = first.removed[1]
        rt.parkDetachedLazyRows(first.removed)

        rt.set("query", .string(""))
        let second = rt.flush()
        XCTAssertEqual(rows.rowCount, 24)
        XCTAssertTrue(second.removed.isEmpty)
        for i in 0..<24 { _ = rt.realize(rows, row: i) }
        _ = rt.flush()
        let texts = (0..<24).compactMap { rows.lazyRows?[$0]?.children.first?.children.first?.style.text }
        XCTAssertEqual(texts, (0..<24).map { "E\($0)" })
        XCTAssertTrue((0..<24).contains { rows.lazyRows?[$0] === parkedCandidate })
        XCTAssertFalse((0..<24).contains { rows.lazyRows?[$0] === first.removed[0] })
    }

    func testSearchASCIIAndMissBitmaskPreserveUnicodeMatches() throws {
        let source = """
        state items = []
        state query = ""
        state found = []
        on run() {
            found = filter(items, it => query == "" || contains(it.tags, query))
        }
        VStack {
            let shown = filter(items, it => query == "" || contains(it.tags, query))
            Text("\\(join(map(shown, it => "\\(it.id)"), ","))").id("out")
        }
        """
        let items: [Value] = [
            .record(["id": .int(0), "tags": .string("heart love smile")]),
            .record(["id": .int(1), "tags": .string("rocket star moon")]),
            .record(["id": .int(2), "tags": .string("привет мир ёлка")]),
            .record(["id": .int(3), "tags": .string("café chloé 🎉")]),
            .record(["id": .int(4), "tags": .string("fire flame spark")]),
            .record(["id": .int(5), "tags": .string("hello\r\nworld")]),
        ]
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), initialState: ["items": .list(items)], trust: .app))
        _ = rt.flush()
        func find(_ e: Element, _ id: String) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap { find($0, id) }.first }
        for q in ["", "h", "he", "heart", "r", "rocket", "star", "xyz", "привет", "ёлка", "café", "🎉", "spark", "z", "f", "fl", "flame", "world", "\r", "\n", ""] {
            rt.set("query", .string(q))
            XCTAssertTrue(rt.handle("run"))
            _ = rt.flush()
            let expectedIds = items.compactMap { item -> Int? in
                guard case let .record(r) = item, case let .string(s) = r["tags"], case let .int(id) = r["id"] else { return nil }
                let text = Array(s), part = Array(q)
                return text.indices.contains { text[$0...].starts(with: part) } ? id : nil
            }
            let gotIds = (rt.value(of: "found")?.asList ?? []).compactMap { item -> Int? in
                guard case let .record(r) = item else { return nil }
                return r["id"]?.asInt
            }
            XCTAssertEqual(gotIds, expectedIds, q)
            let expectedText = expectedIds.map(String.init).joined(separator: ",")
            XCTAssertEqual(try find(XCTUnwrap(rt.root), "out")?.style.text, expectedText, q)
        }
    }
}
