import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class SearchTypingViewportTests: XCTestCase {
    static let source = """
    \(SearchTypingTests.searchPrelude)
    VStack(spacing: 0) {
        let q = lower(trim(query))
        let foundChats = filter(chats, c => matches(c.title, q) || matches(c.text, q))
        let foundMessages = filter(messages, m => matches(m.text, q))
        Text("\\(count(foundChats) + count(foundMessages))")
        ScrollView {
            List(spacing: 0) {
                for c, i in foundChats key "c\\(c.id)" {
                    if i == 0 { Text("CHATS").sticky() }
                    VStack(spacing: 2) {
                        Text(spans: marked(c.title, q)).lineLimit(1)
                        Text(spans: marked(c.text, q)).lineLimit(1)
                    }.padding(v: c.tall ? 18 : 7)
                }
                for m, i in foundMessages key "m\\(m.id)" {
                    if i == 0 { Text("MESSAGES").sticky() }
                    VStack(spacing: 2) {
                        Text(m.sender)
                        Text(spans: marked(m.text, q)).lineLimit(m.tall ? 3 : 1)
                    }.padding(v: 8)
                }
            }
        }.grow().id("results")
    }
    """

    static let size = CGSize(width: 520, height: 1360)

    func chats(_ n: Int) -> [Value] {
        (0..<n).map { i in
            .record([
                "id": .int(i),
                "title": .string(i % 17 == 0 ? "Station Hall \(i)" : "Chat \(i) plaza"),
                "text": .string(i % 11 == 0 ? "meet at the station" : "preview \(i) coffee"),
                "tall": .bool(i % 5 == 0),
            ])
        }
    }

    func messages(_ n: Int) -> [Value] {
        (0..<n).map { i in
            .record([
                "id": .int(i),
                "sender": .string("Sender \(i)"),
                "text": .string(i % 9 == 0 ? "station coffee \(i) with extra words that wrap" : "message \(i) later tonight"),
                "tall": .bool(i % 4 == 0),
            ])
        }
    }

    func make(query: String = "", chatCount: Int = 600, messageCount: Int = 1600, visibleRowsOnly: Bool = true) throws -> LoomLayoutSession {
        LoomLayoutSession(
            document: try LoomCompiler.compile(Self.source),
            state: [
                "query": .string(query),
                "chats": .list(chats(chatCount)),
                "messages": .list(messages(messageCount)),
            ],
            measurer: CountingTextMeasurer(),
            trust: .app,
            visibleRowsOnly: visibleRowsOnly
        )
    }

    func scroll(_ session: LoomLayoutSession) throws -> Element {
        var found: Element?
        session.runtime.root.forEachDescendant { if found == nil, $0.kind == .scroll { found = $0 } }
        return try XCTUnwrap(found)
    }

    func realized(_ session: LoomLayoutSession) -> Int {
        session.runtime.lazyForEaches.reduce(0) { $0 + $1.children.count }
    }

    func realizedKeys(_ session: LoomLayoutSession) -> Set<String> {
        var keys: Set<String> = []
        for fe in session.runtime.lazyForEaches {
            for row in fe.children {
                if case let .string(key) = row.key { keys.insert(key) }
            }
        }
        return keys
    }

    func visibleTexts(_ session: LoomLayoutSession) -> [String] {
        var texts: [String] = []
        session.runtime.root.forEachDescendant { element in
            guard element.kind == .text, element.frame.height > 0 else { return }
            var node: Element? = element
            var hidden = false
            while let current = node {
                if current.kind == .scroll {
                    let frame = element.frame.offsetBy(dx: -current.scrollOffset.x, dy: -current.scrollOffset.y)
                    if frame.maxY > 0, frame.minY < current.frame.height { texts.append(element.style.text) }
                    hidden = true
                    break
                }
                node = current.parent
            }
            if !hidden, element.frame.maxY > 0, element.frame.minY < Self.size.height {
                texts.append(element.style.text)
            }
        }
        return texts
    }

    func testEagerRuntimeBuildsTheFullResultSet() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(Self.source), initialState: [
            "query": .string(""),
            "chats": .list(chats(600)),
            "messages": .list(messages(1600)),
        ], lazy: false, trust: .app))
        _ = runtime.flush()
        XCTAssertGreaterThan(runtime.liveElements, 8_000)
        XCTAssertTrue(runtime.lazyForEaches.isEmpty)
    }

    func testKeystrokeRealizesOnlyTheVisibleWindow() throws {
        let session = try make()
        _ = session.layout(in: Self.size)
        let lists = session.runtime.lazyForEaches
        XCTAssertEqual(lists.map(\.rowCount), [600, 1600])
        XCTAssertLessThan(realized(session), 90)
        let chats = try XCTUnwrap(lists.first?.lazyRows)
        if chats.indices.contains(400) { XCTAssertNil(chats[400]) }
        else { XCTFail("Missing chat row 400") }
        XCTAssertNil(lists.last?.lazyRows?.last ?? nil)

        session.runtime.set("query", .string("s"))
        _ = session.layout(in: Self.size)
        XCTAssertLessThan(realized(session), 90)
        XCTAssertGreaterThan(realized(session), 8)
        let chatRows = session.runtime.lazyForEaches[0]
        if chatRows.rowCount > 300 {
            XCTAssertNil(chatRows.lazyRows?[300])
        }

        session.runtime.set("query", .string("station"))
        _ = session.layout(in: Self.size)
        XCTAssertLessThan(realized(session), 90)
        XCTAssertFalse(realizedKeys(session).isEmpty)
    }

    func testScrollingThenFilteringKeepsTheWindowBounded() throws {
        let session = try make()
        let scroller = try scroll(session)
        _ = session.layout(in: Self.size)
        scroller.scrollOffset.y = 8_000
        _ = session.layout(in: Self.size)
        XCTAssertLessThan(realized(session), 100)
        let measurer = try XCTUnwrap(session.engine.measurer as? CountingTextMeasurer)
        let before = measurer.calls
        session.runtime.set("query", .string("sta"))
        _ = session.layout(in: Self.size)
        XCTAssertLessThan(realized(session), 100)
        XCTAssertLessThan(measurer.calls - before, 220)
        XCTAssertGreaterThan(scroller.scrollOffset.y, 0)
    }

    func testScrollHeightStaysCloseToAFullLayout() throws {
        let lazy = try make()
        let full = try make(visibleRowsOnly: false)
        let lazyScroll = try scroll(lazy)
        let fullScroll = try scroll(full)
        _ = lazy.layout(in: Self.size)
        _ = full.layout(in: Self.size)
        XCTAssertGreaterThan(lazyScroll.contentSize.height, Self.size.height)
        XCTAssertEqual(lazyScroll.contentSize.height, fullScroll.contentSize.height, accuracy: fullScroll.contentSize.height * 0.2)
        lazy.runtime.set("query", .string("station"))
        full.runtime.set("query", .string("station"))
        _ = lazy.layout(in: Self.size)
        _ = full.layout(in: Self.size)
        XCTAssertGreaterThan(lazyScroll.contentSize.height, Self.size.height)
        XCTAssertEqual(lazyScroll.contentSize.height, fullScroll.contentSize.height, accuracy: max(80, fullScroll.contentSize.height * 0.2))
    }

    func testScrollingDownAfterFilteringBuildsLaterRows() throws {
        let session = try make()
        let scroller = try scroll(session)
        _ = session.layout(in: Self.size)
        session.runtime.set("query", .string("s"))
        _ = session.layout(in: Self.size)
        let firstKeys = realizedKeys(session)
        scroller.scrollOffset.y = min(scroller.maxScrollOffset, 6_000)
        _ = session.layout(in: Self.size)
        let laterKeys = realizedKeys(session)
        XCTAssertFalse(laterKeys.isEmpty)
        XCTAssertNotEqual(firstKeys, laterKeys)
        XCTAssertLessThan(realized(session), 100)
        XCTAssertGreaterThan(scroller.contentSize.height, scroller.frame.height)
    }

    func testEmptyResultsAndQueryReset() throws {
        let session = try make()
        let scroller = try scroll(session)
        _ = session.layout(in: Self.size)
        session.runtime.set("query", .string("zzzz-no-hit"))
        _ = session.layout(in: Self.size)
        XCTAssertEqual(session.runtime.lazyForEaches[0].rowCount, 0)
        XCTAssertEqual(session.runtime.lazyForEaches[1].rowCount, 0)
        XCTAssertEqual(realized(session), 0)
        XCTAssertEqual(scroller.contentSize.height, 0, accuracy: 1)

        session.runtime.set("query", .string(""))
        _ = session.layout(in: Self.size)
        XCTAssertEqual(session.runtime.lazyForEaches[0].rowCount, 600)
        XCTAssertEqual(session.runtime.lazyForEaches[1].rowCount, 1600)
        XCTAssertLessThan(realized(session), 90)
        XCTAssertGreaterThan(scroller.contentSize.height, 10_000)
        XCTAssertFalse(visibleTexts(session).isEmpty)
    }

    func testRapidTypingAndDeleting() throws {
        let session = try make()
        _ = session.layout(in: Self.size)
        for query in ["s", "st", "sta", "stat", "station", "stati", "st", "s", "", "m", "me", "meet", ""] {
            session.runtime.set("query", .string(query))
            _ = session.layout(in: Self.size)
            XCTAssertLessThan(realized(session), 90, query)
            if query != "zzzz" {
                XCTAssertGreaterThan(session.runtime.lazyForEaches.reduce(0) { $0 + $1.rowCount }, 0, query)
            }
        }
        XCTAssertEqual(session.runtime.lazyForEaches[0].rowCount, 600)
    }

    func testViewportResizeKeepsVisibleRowsAndHeight() throws {
        let session = try make()
        _ = session.layout(in: Self.size)
        session.runtime.set("query", .string("meet"))
        _ = session.layout(in: Self.size)
        let tall = realized(session)
        _ = session.layout(in: CGSize(width: 520, height: 640))
        XCTAssertLessThan(realized(session), 70)
        XCTAssertLessThanOrEqual(realized(session), tall + 8)
        _ = session.layout(in: Self.size)
        XCTAssertLessThan(realized(session), 90)
        XCTAssertGreaterThan(try scroll(session).contentSize.height, 400)
        XCTAssertFalse(visibleTexts(session).isEmpty)
    }

    func testVariableRowHeightsStayWindowed() throws {
        let session = try make()
        _ = session.layout(in: Self.size)
        let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
        let heights = rows.rowHeightList.filter { LoomRowGeometry.measured($0) }
        XCTAssertGreaterThan(Set(heights.map { Int($0.rounded()) }).count, 1)
        session.runtime.set("query", .string("plaza"))
        _ = session.layout(in: Self.size)
        XCTAssertLessThan(realized(session), 90)
        let last = try XCTUnwrap(rows.lazyRows?.indices.last)
        XCTAssertNil(rows.lazyRows?[last])
    }

    func testVisibleRowsMatchAFullLayoutAfterFiltering() throws {
        let lazy = try make()
        let full = try make(visibleRowsOnly: false)
        _ = lazy.layout(in: Self.size)
        _ = full.layout(in: Self.size)
        for query in ["", "s", "station", "meet", ""] {
            lazy.runtime.set("query", .string(query))
            full.runtime.set("query", .string(query))
            _ = lazy.layout(in: Self.size)
            _ = full.layout(in: Self.size)
            let lazyVisible = visibleTexts(lazy)
            let fullVisible = visibleTexts(full)
            XCTAssertFalse(lazyVisible.isEmpty, query)
            XCTAssertEqual(Array(lazyVisible.prefix(6)), Array(fullVisible.prefix(6)), query)
        }
    }

    func testKeystrokeMeasureWorkTracksTheViewport() throws {
        let session = try make()
        let measurer = try XCTUnwrap(session.engine.measurer as? CountingTextMeasurer)
        _ = session.layout(in: Self.size)
        let scroller = try scroll(session)
        scroller.scrollOffset.y = 4_000
        _ = session.layout(in: Self.size)
        scroller.scrollOffset.y = 0
        _ = session.layout(in: Self.size)
        var deltas: [Int] = []
        for query in ["s", "st", "sta", "station", ""] {
            let before = measurer.calls
            session.runtime.set("query", .string(query))
            _ = session.layout(in: Self.size)
            deltas.append(measurer.calls - before)
            XCTAssertLessThan(realized(session), 90, query)
        }
        XCTAssertLessThan(deltas.max() ?? 0, 220)
        XCTAssertGreaterThan(deltas.max() ?? 0, 10)
    }
}

private final class CountingTextMeasurer: TextMeasurer {
    var calls = 0
    func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
        calls += 1
        return FixedMeasurer().measureText(element, maxWidth: maxWidth)
    }
    func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
}
