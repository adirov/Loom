import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class MenuPointerTests: XCTestCase {
    func testRowsMatchIndividualLookupInEntryOrder() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        ZStack {
            VStack { Text("first").id("menu.2") }
            Text("duplicate").id("menu.2")
            Text("inert").id("menu.3")
            Text("disabled").id("menu.1")
            Text("root").id("menu.0")
            Text("separator").id("menu.4")
            Text("unrelated").id("menu.05")
        }
        """))
        var inert = LoomMenuEntry(title: "Inert")
        inert.inert = true
        let entries = [LoomMenuEntry(title: "Root"), .init(title: "Disabled", enabled: false), .init(title: "First"),
                       inert, .init(title: "", separator: true), .init(title: "Missing")]
        let rects = [
            "first": CGRect(x: 24, y: 8, width: 15, height: 15),
            "duplicate": CGRect(x: 0, y: 12, width: 15, height: 15),
            "inert": CGRect(x: 6, y: 12, width: 15, height: 15),
            "disabled": CGRect(x: 11, y: 9, width: 22, height: 15),
            "root": CGRect(x: 0, y: 0, width: 20, height: 12),
            "separator": CGRect(x: 38, y: 3, width: 12, height: 5),
            "unrelated": CGRect(x: 38, y: 12, width: 12, height: 12),
        ]
        func rect(_ element: Element) -> CGRect { rects[element.style.text] ?? .null }
        func find(_ id: String, in element: Element) -> Element? {
            if element.style.id == id { return element }
            for child in element.children where element.hostsChosenAlternative(child) {
                if let found = find(id, in: child) { return found }
            }
            return nil
        }
        let rows = entries.indices.map { find("menu.\($0)", in: runtime.root).map(rect) }
        XCTAssertEqual(rows, [rects["root"], rects["disabled"], rects["first"], rects["inert"], rects["separator"], nil])
        for y in 0...28 {
            for x in 0...50 {
                let point = CGPoint(x: x, y: y)
                let hit = LoomMenuPointer.rows(in: runtime.root, entries: entries, at: point, includingHighlight: true, rect: rect)
                let hoverOnly = LoomMenuPointer.rows(in: runtime.root, entries: entries, at: point, includingHighlight: false, rect: rect)
                XCTAssertEqual(hit.hovered, entries.indices.first { entries[$0].selectable && rows[$0]?.contains(point) == true })
                XCTAssertEqual(hit.highlighted, entries.indices.first { entries[$0].selectable && rows[$0]?.insetBy(dx: 5, dy: 1).contains(point) == true })
                XCTAssertEqual(hoverOnly.hovered, hit.hovered)
                XCTAssertNil(hoverOnly.highlighted)
            }
        }
    }

    func testRowsFollowChangingFitAlternative() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        ViewThatFits {
            VStack { Text("first").id("menu.0") }
            VStack { Text("second").id("menu.0") }
        }
        """))
        let entries = [LoomMenuEntry(title: "Item")]
        let point = CGPoint(x: 10, y: 10)
        func hit() -> Int? {
            LoomMenuPointer.rows(in: runtime.root, entries: entries, at: point, includingHighlight: false) { element in
                CGRect(x: element.style.text == "first" ? 30 : 0, y: 0, width: 20, height: 20)
            }.hovered
        }
        XCTAssertEqual(runtime.root.kind, .fits)
        XCTAssertNil(hit())
        runtime.root.fitsChoice = 1
        XCTAssertEqual(hit(), 0)
        runtime.root.fitsChoice = 0
        XCTAssertNil(hit())
    }

    func testOpeningPressUsesOnlyTheFrontmostContainingLevel() throws {
        var checkedLevels: [Int] = []
        var checkedRows: [Int] = []
        func target(dragged: Bool, frontRow: Int?) -> (Int, Int)? {
            LoomMenuPointer.openingPressTarget(dragged: dragged, levels: [0, 1, 2], contains: { level in
                checkedLevels.append(level)
                return level != 2
            }, row: { level in
                checkedRows.append(level)
                return level == 1 ? frontRow : 4
            })
        }
        XCTAssertNil(target(dragged: false, frontRow: 3))
        XCTAssertTrue(checkedLevels.isEmpty)
        XCTAssertTrue(checkedRows.isEmpty)
        XCTAssertNil(target(dragged: true, frontRow: nil))
        XCTAssertEqual(checkedLevels, [2, 1])
        XCTAssertEqual(checkedRows, [1])
        let (level, row) = try XCTUnwrap(target(dragged: true, frontRow: 3))
        XCTAssertEqual(level, 1)
        XCTAssertEqual(row, 3)
        XCTAssertNil(LoomMenuPointer.openingPressTarget(dragged: true, levels: [0, 1], contains: { _ in false }, row: { _ in
            XCTFail("Row lookup ran outside every menu level")
            return nil
        }))
    }
}
