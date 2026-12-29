import LoomCompiler
import XCTest
@testable import LoomCore

final class RealizedRowTests: XCTestCase {
    private final class Screen {
        let session: LoomLayoutSession
        private(set) var changed: [Element] = []
        private(set) var realized: [Element] = []

        init(_ row: String, count: Int = 60) throws {
            let document = try LoomCompiler.compile("""
            state on = false
            state rows = \(Array(0..<count))
            ScrollView { List(spacing: 0) { for row in rows key row { \(row) } } }.frame(width: 100, height: 100)
            """)
            session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), visibleRowsOnly: true)
            session.flushed = { [unowned self] result, _ in
                changed += result.changed
                realized += result.realizedRows
            }
        }

        var list: Element { get throws { try XCTUnwrap(session.runtime.lazyForEaches.first) } }

        func show(at offset: CGFloat? = nil, on: Bool? = nil, rows: [Int]? = nil) throws {
            for row in realized { row.dirty = [] }
            (changed, realized) = ([], [])
            if let offset { try XCTUnwrap(list.verticalListPlace?.scroll).scrollOffset.y = offset }
            if let on { session.runtime.set("on", .bool(on)) }
            if let rows { session.runtime.set("rows", .list(rows.map { .int($0) })) }
            _ = session.layout(in: CGSize(width: 100, height: 100))
        }

        func quiet(_ id: String) -> Set<Bool> {
            Set(changed.filter { $0.style.id == id && $0.dirty.contains(.created) }.map(\.isRealizedRow))
        }
    }

    private let row = "VStack { Rect().frame(height: 20).id(\"box\") if on { Rect().frame(height: 2).id(\"part\") } } if on { Rect().frame(height: 2).id(\"top\") }"

    func testOnlyRowsThatDataAddsAndPartsOfOldRowsArrive() throws {
        let screen = try Screen(row)
        try screen.show()
        XCTAssertEqual(screen.quiet("box"), [true])
        try screen.show(on: true)
        XCTAssertEqual(screen.quiet("part"), [false])
        XCTAssertEqual(screen.quiet("top"), [true])
        try screen.show(rows: [0, 99] + Array(1..<60))
        XCTAssertEqual(screen.realized.map(\.key), [.int(99)])
        for id in ["box", "part", "top"] { XCTAssertEqual(screen.quiet(id), [false], id) }
        for offset in [600, 0, 900] as [CGFloat] {
            try screen.show(at: offset)
            for id in ["box", "part", "top"] { XCTAssertEqual(screen.quiet(id), [true], "\(id) \(offset)") }
        }
        try screen.show(on: false)
        try screen.show(on: true)
        XCTAssertEqual(screen.quiet("part"), [false])
        XCTAssertEqual(screen.quiet("top"), [true])
    }

    func testAViewOutsideOfALazyListArrives() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile("state on = false\nVStack { for row in [1, 2] { if on { Rect() } } }"))
        _ = runtime.flush()
        runtime.set("on", .bool(true))
        let made = runtime.flush().changed.filter { $0.kind == .rect && $0.dirty.contains(.created) }
        XCTAssertEqual(made.map(\.isRealizedRow), [false, false])
    }

    func testAnUpdateNamesEachRowThatItBuildsOnce() throws {
        let screen = try Screen("Rect().frame(height: 20)")
        try screen.show()
        XCTAssertEqual(screen.realized.map(ObjectIdentifier.init), try screen.list.children.map(ObjectIdentifier.init))
        try screen.show()
        XCTAssertTrue(screen.realized.isEmpty)
        let old = Set(try screen.list.children.map(\.key))
        try screen.show(at: 100)
        XCTAssertFalse(screen.realized.isEmpty)
        XCTAssertEqual(Set(screen.realized.map(\.key)), Set(try screen.list.children.map(\.key)).subtracting(old))
        XCTAssertEqual(Set(screen.realized.map(\.key)).count, screen.realized.count)
        try screen.show(at: 900)
        XCTAssertEqual(Set(screen.realized.map(ObjectIdentifier.init)), Set(try screen.list.children.map(ObjectIdentifier.init)))
    }

    func testAListShowsTheRowsInItsVisiblePart() throws {
        let screen = try Screen("Rect().frame(height: 20)")
        try screen.show()
        try screen.show(at: 110)
        let list = try screen.list
        let shown = list.children.filter(list.showsRow)
        XCTAssertGreaterThan(list.children.count, shown.count)
        XCTAssertEqual(shown.map(\.key), (5...10).map { .int($0) })
        let gone = try XCTUnwrap(shown.first)
        screen.session.runtime.set("rows", .list([]))
        _ = screen.session.runtime.flush()
        XCTAssertNil(gone.parent)
        XCTAssertTrue(list.showsRow(gone))
        XCTAssertFalse(list.showsRow(list))
    }
}
