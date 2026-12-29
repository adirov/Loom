import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RevealMenuPolicyTests: XCTestCase {
    func testFlashPlacement() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        ScrollView {
            VStack {
                Rect()
                Divider()
            }.cornerRadius(4).clip()
        }
        """))
        let scroll = try XCTUnwrap(runtime.root)
        let card = try XCTUnwrap(scroll.children.first)
        let row = try XCTUnwrap(card.children.first)
        scroll.scrollOffset.y = 7
        typealias Flash = LoomRevealFlashGeometry
        XCTAssertTrue(Flash.scrollAncestor(row) === scroll)
        func placement(cardAvailable: Bool, scrollAvailable: Bool) -> (String, CGRect) {
            Flash.placement(row: row, scroll: scroll, boundsWidth: 90, content: "root", absoluteFrame: {
                if $0 === scroll { return CGRect(x: 0, y: 10, width: 80, height: 100) }
                if $0 === card { return CGRect(x: 5, y: 20, width: 70, height: 40) }
                if $0 === row { return CGRect(x: 8, y: 30, width: 64, height: 10) }
                return CGRect(x: 8, y: 40, width: 64, height: 1)
            }, cardHost: { _ in cardAvailable ? "card" : nil }, scrollHost: { _ in scrollAvailable ? "scroll" : nil })
        }
        let inside = placement(cardAvailable: true, scrollAvailable: true)
        XCTAssertEqual(inside.0, "card")
        XCTAssertEqual(inside.1, CGRect(x: 0, y: 10, width: 70, height: 11))
        let document = placement(cardAvailable: false, scrollAvailable: true)
        XCTAssertEqual(document.0, "scroll")
        XCTAssertEqual(document.1.minY, 27)
        XCTAssertEqual(placement(cardAvailable: false, scrollAvailable: false).1, CGRect(x: 0, y: 30, width: 90, height: 11))
    }

    func testMenuVisibilityAndLabels() {
        typealias Policy = LoomMenuVisibilityPolicy
        let items: [(Bool, String?)?] = [nil, (true, nil), (false, "edit")]
        XCTAssertFalse(Policy.isShown(items, excluding: ["edit"]) { $0 })
        XCTAssertTrue(Policy.isShown(items, excluding: []) { $0 })
        let screen = CGRect(x: 0, y: 0, width: 50, height: 60)
        XCTAssertEqual(Policy.visibleBounds(betterInside: false, isFullScreen: true, ownerFrame: .zero, screenVisibleFrame: screen), .zero)
        let title = String(repeating: "é", count: 30)
        XCTAssertEqual(Policy.title(title + "!", removeTail: true), title + "…")
        XCTAssertEqual(Policy.title(title + "!", removeTail: false), title + "!")
        XCTAssertFalse(Policy.equal(title, true, to: title, false))
        XCTAssertEqual(LoomContextMenuKeyEquivalent.cmdc.rawValue, "⌘C")
    }
}
