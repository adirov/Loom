@testable import LoomCore
@testable import LoomUI
import LoomCompiler
import XCTest

final class MenuSubtreeTests: XCTestCase {
    func testSizingAndPointerInsets() throws {
        var item = LoomMenuEntry(title: "Item")
        item.menuHeightLimit = 80
        var uncapped = item
        uncapped.menuHeightLimit = 0
        let natural = CGSize(width: 50, height: 100)
        let sizing = LoomMenuSizing(natural: natural, minWidth: 100, maxHeight: 120, screenHeight: 300, screenWidth: 400, entries: [item, uncapped])
        XCTAssertTrue(sizing.scrolls)
        XCTAssertEqual(sizing.size, CGSize(width: 100, height: 80))
        let wide = LoomMenuSizing(natural: CGSize(width: 500, height: 40), minWidth: 100, maxHeight: 600, screenHeight: 900, screenWidth: 350, entries: [])
        XCTAssertEqual(wide.size.width, 150)
        let unbounded = LoomMenuSizing(natural: CGSize(width: 500, height: 40), minWidth: 100, maxHeight: 600, screenHeight: 900, screenWidth: .infinity, entries: [])
        XCTAssertEqual(unbounded.size.width, 500)
        XCTAssertNil(LoomMenuSizing.widthLimit(screenWidth: .infinity, minWidth: 100))
        XCTAssertNil(LoomMenuSizing.widthLimit(screenWidth: 0, minWidth: 100))
        XCTAssertEqual(LoomMenuSizing.widthLimit(screenWidth: 350, minWidth: 100), 150)
        let document = try LoomCompiler.compile(#"Rect().fillWidth().fillHeight().id("menu.0")"#)
        let view = LoomView(document: document, frame: CGRect(origin: .zero, size: natural), trust: .app)
        view.updateNow()
        let rows = LoomMenuPresenter.pointerRows(in: view, entries: [item], at: CGPoint(x: 4, y: 10), includingHighlight: true)
        XCTAssertEqual(rows.hovered, 0)
        XCTAssertNil(rows.highlighted)
    }

    func testSubmenuUpdateAndDismissal() {
        let source = NSObject()
        let leaf = LoomMenuEntry(title: "Leaf", hovers: true, source: source)
        var tree = [LoomMenuEntry(title: "Branch", submenu: [leaf])]
        XCTAssertTrue(LoomMenuSubtree.replaceSubmenu(&tree, source: source, with: [leaf]))
        let entries = tree[0].submenu
        let plan = LoomMenuSubtree.update(entries: entries, previous: [leaf], index: 1, childRow: nil, selected: 0, hovered: 0)
        XCTAssertEqual(plan.gainedSelected, 0)
        XCTAssertEqual(plan.gainedHovered, 0)
        let replaced = LoomMenuSubtree.update(entries: [leaf], previous: entries, index: 1, childRow: 0, selected: 1, hovered: 1)
        XCTAssertEqual(replaced.dismissFrom, 2)
        XCTAssertTrue(replaced.clearSelection && replaced.clearHover)
        XCTAssertEqual(LoomMenuSubtree.update(entries: [], previous: entries, index: 1, childRow: 0, selected: nil, hovered: nil).dismissFrom, 1)
        XCTAssertEqual(LoomMenuSubtree.path(levels: [nil, 2, 1], row: 0), [2, 1, 0])
        XCTAssertEqual(LoomMenuSubtree.dismiss(from: 1, count: 2, parentSelection: 2, parentRow: 2), true)
        guard case .schedule(0)? = LoomMenuSubtree.arm(0, current: nil, entries: entries, handlesHover: true) else { return XCTFail() }
    }

    func testActivationDistinguishesMousePicksFromKeyboardSubmenus() {
        var entry = LoomMenuEntry(title: "Move")
        XCTAssertEqual(LoomMenuSubtree.activation(entry, byMouse: false), .pick)
        entry.loadSubmenu = { _ in }
        XCTAssertEqual(LoomMenuSubtree.activation(entry, byMouse: true), .submenu(.pointer))
        entry.picksWithSubmenu = true
        XCTAssertEqual(LoomMenuSubtree.activation(entry, byMouse: true), .pick)
        XCTAssertEqual(LoomMenuSubtree.activation(entry, byMouse: false), .submenu(.keyboard))
        entry.enabled = false
        XCTAssertEqual(LoomMenuSubtree.activation(entry, byMouse: true), .ignore)
        entry.enabled = true
        entry.inert = true
        XCTAssertEqual(LoomMenuSubtree.activation(entry, byMouse: false), .ignore)
        XCTAssertEqual(LoomMenuSubtree.activation(.init(title: "", separator: true), byMouse: true), .ignore)
    }

    func testSubmenuLoadConsumesOnlyItsOwnRequestAndChecksTheCurrentEntry() {
        let items = [LoomMenuEntry(title: "Folder")]
        let row = LoomMenuEntry(title: "Move", loadSubmenu: { _ in })
        let earlier = LoomMenuSubtree.SubmenuLoad(row: 0, entry: row, keyboardRevision: 0)
        let pending = LoomMenuSubtree.SubmenuLoad(row: 0, entry: row, keyboardRevision: 0)
        var loading: LoomMenuSubtree.SubmenuLoad? = pending
        XCTAssertFalse(earlier.accept(items, in: [row], loading: &loading))
        XCTAssertTrue(loading === pending)
        XCTAssertFalse(pending.accept([], in: [row], loading: &loading))
        XCTAssertNil(loading)
        let replacements: [[LoomMenuEntry]] = [[], [.init(title: "Move")], [.init(title: "Mute", submenu: items)]]
        for entries in replacements {
            loading = pending
            XCTAssertFalse(pending.accept(items, in: entries, loading: &loading))
            XCTAssertNil(loading)
        }
        loading = pending
        XCTAssertTrue(pending.accept(items, in: [row], loading: &loading))
        XCTAssertFalse(pending.accept(items, in: [row], loading: &loading))
    }

    func testSubmenuLoadFollowsTheSourceAcrossRenamesWithoutRetainingIt() {
        weak var original: NSObject?
        let pending: LoomMenuSubtree.SubmenuLoad
        do {
            let source = NSObject()
            original = source
            pending = LoomMenuSubtree.SubmenuLoad(row: 0, entry: .init(title: "Move", source: source), keyboardRevision: 0)
            let items = [LoomMenuEntry(title: "Folder")]
            var loading: LoomMenuSubtree.SubmenuLoad? = pending
            XCTAssertFalse(pending.accept(items, in: [.init(title: "Move", submenu: items, source: NSObject())], loading: &loading))
            loading = pending
            XCTAssertTrue(pending.accept(items, in: [.init(title: "Folders", submenu: items, source: source)], loading: &loading))
        }
        withExtendedLifetime(pending) { XCTAssertNil(original) }
    }

    func testSubmenuFocusIgnoresThePointerAfterKeyboardNavigation() {
        let pending = LoomMenuSubtree.SubmenuLoad(row: 2, entry: .init(title: "Move"), keyboardRevision: 4)
        func unexpectedLookup() -> Int? {
            XCTFail("The keyboard revision changed")
            return 2
        }
        XCTAssertEqual(pending.focus(keyboardRevision: 4, hovered: 2, selected: 2), .pointer)
        XCTAssertEqual(pending.focus(keyboardRevision: 4, hovered: 0, selected: 2), .keyboard)
        XCTAssertEqual(pending.focus(keyboardRevision: 5, hovered: unexpectedLookup(), selected: 2), .keyboard)
        XCTAssertNil(pending.focus(keyboardRevision: 5, hovered: unexpectedLookup(), selected: 0))
        XCTAssertNil(pending.focus(keyboardRevision: 4, hovered: nil, selected: nil))
    }

    func testPointerMovesDropTheKeyboardSelectionAndSwitchSubmenus() {
        let branch = [LoomMenuEntry(title: "Leaf")]
        let entries = [LoomMenuEntry(title: "Copy"), LoomMenuEntry(title: "Move", submenu: branch), LoomMenuEntry(title: "Mute", enabled: false, submenu: branch)]
        func move(_ hovered: Int?, highlighted: Int? = nil, selected: Int? = nil, child: Int? = nil) -> LoomMenuSubtree.PointerMove {
            LoomMenuSubtree.pointerMove(over: (hovered, highlighted), entries: entries, selected: selected, childRow: child)
        }
        XCTAssertEqual(move(0, highlighted: 0), .init(highlighted: 0))
        XCTAssertEqual(move(0, selected: 0), .init(clearsSelection: true))
        XCTAssertEqual(move(1, highlighted: 1), .init(highlighted: 1, opening: 1))
        XCTAssertEqual(move(1, highlighted: 1, selected: 1, child: 1), .init(highlighted: 1))
        XCTAssertEqual(move(0, highlighted: 0, selected: 1, child: 1), .init(highlighted: 0, clearsSelection: true, leavesSubmenu: true))
        XCTAssertEqual(move(1, selected: 0, child: 0), .init(clearsSelection: true, leavesSubmenu: true, opening: 1))
        XCTAssertEqual(move(2, highlighted: 2), .init())
        XCTAssertEqual(move(nil, selected: 1, child: 1), .init(leavesSubmenu: true))
        XCTAssertEqual(move(nil, selected: 1), .init())
    }

    func testAnUpdateFollowsRowsWithAnId() {
        func rows(_ ids: String...) -> [LoomMenuEntry] {
            ids.map {
                var row = LoomMenuEntry(title: $0, submenu: [LoomMenuEntry(title: "Leaf")])
                row.id = .string($0)
                return row
            }
        }
        let plan = LoomMenuSubtree.update(entries: rows("c", "a", "b"), previous: rows("a", "b"), index: 0, childRow: 1, selected: 1, hovered: nil)
        XCTAssertEqual([plan.child, plan.selected], [2, 2])
        XCTAssertNil(plan.dismissFrom)
        XCTAssertFalse(plan.clearSelection)
        let gone = LoomMenuSubtree.update(entries: rows("a"), previous: rows("a", "b"), index: 0, childRow: 1, selected: 1, hovered: nil)
        XCTAssertEqual(gone.dismissFrom, 1)
        XCTAssertTrue(gone.clearSelection)
    }
}
