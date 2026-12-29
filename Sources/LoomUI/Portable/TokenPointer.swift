import CLoomBridge
import Foundation
import LoomCore

struct LoomTokenPress<Token: AnyObject> {
    enum Click { case remove(Token), select(Token) }

    private var pressed: LoomTokenHit<Token>?

    mutating func press(_ hit: LoomTokenHit<Token>?, enabled: Bool, placeholder: Bool) -> Bool {
        if enabled { pressed = hit }
        return loom_token_focuses(hit != nil, enabled, placeholder)
    }

    mutating func cancel() { pressed = nil }

    mutating func release(_ hit: @autoclosure () -> LoomTokenHit<Token>?, enabled: Bool) -> Click? {
        defer { pressed = nil }
        guard enabled, let pressed, let hit = hit() else { return nil }
        switch loom_token_click(hit.token === pressed.token, pressed.onClear, hit.onClear) {
        case 1: return .select(hit.token)
        case 2: return .remove(hit.token)
        default: return nil
        }
    }
}

struct LoomTokenScroll: Equatable {
    private(set) var offset: CGFloat = 0
    var content = LoomTokenFlow.minimumHeight
    var size: CGSize

    private var view: LoomTokenViewport { .init(offset: offset, content: content, width: size.width, height: size.height) }
    var limit: CGFloat { loom_token_limit(view) }
    var overflows: Bool { loom_token_overflows(view) }
    var bounds: CGRect { loom_token_bounds(view).tokenRect }
    var knob: CGRect? { LoomTokenFlow.knob(content: content, visible: size, offset: offset) }

    mutating func move(to y: CGFloat) -> Bool {
        let before = offset
        offset = CGFloat(loom_token_move(view, y))
        return before != offset
    }

    func wheelTarget(_ delta: CGFloat, precise: Bool) -> CGFloat {
        loom_token_wheel(view, delta, precise)
    }

    func hostRect(_ rect: CGRect, in frame: CGRect) -> CGRect {
        loom_token_host(view, .init(rect), .init(frame)).tokenRect
    }

    func visibleRect(_ rect: CGRect, in frame: CGRect) -> CGRect? {
        let visible = loom_token_visible(view, .init(rect), .init(frame)).tokenRect
        return visible.isEmpty ? nil : visible
    }
}
