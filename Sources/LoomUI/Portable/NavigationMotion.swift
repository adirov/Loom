import CLoomBridge
import Foundation
import LoomCore

public enum ViewControllerStyle { case push, pop, none }

struct NavigationPush: Equatable {
    let replacesStack: Bool, style: ViewControllerStyle

    init(requested: ViewControllerStyle?, animated: Bool, depth: Int, clearsStack: Bool, showsDefault: Bool, immediate: Bool,
         always: Bool, opensPrimary: Bool, isMain: Bool) {
        if loomRustControls {
            let push = loom_nav_push(animated, depth, clearsStack, showsDefault, immediate, always, opensPrimary, isMain)
            (replacesStack, style) = (push.replace, requested ?? (push.animate ? .push : .none))
            return
        }
        let plan = ContainerLayout.evaluate("navigationPush", [.bool(animated), .int(depth), .bool(clearsStack), .bool(showsDefault),
            .bool(immediate), .bool(always), .bool(opensPrimary), .bool(isMain)])
        replacesStack = plan["replace"] == .bool(true)
        style = requested ?? (plan["animated"] == .bool(true) ? .push : .none)
    }
}

struct NavigationTransition: Equatable {
    let style: ViewControllerStyle, abortsSwipe: Bool, removesPrevious: Bool

    var animated: Bool { style != .none }

    init(_ requested: ViewControllerStyle, attached: Bool, swiping: Bool, leavesStack: Bool, keepLeft: CGFloat) {
        if loomRustControls {
            let change = loom_nav_change(attached, requested != .none, requested == .push, swiping, leavesStack, keepLeft)
            (style, abortsSwipe, removesPrevious) = (change.animate ? requested : .none, change.abort, change.remove)
            return
        }
        let plan = ContainerLayout.evaluate("navigationTransition", [.bool(attached), .bool(requested != .none), .bool(requested == .push),
            .bool(swiping), .bool(leavesStack), .double(keepLeft)])
        style = plan["animate"] == .bool(true) ? requested : .none
        abortsSwipe = plan["abort"] == .bool(true)
        removesPrevious = plan["remove"] == .bool(true)
    }
}

enum NavigationDeparture: Equatable {
    case release, detach, stay

    init(isInStack: Bool, animated: Bool, keepLeft: CGFloat, previousKeepLeft: @autoclosure () -> CGFloat) {
        if loomRustControls {
            let step = loom_nav_depart(isInStack, animated, keepLeft, 0, false)
            let code = step == 3 ? loom_nav_depart(isInStack, animated, keepLeft, previousKeepLeft(), true) : step
            self = code == 0 ? .release : code == 1 ? .detach : .stay
        } else if !isInStack {
            self = .release
        } else if !animated || keepLeft == 0 || previousKeepLeft() > 0 {
            self = .detach
        } else {
            self = .stay
        }
    }
}

enum NavigationRelease: Equatable {
    case now, afterCommit, afterTransition

    init(isShown: Bool, replacedWith style: ViewControllerStyle?) {
        if loomRustControls {
            let code = loom_nav_release(isShown, style != nil, style != ViewControllerStyle.none)
            self = code == 0 ? .now : code == 1 ? .afterCommit : .afterTransition
            return
        }
        guard isShown, let style else {
            self = .now
            return
        }
        self = style == .none ? .afterCommit : .afterTransition
    }
}

enum NavigationTarget: Equatable {
    enum Action: String { case index, empty, close }

    case root, stay
    case screen(Int)

    init(_ action: Action, index: Int? = nil, depth: Int, locked: Bool, showsRoot: Bool) {
        if loomRustControls {
            let target = loom_nav_target(action == .close, action == .empty, index ?? 0, index != nil, depth, locked, showsRoot)
            self = target == -2 ? .root : target < 0 ? .stay : .screen(target)
            return
        }
        let plan = ContainerLayout.evaluate("navigationTarget", [.int(depth), index.map(Value.int) ?? .null, .bool(locked), .bool(showsRoot), .string(action.rawValue)])
        if plan["root"] == .bool(true) {
            self = .root
        } else if let index = plan["target"]?.asInt {
            self = .screen(index)
        } else {
            self = .stay
        }
    }
}

enum NavigationRemoval: Equatable {
    case ignore, returnToRoot
    case remove(showsPrevious: Bool)

    init(index: Int?, depth: Int, isRoot: Bool, opensNext: Bool) {
        if loomRustControls {
            let result = loom_nav_remove(isRoot, index ?? 0, index != nil, depth, opensNext)
            self = result == 0 ? .ignore : result == 2 ? .returnToRoot : .remove(showsPrevious: result == 3)
            return
        }
        guard !isRoot, let index else {
            self = .ignore
            return
        }
        let leavesTop = opensNext && index == depth - 1
        self = leavesTop && depth < 2 ? .returnToRoot : .remove(showsPrevious: leavesTop)
    }

    static func kept(through match: Int?) -> Int {
        loomRustControls ? loom_nav_kept(match ?? 0) : match.map { $0 + 1 } ?? 1
    }
}
