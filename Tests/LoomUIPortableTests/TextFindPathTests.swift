import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class TextFindPathTests: XCTestCase {
    private final class Words: LoomEnvironment {
        func localized(_ key: String) -> String { key }
    }

    private struct Page {
        let session: LoomLayoutSession

        init(_ source: String) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedTextMeasurer(), trust: .app, visibleRowsOnly: true)
            layout()
        }

        func layout() {
            _ = session.runtime.flush()
            _ = session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200), realizedRowsOnly: true)
        }

        func list(in kind: NodeKind) throws -> Element {
            try XCTUnwrap(session.runtime.lazyForEaches.first { $0.layoutParent?.kind == kind })
        }

        func row(_ index: Int, of list: Element) throws -> Element {
            let row = try XCTUnwrap(session.runtime.realize(list, row: index))
            layout()
            return row
        }

        func strip(in row: Element) throws -> Element {
            try XCTUnwrap(session.runtime.lazyForEaches.first { $0.layoutParent?.kind == .hlist && LoomTextFindPath.path(of: $0, within: row) != nil })
        }

        func frame(of element: Element) -> CGRect {
            var frame = element.frame
            var parent = element.layoutParent
            while let next = parent {
                frame = frame.offsetBy(dx: next.frame.minX - next.scrollOffset.x, dy: next.frame.minY - next.scrollOffset.y)
                parent = next.layoutParent
            }
            return frame
        }
    }

    private func find(_ text: String, in element: Element) -> Element? {
        if element.kind == .text, element.style.text == text { return element }
        return element.children.lazy.compactMap { self.find(text, in: $0) }.first
    }

    private func table() throws -> Page {
        try Page("""
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40)
            ScrollView { List(spacing: 0) {
                for i in range(0, 40) key i {
                    VStack(alignment: .leading, spacing: 0) {
                        Text("title \\(i)").frame(width: 200, height: 20)
                        ScrollView(.horizontal) {
                            HList(spacing: 0) { for j in range(0, 30) key j { Text("cell \\(i) \\(j)").frame(width: 50, height: 30) } }
                        }.frame(width: 200, height: 30)
                    }
                }
            } }.frame(width: 200, height: 160)
        }
        """)
    }

    func testAPathInAProjectedRowLeadsToTheSameElementOnTheScreen() throws {
        let page = try table()
        let list = try page.list(in: .list)
        var reply = try XCTUnwrap(page.session.runtime.pageSession?.searchRow(list, 2, width: nil, limit: 512, environment: Words(), text: nil))
        XCTAssertEqual(reply.value(), .int(2))
        let projected = try XCTUnwrap(reply.readTree(page.session.runtime.document))
        let cell = try XCTUnwrap(find("cell 2 25", in: projected))
        let path = try XCTUnwrap(LoomTextFindPath.path(of: cell, within: projected))
        XCTAssertEqual(path.last, 0)
        XCTAssertTrue(path.contains(25))

        let row = try page.row(2, of: list)
        XCTAssertNil(LoomTextFindPath.element(at: path, within: row))
        var built: [Int] = []
        let found = try XCTUnwrap(LoomTextFindPath.element(at: path, within: row) { strip, index in
            XCTAssertEqual(strip.layoutParent?.kind, .hlist)
            built.append(index)
            page.session.runtime.realize(strip, row: index)
            page.layout()
        })
        XCTAssertEqual(found.style.text, "cell 2 25")
        XCTAssertEqual(built, [25])
        XCTAssertTrue(LoomTextFindPath.element(at: path, within: row) { _, index in built.append(index) } === found)
        XCTAssertEqual(built, [25])
    }

    func testAPathNeedsTheRowItStartsIn() throws {
        let page = try Page("VStack { VStack { Text(\"a\"); Text(\"b\") }; VStack { Text(\"c\") } }")
        let root = try XCTUnwrap(page.session.runtime.root)
        let second = try XCTUnwrap(find("b", in: root)), other = try XCTUnwrap(find("c", in: root))
        let left = try XCTUnwrap(second.parent), right = try XCTUnwrap(other.parent)
        XCTAssertEqual(LoomTextFindPath.path(of: root, within: root), [])
        XCTAssertEqual(LoomTextFindPath.path(of: second, within: left), [1])
        XCTAssertNil(LoomTextFindPath.path(of: second, within: right))
        XCTAssertTrue(LoomTextFindPath.element(at: [], within: left) === left)
        XCTAssertTrue(LoomTextFindPath.element(at: [1], within: left) === second)
        XCTAssertNil(LoomTextFindPath.element(at: [1], within: right))
        XCTAssertNil(LoomTextFindPath.element(at: [0, 0], within: right))
        let path = try XCTUnwrap(LoomTextFindPath.path(of: second, within: root))
        XCTAssertTrue(LoomTextFindPath.element(at: path, within: root) === second)
    }

    func testTheRowMovesToTheMiddleOfTheListItIsIn() throws {
        let page = try table()
        let list = try page.list(in: .list)
        let row = try page.row(30, of: list)
        let top = try XCTUnwrap(row.layoutChildren.first), scroll = try XCTUnwrap(list.layoutParent?.layoutParent)
        XCTAssertEqual(page.frame(of: scroll), CGRect(x: 0, y: 40, width: 200, height: 160))
        for offset in [0, 120] as [CGFloat] {
            scroll.scrollOffset.y = offset
            page.layout()
            let target = try XCTUnwrap(LoomTextFindPath.scroll(to: top, of: list, frame: page.frame))
            XCTAssertTrue(target.scroll === scroll)
            scroll.scrollOffset.y = target.offset
            XCTAssertEqual(page.frame(of: top).minY, 120, accuracy: 1e-9)
        }
        let strip = try page.strip(in: row)
        XCTAssertTrue(try XCTUnwrap(LoomTextFindPath.scroll(to: top, of: strip, frame: page.frame)).scroll === scroll)
    }

    func testAListWithoutAVerticalScrollCannotMove() throws {
        let page = try Page("ScrollView(.horizontal) { HList { for i in range(0, 3) key i { Text(\"\\(i)\") } } }.frame(width: 200, height: 40)")
        let list = try page.list(in: .hlist)
        let row = try page.row(0, of: list)
        XCTAssertNil(LoomTextFindPath.scroll(to: row, of: list, frame: page.frame))
    }

    func testEveryStripAroundAResultMovesItToTheMiddle() throws {
        let page = try table()
        let list = try page.list(in: .list)
        let row = try page.row(0, of: list)
        let strip = try page.strip(in: row)
        for index in 0..<4 { _ = try page.row(index, of: strip) }
        let title = try XCTUnwrap(find("title 0", in: row)), cell = try XCTUnwrap(find("cell 0 3", in: row))
        LoomTextFindPath.center(title, frame: page.frame) { _, _ in XCTFail("no strip around a title") }
        var moves: [(Element, CGFloat)] = []
        LoomTextFindPath.center(cell, frame: page.frame) { moves.append(($0, $1)) }
        XCTAssertEqual(moves.count, 1)
        XCTAssertEqual(moves.first?.0.kind, .hscroll)
        XCTAssertEqual(moves.first?.1 ?? .nan, 75, accuracy: 1e-9)
    }
}
