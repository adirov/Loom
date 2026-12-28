import CLoomBridge
import Foundation
import LoomCore

struct LoomTextFindScope: Equatable {
    let width: CGFloat, rowCount: Int
    private let state: [Value], stateNames: [String], displayOrder: [Int]?
    var revision: UInt64?, identity: UInt64?
    init(_ count: Int, _ width: CGFloat, _ revision: UInt64, _ identity: UInt64) {
        (rowCount, self.width, self.revision, self.identity, state, stateNames, displayOrder) = (count, width, revision, identity, [], [], nil)
    }
    init(of list: Element, in runtime: LoomRuntime) {
        stateNames = runtime.textProjectionSlots(for: list).map { runtime.document.state[$0].name }
        state = stateNames.map { runtime.value(of: $0) ?? .null }
        width = list.layoutParent!.frame.width - list.layoutParent!.style.padding.horizontal
        (rowCount, displayOrder) = (list.rowCount, list.displayOrder)
    }
    func holds(for list: Element, in runtime: LoomRuntime) -> Bool {
        guard !list.isInactiveAlternative, list.rowCount == rowCount, list.displayOrder == displayOrder, let parent = list.layoutParent,
              parent.frame.width - parent.style.padding.horizontal == width,
              stateNames.map({ runtime.value(of: $0) ?? .null }) == state else { return false }
        return Self.isShown(list, in: runtime.root) { _ in true }
    }
    static func canSearch(_ list: Element, in runtime: LoomRuntime) -> Bool {
        guard loom_find_scope(list.isLazy, list.isInactiveAlternative, list.layoutParent?.kind == .list, list.isLazyGrid, runtime.hasLazyRowResources) else { return false }
        return isShown(list, in: runtime.root) { element in
            loom_find_static(element.style.movesFindText, element.style.clip, element.kind.isScroll)
        }
    }
    private static func isShown(_ list: Element, in root: Element, where allowed: (Element) -> Bool) -> Bool {
        var ancestor: Element? = list
        while let element = ancestor {
            guard loom_find_visible(element.style.hidden, element.style.opacity, element.isPager), allowed(element) else { return false }
            if element === root { return true }
            ancestor = element.parent
        }
        return false
    }
}

extension ElementStyle {
    var movesFindText: Bool { loom_find_moving(hasNonShapeEffects, scale, scaleX, scaleY, rotation) }
}
