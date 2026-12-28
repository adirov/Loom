import CLoomBridge
import LoomCore

struct LoomMenuKeepOpenToken<Owner: AnyObject> {
    private weak var owner: Owner?

    mutating func arm(from candidates: [Owner], matching: (Owner) -> Bool) {
        let i = loom_menu_last_level(candidates.map { matching($0) ? 1 : 0 }, candidates.count, true)
        if i >= 0 { owner = candidates[i] }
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
        let swallows: Bool, removesMonitor: Bool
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
        return loom_menu_handoff(blocksParentInput, hasExpandedTopPanel, inExpandedTopPanel, fromParent, event.code)
    }

    static func outsideClickMonitor(sameButton: Bool, isDrag: Bool, isUp: Bool) -> OutsideClickMonitorDecision {
        let flags = loom_menu_monitor(sameButton, isDrag, isUp)
        return .init(swallows: flags & 1 != 0, removesMonitor: flags & 2 != 0)
    }

    static func route(_ event: EventKind, context: Context, interacted: inout Bool, consumeKeepOpen: () -> Bool = { false }) -> Action {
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
}
