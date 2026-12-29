import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LiveResizeStackTests: XCTestCase {
    typealias Fuzz = RelayoutFuzzTests

    static let page = """
    state rows = []
    state wide = false
    ScrollView {
        VStack(spacing: 4) {
            Text("Header that wraps when the window gets narrow enough").padding(8)
            for r in rows key r.id {
                HStack(spacing: 10) {
                    ZStack {
                        Circle().frame(width: 40, height: 40)
                        Text(r.initials)
                    }
                    VStack(spacing: 2, align: .leading) {
                        HStack {
                            Text(r.name).lineLimit(1)
                            Spacer()
                            Text(r.time)
                        }
                        Text(r.body).lineLimit(wide ? 0 : 2)
                    }
                }
                .padding(h: 10, v: 6)
                .margin(r.id % 5 == 0 ? 2 : 0)
            }
        }
    }
    """

    static func rows(_ n: Int) -> Value {
        .list((0..<n).map { i in
            let body = i % 3 == 0 ? "Photo" : "See you at \(i % 12 + 1) tomorrow and bring the \(i % 4 == 0 ? "slides from the long meeting" : "notes") please"
            return .record(["id": .int(i), "initials": .string(i % 2 == 0 ? "AB" : "C"), "name": .string(i % 7 == 0 ? "Dmitri Ivanova" : "Anna Lopez"), "time": .string(i % 5 == 0 ? "now" : "12:\(10 + i % 50)"), "body": .string(body)])
        })
    }

    struct Page {
        let session: LoomLayoutSession
        var engine: LoomHostLayout { session.engine }

        init(rows: Int) throws {
            let document = try LoomCompiler.compile(LiveResizeStackTests.page)
            session = LoomLayoutSession(document: document, state: ["rows": LiveResizeStackTests.rows(rows)], measurer: Fuzz.Measurer(), visibleRowsOnly: true)
        }

        var scroll: Element {
            var found: Element?
            func walk(_ e: Element) { if e.kind == .scroll, found == nil { found = e }; e.children.forEach(walk) }
            walk(session.runtime.root)
            return found!
        }

        func layout(_ size: CGSize) {
            _ = session.runtime.flush()
            engine.placePage(session.runtime, in: size, realizedRowsOnly: true)
            settle(session.runtime.root)
        }

        func shot() -> Fuzz.Shot {
            var out = Fuzz.Shot()
            Fuzz.shot(session.runtime.root, &out)
            return out
        }
    }

    static let widths: [CGFloat] = [320, 301, 287.5, 260, 333, 410, 520, 515, 290, 240, 377, 460]

    func testVisibleOnlyResizeOfAStackPageEndsLikeAFullLayout() throws {
        let live = try Page(rows: 300)
        let full = try Page(rows: 300)
        let height: CGFloat = 600
        live.layout(CGSize(width: 360, height: height))
        full.layout(CGSize(width: 360, height: height))
        let measures = (live: live.engine.measureCount, full: full.engine.measureCount)
        live.engine.visibleResizeOnly = true
        for w in LiveResizeStackTests.widths {
            live.layout(CGSize(width: w, height: height))
            full.layout(CGSize(width: w, height: height))
        }
        XCTAssertTrue(live.engine.hasDeferredResize)
        XCTAssertLessThan((live.engine.measureCount - measures.live) * 5, full.engine.measureCount - measures.full)
        live.engine.visibleResizeOnly = false
        XCTAssertTrue(live.engine.takeDeferredResize())
        live.layout(CGSize(width: LiveResizeStackTests.widths.last!, height: height))
        XCTAssertEqual(live.shot(), full.shot())
        XCTAssertEqual(live.scroll.scrollOffset, full.scroll.scrollOffset)
    }

    func testListsAreAsTallAsTheirRowsAfterALiveResize() throws {
        let long = "\"See you tomorrow and bring the slides from the long meeting please\""
        let row = "Text(i % 3 == 0 ? \"Photo\" : \(long))"
        for list in ["List(spacing: 4) { for i in range(6) key i { \(row).padding(8) } }",
                     "List { \(Array(repeating: "Text(\(long)).padding(8)", count: 8).joined(separator: "; ")) }",
                     "LazyGrid(columns: 2) { for i in range(8) key i { \(row) } }"] {
            let document = try LoomCompiler.compile("""
            ScrollView { Text("Header that wraps when the window gets narrow enough, and then the list moves down").padding(8); \(list) }
            """)
            for (first, last) in [(160, 600), (600, 160)] as [(CGFloat, CGFloat)] {
                let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
                for rows in runtime.lazyForEaches {
                    for index in 0..<rows.rowCount { XCTAssertNotNil(runtime.realize(rows, row: index)) }
                }
                let engine = LoomHostLayout(measurer: Fuzz.Measurer())
                engine.resizeMargin = 0
                engine.placePage(runtime, in: CGSize(width: first, height: 200), realizedRowsOnly: true)
                engine.visibleResizeOnly = true
                engine.placePage(runtime, in: CGSize(width: last, height: 200), realizedRowsOnly: true)
                engine.visibleResizeOnly = false
                if engine.takeDeferredResize() { engine.placePage(runtime, in: CGSize(width: last, height: 200), realizedRowsOnly: true) }
                let height = runtime.root.contentSize.height
                runtime.root.invalidateSubtreeLayout()
                engine.placePage(runtime, in: CGSize(width: last, height: 200), realizedRowsOnly: true)
                XCTAssertEqual(height, runtime.root.contentSize.height, "\(list) from \(first) to \(last)")
            }
        }
    }

    func testEndOfLiveResizeKeepsTheFirstVisibleRowInPlace() throws {
        let live = try Page(rows: 300)
        let full = try Page(rows: 300)
        let height: CGFloat = 600
        live.layout(CGSize(width: 360, height: height))
        full.layout(CGSize(width: 360, height: height))
        live.scroll.scrollOffset.y = 4321
        full.scroll.scrollOffset.y = 4321
        live.engine.visibleResizeOnly = true
        for w in LiveResizeStackTests.widths {
            live.layout(CGSize(width: w, height: height))
            full.layout(CGSize(width: w, height: height))
        }
        let offset = live.scroll.scrollOffset.y
        let column = live.scroll.layoutChildren[0]
        guard let row = column.layoutChildren.first(where: { !$0.needsLayout && $0.frame.maxY > offset }) else { return XCTFail("no visible row") }
        let screenY = row.frame.minY - offset
        live.engine.visibleResizeOnly = false
        XCTAssertTrue(live.engine.takeDeferredResize())
        live.layout(CGSize(width: LiveResizeStackTests.widths.last!, height: height))
        XCTAssertEqual(live.shot(), full.shot())
        XCTAssertEqual(row.frame.minY - live.scroll.scrollOffset.y, screenY)
        XCTAssertNotEqual(live.scroll.scrollOffset.y, offset)
    }
}
