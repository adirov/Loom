import CLoomBridge
import Foundation

public enum ViewControllerStyle { case push, pop, none }

struct NavigationPush: Equatable {
    let replacesStack: Bool, style: ViewControllerStyle

    init(requested: ViewControllerStyle?, animated: Bool, depth: Int, clearsStack: Bool, showsDefault: Bool, immediate: Bool,
         always: Bool, opensPrimary: Bool, isMain: Bool) {
        let push = loom_nav_push(animated, depth, clearsStack, showsDefault, immediate, always, opensPrimary, isMain)
        (replacesStack, style) = (push.replace, requested ?? (push.animate ? .push : .none))
    }
}

struct NavigationTransition: Equatable {
    let style: ViewControllerStyle, abortsSwipe: Bool, removesPrevious: Bool

    var animated: Bool { style != .none }

    init(_ requested: ViewControllerStyle, attached: Bool, swiping: Bool, leavesStack: Bool, keepLeft: CGFloat) {
        let change = loom_nav_change(attached, requested != .none, requested == .push, swiping, leavesStack, keepLeft)
        (style, abortsSwipe, removesPrevious) = (change.animate ? requested : .none, change.abort, change.remove)
    }
}

enum NavigationDeparture: Equatable {
    case release, detach, stay

    init(isInStack: Bool, animated: Bool, keepLeft: CGFloat, previousKeepLeft: @autoclosure () -> CGFloat) {
        let step = loom_nav_depart(isInStack, animated, keepLeft, 0, false)
        let code = step == 3 ? loom_nav_depart(isInStack, animated, keepLeft, previousKeepLeft(), true) : step
        self = code == 0 ? .release : code == 1 ? .detach : .stay
    }
}

enum NavigationRelease: Equatable {
    case now, afterCommit, afterTransition

    init(isShown: Bool, replacedWith style: ViewControllerStyle?) {
        let code = loom_nav_release(isShown, style != nil, style != ViewControllerStyle.none)
        self = code == 0 ? .now : code == 1 ? .afterCommit : .afterTransition
    }
}

enum NavigationTarget: Equatable {
    enum Action: String { case index, empty, close }

    case root, stay
    case screen(Int)

    init(_ action: Action, index: Int? = nil, depth: Int, locked: Bool, showsRoot: Bool) {
        let target = loom_nav_target(action == .close, action == .empty, index ?? 0, index != nil, depth, locked, showsRoot)
        self = target == -2 ? .root : target < 0 ? .stay : .screen(target)
    }
}

enum NavigationRemoval: Equatable {
    case ignore, returnToRoot
    case remove(showsPrevious: Bool)

    init(index: Int?, depth: Int, isRoot: Bool, opensNext: Bool) {
        let result = loom_nav_remove(isRoot, index ?? 0, index != nil, depth, opensNext)
        self = result == 0 ? .ignore : result == 2 ? .returnToRoot : .remove(showsPrevious: result == 3)
    }

    static func kept(through match: Int?) -> Int {
        loom_nav_kept(match ?? 0)
    }
}
