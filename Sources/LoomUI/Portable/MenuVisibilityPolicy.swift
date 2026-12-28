import CLoomBridge
import LoomCore
import Foundation

public enum LoomContextMenuKeyEquivalent: String {
    case none = "", cmds = "⌘S", cmdc = "⌘C", cmde = "⌘E", cmdr = "⌘R"
}

enum LoomMenuVisibilityPolicy {
    static func isShown<Item>(_ items: [Item], excluding names: [String],
                              presenter: (Item) -> (closed: Bool, name: String?)?) -> Bool {
        items.contains { item in
            guard let active = presenter(item) else { return false }
            return loom_menu_visible(active.closed, active.name.map(names.contains) ?? false)
        }
    }

    static func visibleBounds(betterInside: Bool, isFullScreen: Bool, ownerFrame: @autoclosure () -> CGRect,
                              screenVisibleFrame: @autoclosure () -> CGRect) -> CGRect {
        loom_menu_owner(betterInside, isFullScreen) ? ownerFrame() : screenVisibleFrame()
    }

    static func title(_ title: String, removeTail: Bool) -> String {
        let n = loom_menu_title(title.count, removeTail)
        return n == 0 ? title : String(title.prefix(n)) + "…"
    }

    static func equal<State: Equatable>(_ title: String, _ state: State, to otherTitle: String, _ otherState: State) -> Bool {
        loom_menu_equal(title == otherTitle, state == otherState)
    }
}
