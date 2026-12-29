import XCTest
import LoomCompiler
@testable import LoomCore

final class PointerCensusRuntimeTests: XCTestCase {
    private func runtime(_ source: String, state: [String: Value] = [:]) throws -> LoomRustSession {
        let rt = LoomRustSession(document: try LoomCompiler.compile(source), initialState: state, trust: .app)
        _ = rt.flush()
        return rt
    }

    private func liveCensus(_ e: Element) -> PointerCensus {
        var census = PointerCensus(of: e)
        for child in e.children { census.formUnion(liveCensus(child)) }
        if let pin = e.pinnedRow?.row, !e.children.contains(where: { $0 === pin }) {
            census.formUnion(liveCensus(pin))
        }
        return census
    }

    private func assertCensusMatchesTree(_ rt: LoomRustSession, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(rt.pointerCensus, liveCensus(rt.root), file: file, line: line)
    }

    func testPlainDocumentHasEmptyCensus() throws {
        let rt = try runtime("""
        VStack {
            Text("plain")
            Rect().frame(width: 20, height: 20)
        }
        """)
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
    }

    func testMountAndUnmountFollowConditionals() throws {
        let rt = try runtime("""
        state extras = false
        VStack {
            Text("plain")
            if extras {
                Rect().frame(width: 20, height: 20).cursor("pointingHand").hoverColor("#00ff00")
                Text("pick").selectable()
            }
        }
        """)
        XCTAssertEqual(rt.pointerCensus, [])
        rt.set("extras", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor, .selectableText])
        assertCensusMatchesTree(rt)
        rt.set("extras", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
    }

    func testRestyleKeepsFlagsWhileAnyElementNeedsThem() throws {
        let rt = try runtime("""
        state first = false
        state second = false
        state pointer = false
        state rich = false
        state pick = false
        state act = false
        VStack {
            Rect().frame(width: 20, height: 20).hoverColor(first ? "#00ff00" : "none")
            Rect().frame(width: 20, height: 20).hoverColor(second ? "#00ff00" : "none")
            Rect().frame(width: 20, height: 20).cursor(pointer ? "pointingHand" : "")
            Text("**bold**").markdown(rich)
            Text("pick").selectable(pick)
            if act { Text("go").onTextAction { first = false } }
        }
        """)
        XCTAssertEqual(rt.pointerCensus, [])
        rt.set("first", .bool(true))
        rt.set("second", .bool(true))
        rt.set("pointer", .bool(true))
        rt.set("rich", .bool(true))
        rt.set("pick", .bool(true))
        rt.set("act", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.hoverColor, .cursor, .markupText, .selectableText, .textActions])
        assertCensusMatchesTree(rt)
        rt.set("first", .bool(false))
        rt.set("rich", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.hoverColor, .cursor, .selectableText, .textActions])
        assertCensusMatchesTree(rt)
        rt.set("second", .bool(false))
        rt.set("pointer", .bool(false))
        rt.set("pick", .bool(false))
        rt.set("act", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
    }

    func testSpansAndStepSliderCountAsPointerCapabilities() throws {
        let rt = try runtime("""
        state spans = false
        state slider = false
        VStack {
            if spans { Text(spans: [["text": "span"]]) }
            if slider { StepSlider(value: 0, steps: ["a", "b"]) }
        }
        """)
        XCTAssertEqual(rt.pointerCensus, [])
        rt.set("spans", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.markupText])
        rt.set("slider", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.markupText, .cursor])
        assertCensusMatchesTree(rt)
        rt.set("spans", .bool(false))
        rt.set("slider", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
    }

    func testLazyRowsContributeOnlyWhileRealized() throws {
        let rt = try runtime("""
        ScrollView {
            List(spacing: 0) {
                for i in range(40) {
                    if i == 30 {
                        Text("Pending").frame(height: 40).cursor("pointingHand").hoverColor("#112233")
                    } else {
                        Rect().frame(height: 40)
                    }
                }
            }
        }
        """)
        let rows = try list(rt)
        XCTAssertNil(rows.lazyRows?[30])
        XCTAssertEqual(rt.pointerCensus, [])
        _ = rt.realize(rows, row: 30)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor])
        assertCensusMatchesTree(rt)
        rt.unrealize(rows, row: 30)
        _ = rt.flush()
        XCTAssertNil(rows.lazyRows?[30])
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
    }

    func testRecycledRowsRestoreCensus() throws {
        let rt = try runtime("""
        ScrollView {
            List(spacing: 0) {
                for i in range(24) {
                    VStack {
                        Text("row \\(i)").selectable().cursor("pointingHand")
                        Text("**link**").markdown()
                        Rect().frame(width: 20, height: 20).hoverColor("#abcdef")
                        Text("act").onTextAction { }
                    }
                }
            }
        }
        """)
        let rows = try list(rt)
        _ = rt.realize(rows, row: 0)
        _ = rt.flush()
        let expected: PointerCensus = [.cursor, .hoverColor, .markupText, .selectableText, .textActions]
        XCTAssertEqual(rt.pointerCensus, expected)
        _ = try XCTUnwrap(rows.lazyRows?[0])
        rt.unrealize(rows, row: 0)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        _ = try XCTUnwrap(rt.realize(rows, row: 1))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, expected)
        assertCensusMatchesTree(rt)
        rt.unrealize(rows, row: 1)
        _ = rt.realize(rows, row: 2)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, expected)
        assertCensusMatchesTree(rt)
    }

    func testRecycledRowsFollowItemDependentCapabilities() throws {
        let items: [Value] = (0..<16).map { i in
            .record([
                "id": .int(i),
                "cursor": .bool(i % 2 == 0),
                "hover": .bool(i % 3 == 0),
                "pick": .bool(i % 4 == 0),
            ])
        }
        let rt = try runtime("""
        state items = []
        ScrollView {
            List(spacing: 0) {
                for it in items key it.id {
                    Text("row").cursor(it.cursor ? "pointingHand" : "").hoverColor(it.hover ? "#00ff00" : "none").selectable(it.pick)
                }
            }
        }
        """, state: ["items": .list(items)])
        let rows = try list(rt)
        _ = rt.realize(rows, row: 0)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor, .selectableText])
        _ = try XCTUnwrap(rows.lazyRows?[0])
        rt.unrealize(rows, row: 0)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        _ = try XCTUnwrap(rt.realize(rows, row: 1))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
        rt.unrealize(rows, row: 1)
        _ = try XCTUnwrap(rt.realize(rows, row: 2))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor])
        assertCensusMatchesTree(rt)
        rt.unrealize(rows, row: 2)
        _ = rt.realize(rows, row: 3)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.hoverColor])
        assertCensusMatchesTree(rt)
        rt.unrealize(rows, row: 3)
        _ = rt.realize(rows, row: 4)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .selectableText])
        assertCensusMatchesTree(rt)
    }

    func testNestedHoverTargetsSurvivePartialUnmount() throws {
        let rt = try runtime("""
        state inner = true
        state outer = true
        ZStack {
            if outer {
                Rect().frame(width: 80, height: 80).hoverColor("#111111").cursor("pointingHand")
                if inner {
                    Rect().frame(width: 40, height: 40).hoverColor("#222222").cursor("crosshair")
                }
            }
        }
        """)
        XCTAssertEqual(rt.pointerCensus, [.hoverColor, .cursor])
        rt.set("inner", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.hoverColor, .cursor])
        assertCensusMatchesTree(rt)
        rt.set("outer", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
    }

    func testListReplacementDropsAndRestoresCensus() throws {
        let rt = try runtime("""
        state names = ["a", "b"]
        VStack {
            for n in names key n {
                Text(n).cursor("pointingHand")
            }
        }
        """)
        XCTAssertEqual(rt.pointerCensus, [.cursor])
        rt.set("names", .list([]))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        rt.set("names", .list([.string("c")]))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor])
        assertCensusMatchesTree(rt)
    }

    func testClearingLazyItemsDropsParkedCensus() throws {
        let rt = try runtime("""
        state items = [1, 2, 3, 4]
        ScrollView {
            List {
                for i in items {
                    Text("row").cursor("pointingHand").hoverColor("#333333")
                }
            }
        }
        """)
        let rows = try list(rt)
        _ = rt.realize(rows, row: 0)
        _ = rt.realize(rows, row: 1)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor])
        rt.unrealize(rows, row: 0)
        rt.unrealize(rows, row: 1)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        rt.set("items", .list([]))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        assertCensusMatchesTree(rt)
        rt.set("items", .list([.int(9)]))
        _ = rt.flush()
        let next = try list(rt)
        _ = rt.realize(next, row: 0)
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor])
        assertCensusMatchesTree(rt)
    }

    func testCensusReadsStayIndependentOfTreeSize() throws {
        func document(_ count: Int) -> String {
            """
            VStack {
                for i in range(\(count)) {
                    Text("row \\(i)")
                }
                Text("hot").cursor("pointingHand").hoverColor("#ff0000")
            }
            """
        }
        let small = try runtime(document(8))
        let large = try runtime(document(400))
        XCTAssertEqual(small.pointerCensus, [.cursor, .hoverColor])
        XCTAssertEqual(large.pointerCensus, [.cursor, .hoverColor])
        XCTAssertGreaterThan(large.liveElements, small.liveElements * 10)
        var smallHits = 0
        var largeHits = 0
        for _ in 0..<2000 {
            if small.pointerCensus.contains(.cursor) { smallHits += 1 }
            if large.pointerCensus.contains(.cursor) { largeHits += 1 }
        }
        XCTAssertEqual(smallHits, 2000)
        XCTAssertEqual(largeHits, 2000)
        assertCensusMatchesTree(small)
        assertCensusMatchesTree(large)
    }

    func testMixedRealizeRecycleAndRestyleKeepsCensusExact() throws {
        let items: [Value] = (0..<20).map { .record(["id": .int($0), "hot": .bool($0 % 2 == 0)]) }
        let rt = try runtime("""
        state items = []
        state extra = false
        VStack {
            if extra { Text("chrome").selectable() }
            ScrollView {
                List {
                    for it in items key it.id {
                        Text("row").cursor(it.hot ? "pointingHand" : "").hoverColor(it.hot ? "#010101" : "none")
                    }
                }
            }
        }
        """, state: ["items": .list(items)])
        let rows = try list(rt)
        for i in 0..<6 { _ = rt.realize(rows, row: i) }
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor])
        assertCensusMatchesTree(rt)
        for i in 0..<6 { rt.unrealize(rows, row: i) }
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [])
        for i in 6..<12 { _ = rt.realize(rows, row: i) }
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor])
        assertCensusMatchesTree(rt)
        rt.set("extra", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor, .selectableText])
        assertCensusMatchesTree(rt)
        for i in 6..<12 { rt.unrealize(rows, row: i) }
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.selectableText])
        assertCensusMatchesTree(rt)
        for i in 1..<8 { _ = rt.realize(rows, row: i) }
        _ = rt.flush()
        XCTAssertEqual(rt.pointerCensus, [.cursor, .hoverColor, .selectableText])
        assertCensusMatchesTree(rt)
    }
}
