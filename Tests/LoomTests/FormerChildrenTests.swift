import LoomCompiler
import LoomCore
import XCTest

final class FormerChildrenTests: XCTestCase {
    private func former(_ view: String, _ name: String, _ value: Value) throws -> [[String]] {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("state on = true\nstate rows = [\"a\", \"b\", \"c\"]\n\(view)"), trust: .untrusted))
        _ = runtime.flush()
        runtime.set(name, value)
        let result = runtime.flush()
        XCTAssertTrue(result.removed.allSatisfy { $0.parent == nil })
        return result.formerChildren.map { parent, children -> [String] in
            XCTAssertNotEqual(parent.children.map(ObjectIdentifier.init), children.map(ObjectIdentifier.init))
            return children.map { ($0.kind == .group ? $0.children[0] : $0).style.text }
        }
    }

    private func rows(_ names: String...) -> Value { .list(names.map { .string($0) }) }

    func testAParentThatLosesAChildNamesTheChildrenItHad() throws {
        XCTAssertEqual(try former("VStack { if on { Text(\"a\") Text(\"b\") } Text(\"c\") }", "on", .bool(false)), [["a", "b"]])
        let list = "VStack { for row in rows key row { Text(row) } }"
        XCTAssertEqual(try former(list, "rows", rows("a", "c")), [["a", "b", "c"]])
        XCTAssertEqual(try former(list, "rows", rows("d", "c", "e")), [["a", "b", "c"]])
        XCTAssertEqual(try former(list, "rows", rows("a")), [["a", "b", "c"]])
    }

    func testAParentThatKeepsItsChildrenIsNotNamed() throws {
        let list = "VStack { for row in rows key row { Text(row) } }"
        XCTAssertEqual(try former(list, "rows", rows("c", "a", "b", "d")), [])
    }

    func testALazyListNamesItsRowsWhenDataRemovesSomeAndNotWhenScrollingDropsThem() throws {
        let edits: [(change: (LoomListPublisher) -> Void, removed: [Int]?)] = [
            ({ $0.set("rows", .list((0..<90).filter { $0 != 52 }.map { .int($0) })) }, [52]),
            ({ _ = $0.applyListOps("rows", [.remove(key: 51), .remove(key: 53)]) }, [51, 53]),
            ({ $0.set("rows", .list([])) }, nil),
        ]
        for (index, edit) in edits.enumerated() {
            let document = try LoomCompiler.compile("state rows = \(Array(0..<90))\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 20) } } }.frame(width: 100, height: 100)")
            let session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), visibleRowsOnly: true)
            var dropped = 0, former: [(parent: Element, children: [Element])] = [], removed: [Int?] = []
            session.flushed = { result, _ in
                dropped += result.removed.count
                former += result.formerChildren
                removed += result.formerChildren.flatMap(\.children).filter { $0.parent == nil }.map { $0.key.asInt }
            }
            let size = CGSize(width: 100, height: 100)
            _ = session.layout(in: size)
            let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
            for offset in [600, 1700, 1000] as [CGFloat] {
                try XCTUnwrap(list.verticalListPlace?.scroll).scrollOffset.y = offset
                _ = session.layout(in: size)
            }
            XCTAssertGreaterThan(dropped, 0)
            XCTAssertTrue(former.isEmpty)
            let old = list.children
            edit.change(session.runtime)
            _ = session.layout(in: size)
            XCTAssertEqual(former.count, 1, "\(index)")
            XCTAssertTrue(former.first?.parent === list)
            XCTAssertEqual(former.first?.children.map(ObjectIdentifier.init), old.map(ObjectIdentifier.init), "\(index)")
            XCTAssertEqual(removed, edit.removed ?? old.map { $0.key.asInt }, "\(index)")
        }
    }
}
