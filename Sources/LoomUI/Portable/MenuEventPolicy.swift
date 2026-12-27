import CLoomBridge
import LoomCore

struct LoomMenuKeepOpenToken<Owner: AnyObject> {
    private weak var owner: Owner?

    mutating func arm(from candidates: [Owner], matching: (Owner) -> Bool) {
        if let match = candidates.last(where: matching) {
            owner = match
        }
    }

    mutating func consume(for candidate: Owner) -> Bool {
        guard let owner, owner === candidate else { return false }
        self.owner = nil
        return true
    }
}

enum LoomMenuEventPolicy {
    enum AppearMode: Equatable { case click, hover }
    enum EventKind: Equatable {
        case keyDown(UInt16), leftMouseDown, rightMouseDown, otherMouseDown, leftMouseUp, rightMouseUp
        case mouseMoved, mouseEntered, mouseExited, scrollWheel, other
        var code: UInt32 {
            switch self {
            case .keyDown(let key): return 65536 + UInt32(key)
            case .leftMouseDown: return 0
            case .rightMouseDown: return 1
            case .otherMouseDown: return 2
            case .leftMouseUp: return 3
            case .rightMouseUp: return 4
            case .mouseMoved: return 5
            case .mouseEntered: return 6
            case .mouseExited: return 7
            case .scrollWheel: return 8
            case .other: return 9
            }
        }
    }

    struct OutsideClickMonitorDecision: Equatable {
        let swallows: Bool
        let removesMonitor: Bool
    }

    enum Action: Equatable {
        case passThrough, swallow, handleKeyDown(swallowIfUnhandled: Bool), consumeOutsideDrag
        case closeAll(swallow: Bool), closeAllAsync, closeUnanimated(swallow: Bool), checkHover(swallow: Bool)
    }

    struct Context {
        var appearMode: AppearMode
        var consumeOutsideClick = false, blocksParentInput = false, usesWindowKeyboardRouting = false
        var inMenu = false, isSidePanel = false, isParentEvent = false, hasRoutedEvent = true
        var hasExpandedTopPanel = false, inExpandedTopPanel = false, isTopPanel = false
    }

    static func handsOffTopPanelInput(blocksParentInput: Bool, hasExpandedTopPanel: Bool, inExpandedTopPanel: Bool, fromParent: Bool, event: EventKind) -> Bool {
        if loomRustControls { return loom_menu_handoff(blocksParentInput, hasExpandedTopPanel, inExpandedTopPanel, fromParent, event.code) }
        guard blocksParentInput, hasExpandedTopPanel else { return false }
        if inExpandedTopPanel { return true }
        guard fromParent else { return false }
        switch event {
        case .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp:
            return true
        case let .keyDown(keyCode):
            return keyCode == 53
        default:
            return false
        }
    }

    static func outsideClickMonitor(sameButton: Bool, isDrag: Bool, isUp: Bool) -> OutsideClickMonitorDecision {
        if loomRustControls {
            let flags = loom_menu_monitor(sameButton, isDrag, isUp)
            return .init(swallows: flags & 1 != 0, removesMonitor: flags & 2 != 0)
        }
        guard sameButton else { return .init(swallows: false, removesMonitor: false) }
        if isDrag { return .init(swallows: true, removesMonitor: false) }
        return .init(swallows: isUp, removesMonitor: true)
    }

    static func route(_ event: EventKind, context: Context, interacted: inout Bool, consumeKeepOpen: () -> Bool = { false }) -> Action {
        if loomRustControls {
            let c = context
            let r = loom_menu_route(event.code, .init(hover: c.appearMode == .hover, consumeOutside: c.consumeOutsideClick, blocksParent: c.blocksParentInput,
                windowKeyboard: c.usesWindowKeyboardRouting, inMenu: c.inMenu, sidePanel: c.isSidePanel, parentEvent: c.isParentEvent,
                routed: c.hasRoutedEvent, expanded: c.hasExpandedTopPanel, inExpanded: c.inExpandedTopPanel, top: c.isTopPanel), interacted)
            interacted = r.interacted
            if r.consumeToken, consumeKeepOpen(), r.action == 5 { return .passThrough }
            switch r.action {
            case 1: return .swallow
            case 2: return .handleKeyDown(swallowIfUnhandled: r.swallow)
            case 3: return .consumeOutsideDrag
            case 4: return .closeAll(swallow: r.swallow)
            case 5: return .closeAllAsync
            case 6: return .closeUnanimated(swallow: r.swallow)
            case 7: return .checkHover(swallow: r.swallow)
            default: return .passThrough
            }
        }
        if context.isSidePanel { return .passThrough }
        let blockedParentEvent = context.blocksParentInput && context.isParentEvent
        if context.hasRoutedEvent, handsOffTopPanelInput(
            blocksParentInput: context.blocksParentInput,
            hasExpandedTopPanel: context.hasExpandedTopPanel,
            inExpandedTopPanel: context.inExpandedTopPanel,
            fromParent: blockedParentEvent,
            event: event
        ) {
            return .passThrough
        }
        switch event {
        case .keyDown:
            guard (context.isParentEvent && !context.usesWindowKeyboardRouting) || context.inMenu else { return .passThrough }
            return .handleKeyDown(swallowIfUnhandled: blockedParentEvent)
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            if context.inMenu { return .passThrough }
            if context.consumeOutsideClick { return .consumeOutsideDrag }
            if context.appearMode == .click {
                if (event == .rightMouseDown && context.isParentEvent && !blockedParentEvent) || event == .otherMouseDown {
                    return .closeUnanimated(swallow: blockedParentEvent)
                }
                interacted = true
            } else {
                return .closeAll(swallow: blockedParentEvent)
            }
            return blockedParentEvent ? .swallow : .passThrough
        case .leftMouseUp, .rightMouseUp:
            if event == .leftMouseUp, context.hasRoutedEvent, context.isTopPanel {
                return consumeKeepOpen() ? .passThrough : .closeAllAsync
            }
            if event == .leftMouseUp { _ = consumeKeepOpen() }
            if context.inMenu { return .passThrough }
            guard context.appearMode == .click else { return blockedParentEvent ? .swallow : .passThrough }
            let was = interacted
            interacted = true
            if was { return .closeAll(swallow: blockedParentEvent) }
            return blockedParentEvent ? .swallow : .passThrough
        case .mouseMoved:
            if !context.inMenu, context.appearMode == .hover {
                return .checkHover(swallow: blockedParentEvent)
            }
            return blockedParentEvent ? .swallow : .passThrough
        case .mouseEntered, .mouseExited, .scrollWheel:
            return blockedParentEvent ? .swallow : .passThrough
        case .other:
            return .passThrough
        }
    }
}
