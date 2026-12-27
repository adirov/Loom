import CLoomBridge
import Foundation
import LoomCore

enum LoomTextFindPath {
    static func path(of element: Element, within root: Element) -> [Int]? {
        if element === root { return [] }
        guard let parent = element.parent, let index = parent.children.firstIndex(where: { $0 === element }), let path = path(of: parent, within: root) else { return nil }
        return path + [index]
    }

    static func element(at path: [Int], within root: Element, build: ((Element, Int) -> Void)? = nil) -> Element? {
        var current = root
        for index in path {
            if current.isLazy {
                if current.lazyRows?[index] == nil { build?(current, index) }
                guard let row = current.lazyRows?[index] else { return nil }
                current = row
            } else {
                guard current.children.indices.contains(index) else { return nil }
                current = current.children[index]
            }
        }
        return current
    }

    static func scroll(to row: Element, of list: Element, frame: (Element) -> CGRect) -> (scroll: Element, offset: CGFloat)? {
        var scroll = list.layoutParent
        while let ancestor = scroll, ancestor.kind != .scroll { scroll = ancestor.layoutParent }
        guard let scroll else { return nil }
        if loomRustControls { return (scroll, CGFloat(loom_find_row_target(frame(row).minY, frame(scroll).minY, scroll.scrollPosition, scroll.frame.height))) }
        return (scroll, frame(row).minY - frame(scroll).minY + scroll.scrollOffset.y - scroll.frame.height / 2)
    }

    static func center(_ element: Element, frame: (Element) -> CGRect, move: (Element, CGFloat) -> Void) {
        var ancestor = element.parent
        while let parent = ancestor {
            if parent.kind == .hscroll {
                move(parent, frame(element).midX - frame(parent).midX)
            }
            ancestor = parent.parent
        }
    }
}
