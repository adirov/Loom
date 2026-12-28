import Foundation
@testable import LoomUI
import XCTest

final class PluginHostPlanTests: XCTestCase {
    private final class Node {
        let parent: Node?
        init(parent: Node? = nil) { self.parent = parent }
    }

    func testKeyNameMapsNavigationEditingAndFallbackCharacters() {
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 123, charactersIgnoringModifiers: "A"), "left")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 124, charactersIgnoringModifiers: nil), "right")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 125, charactersIgnoringModifiers: nil), "down")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 126, charactersIgnoringModifiers: nil), "up")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 49, charactersIgnoringModifiers: " "), "space")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 36, charactersIgnoringModifiers: "\r"), "return")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 76, charactersIgnoringModifiers: nil), "return")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 53, charactersIgnoringModifiers: nil), "escape")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 48, charactersIgnoringModifiers: "\t"), "tab")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 51, charactersIgnoringModifiers: nil), "delete")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 116, charactersIgnoringModifiers: "\u{f72c}"), "pageUp")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 0, charactersIgnoringModifiers: "W"), "w")
        XCTAssertEqual(LoomPluginHostPlan.keyName(keyCode: 0, charactersIgnoringModifiers: nil), "")
    }

    func testOrderedByRenderOrderPreservesTiesAndSkipsDefaultOrderLists() {
        let defaults = [("a", 100), ("b", 100), ("c", 100)]
        XCTAssertEqual(LoomPluginHostPlan.orderedByRenderOrder(defaults, order: \.1).map(\.0), ["a", "b", "c"])

        let mixed = [("first", 100), ("earlyA", 10), ("earlyB", 10), ("late", 200)]
        XCTAssertEqual(LoomPluginHostPlan.orderedByRenderOrder(mixed, order: \.1).map(\.0), ["earlyA", "earlyB", "first", "late"])
    }

    func testBelongsWalksAncestorChainByIdentity() {
        let root = Node()
        let child = Node(parent: root)
        let leaf = Node(parent: child)
        let other = Node()

        XCTAssertTrue(LoomPluginHostPlan.belongs(root, to: root, parent: \.parent))
        XCTAssertTrue(LoomPluginHostPlan.belongs(leaf, to: root, parent: \.parent))
        XCTAssertFalse(LoomPluginHostPlan.belongs(root, to: child, parent: \.parent))
        XCTAssertFalse(LoomPluginHostPlan.belongs(other, to: root, parent: \.parent))
    }

    func testPluginNeedsOptionSetCombinesFlags() {
        var needs: LoomPluginNeeds = []
        XCTAssertFalse(needs.contains(.transforms))
        needs.insert(.transforms)
        needs.insert(.hitMapping)
        XCTAssertEqual(needs.rawValue, 3)
    }
}
