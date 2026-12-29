import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class LazyRowRecycleAppearanceTests: XCTestCase {
    private func open(_ source: String, height: CGFloat = 200) throws -> (LoomListPublisher, () -> Element) {
        let items = (0..<200).map { Value.record(["id": .int($0)]) }
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), state: ["items": .list(items)], measurer: FixedMeasurer(), trust: .app, visibleRowsOnly: true)
        return (session.runtime, {
            defer { _ = session.runAppearanceHandlers() }
            return session.layout(in: CGSize(width: 100, height: height))
        })
    }

    func testALazyLoopRunsItsOwnHandlersBeforeThoseOfItsRows() throws {
        let (runtime, draw) = try open("""
        state rows = [1, 2]
        state shown = true
        state log = []
        component Rows() { for row in rows key row { Text("\\(row)").onAppear { log.append(row + " in") }.onDisappear { log.append(row + " out") } } }
        ScrollView { List { if shown { Rows().onAppear { log.append("in") }.onDisappear { log.append("out") } } } }
        """)
        for (name, value, log) in [("shown", .bool(true), ["in", "1 in", "2 in"]), ("rows", .list([1, 2, 3]), ["3 in"]), ("shown", .bool(false), ["out", "1 out", "2 out", "3 out"])] as [(String, Value, [String])] {
            runtime.set("log", .list([]))
            runtime.set(name, value)
            _ = draw()
            XCTAssertEqual(runtime.value(of: "log"), .list(log.map(Value.string)))
        }
    }

    func testReleasedRowsRunOnDisappearForTheirOwnItems() throws {
        let (runtime, draw) = try open("""
        state items = []
        state shown = []
        state gone = []
        ScrollView { List { for it in items key it.id { Rect().frame(height: 40).onAppear { shown.append(it.id) }.onDisappear { gone.append(it.id) } } } }
        """)
        func numbers(_ name: String) -> [Int] { (runtime.value(of: name)?.asList ?? []).compactMap(\.asInt).sorted() }
        let root = draw()
        let first = numbers("shown")
        XCTAssertFalse(first.isEmpty)
        root.scrollOffset.y = 4_000
        _ = draw()
        XCTAssertGreaterThan(numbers("shown").count, first.count)
        XCTAssertEqual(numbers("gone"), first)
    }

    func testAViewRemovedByItsConditionReportsItsOwnItemWhenItsRowIsReused() throws {
        let (runtime, draw) = try open("""
        state items = []
        state playing = 3
        state stopped = []
        ScrollView { List { for it in items key it.id { VStack(spacing: 0) {
            Rect().frame(height: 40)
            if playing == it.id { Rect().frame(height: 4).onDisappear { stopped.append(it.id) } }
        } } } }
        """)
        draw().scrollOffset.y = 4_000
        runtime.set("playing", .null)
        _ = draw()
        XCTAssertEqual(runtime.value(of: "stopped"), .list([.int(3)]))
    }

    func testViewsThatLeaveTogetherReportInDocumentOrder() throws {
        let source = """
        state rows = [1, 2, 3, 4, 5, 6]
        state shown = true
        state gone = []
        VStack {
            if shown {
                for row in rows key row { Text("a").onDisappear { gone.append("a" + row) } }
                ScrollView { List { for row in rows key row { Text("b").onDisappear { gone.append("b" + row) } } } }.frame(height: 200)
                for row in rows key row { Text("c").onDisappear { gone.append("c" + row) } }
            }
        }
        """
        func gone(_ name: String, _ value: Value) throws -> [String] {
            let (runtime, draw) = try open(source, height: 600)
            _ = draw()
            runtime.set(name, value)
            _ = draw()
            return (runtime.value(of: "gone")?.asList ?? []).map(\.text)
        }
        XCTAssertEqual(try gone("shown", .bool(false)), ["a", "b", "c"].flatMap { view in (1...6).map { "\(view)\($0)" } })
        XCTAssertEqual(try gone("rows", .list([3])), ["a", "b", "c"].flatMap { view in [1, 2, 4, 5, 6].map { "\(view)\($0)" } })
    }
}
