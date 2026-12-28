import Foundation
import CLoomBridge
import LoomCore

public enum LoomRevealEdge: String, Equatable {
    case top
    case bottom
}

public enum LoomRevealMode: Equatable {
    case centered(flash: Bool)
    case minimal(edge: LoomRevealEdge, previous: String?)
}

public final class LoomPendingReveal {
    public let id: String
    public let mode: LoomRevealMode
    public var waitingForLazyRows = false
    var listRevisions: [UInt64]?
    private var placementCompletion: (() -> Void)?

    public init(id: String, mode: LoomRevealMode, placementCompletion: (() -> Void)? = nil) {
        (self.id, self.mode, self.placementCompletion) = (id, mode, placementCompletion)
    }

    public func takePlacementCompletion() -> (() -> Void)? {
        defer { placementCompletion = nil }
        return placementCompletion
    }

    func finishPlacement() {
        guard let placed = takePlacementCompletion() else { return }
        if Thread.isMainThread { placed() } else { DispatchQueue.main.async(execute: placed) }
    }

    func leave(for next: LoomPendingReveal?) { if next !== self { takePlacementCompletion()?() } }

    enum Step: Equatable {
        case reschedule
        case wait
        case center(flash: Bool)
        case place(edge: LoomRevealEdge, previous: String?)
    }

    var isMinimal: Bool { if case .minimal = mode { return true }; return false }

    func isDue(isPresent: @autoclosure () -> Bool) -> Bool {
        loom_reveal_due(isMinimal, waitingForLazyRows) || isPresent()
    }

    func recheck(canPlace: @autoclosure () -> Bool) -> Bool {
        guard isMinimal else { return true }
        guard canPlace() else { return false }
        waitingForLazyRows = false
        return true
    }

    func step(replacedBy current: LoomPendingReveal?, isPresent: @autoclosure () -> Bool, realizes: @autoclosure () -> Bool) -> Step {
        var answer: UInt8 = 0
        while true {
            switch loom_reveal_pending(isMinimal, current === self, current?.id == id && current?.mode == mode, waitingForLazyRows, answer) {
            case 1: if case let .centered(flash) = mode { return .center(flash: flash) }; return .reschedule
            case 2: answer = isPresent() ? 4 : 1
            case 3: answer = realizes() ? 4 : 5
            case 4: if case let .minimal(edge, previous) = mode { return .place(edge: edge, previous: previous) }; return .reschedule
            case 5: waitingForLazyRows = true; return .wait
            default: return .reschedule
            }
        }
    }
}

public enum LoomMinimalRevealMath {
    public static func animationStart(
        presentedOffset: CGFloat?, target: CGFloat, viewportHeight: CGFloat, maxScrollOffset: CGFloat
    ) -> (offset: CGFloat, near: Bool)? {
        guard let presentedOffset else { return nil }
        if loomRustControls { let p = loom_reveal_launch(presentedOffset, target, viewportHeight, maxScrollOffset); return (CGFloat(p.value), p.possible) }
        if abs(presentedOffset - target) <= viewportHeight { return (presentedOffset, true) }
        let from = presentedOffset < target ? target - viewportHeight : target + viewportHeight
        return (min(max(0, from), maxScrollOffset), false)
    }

    public static func targetOffset(
        rowMinY: CGFloat, rowHeight: CGFloat, viewportMinY: CGFloat, viewportHeight: CGFloat,
        scrollOffsetY: CGFloat, contentSizeHeight: CGFloat, insetTop: CGFloat, insetBottom: CGFloat,
        maxScrollOffset: CGFloat, edge: LoomRevealEdge, previousHeight: CGFloat
    ) -> (offset: CGFloat, canAnimate: Bool) {
        if loomRustControls {
            let p = loom_reveal_minimal(rowMinY - viewportMinY, rowHeight, viewportHeight, scrollOffsetY, contentSizeHeight, insetTop, insetBottom, maxScrollOffset, edge == .top, previousHeight)
            return (p.value, p.possible)
        }
        let height = max(0, viewportHeight - insetBottom)
        let documentHeight = max(viewportHeight, contentSizeHeight - insetTop - insetBottom)
        let adjustedRowMinY = (rowMinY - viewportMinY + scrollOffsetY - insetTop).rounded()
        let relativeInset = edge == .top ? -previousHeight : previousHeight
        let edgeY = edge == .top ? adjustedRowMinY : adjustedRowMinY - (height - rowHeight)
        let roundedY = min(max(edgeY + relativeInset, -insetTop), documentHeight - height).rounded()
        let clippedY = min(roundedY, documentHeight - viewportHeight + insetBottom)
        let addition = edge == .top ? -insetTop : 0
        let offset = clippedY + addition + insetTop
        return (min(max(0, offset), maxScrollOffset), offset >= 0)
    }
}

struct LoomMinimalRevealAlignment {
    let row: Element
    let scroll: Element
    let edge: LoomRevealEdge
    let previous: Element?
    let presentedOffset: CGFloat?

    static func scroll(hiding row: Element) -> Element? {
        guard !row.style.hidden, let scroll = LoomRevealFlashGeometry.scrollAncestor(row) else { return nil }
        let frame = LoomFocusTraversal.absoluteFrame(row), viewport = LoomFocusTraversal.absoluteFrame(scroll)
        let geometry = LoomRevealGeometry(viewport: viewport.height, insetTop: scroll.contentInsetTop, insetBottom: scroll.contentInsetBottom, contentHeight: scroll.contentSize.height, scale: 1)
        return geometry.shows(rowY: frame.minY - viewport.minY, rowHeight: frame.height, offset: scroll.scrollOffset.y) ? nil : scroll
    }

    func animationStart() -> (offset: CGFloat, near: Bool)? {
        LoomMinimalRevealMath.animationStart(
            presentedOffset: presentedOffset, target: scroll.scrollOffset.y, viewportHeight: scroll.frame.height, maxScrollOffset: scroll.maxScrollOffset
        )
    }

    var target: (offset: CGFloat, canAnimate: Bool) {
        let frame = LoomFocusTraversal.absoluteFrame(row), viewport = LoomFocusTraversal.absoluteFrame(scroll)
        return LoomMinimalRevealMath.targetOffset(
            rowMinY: frame.minY, rowHeight: frame.height, viewportMinY: viewport.minY, viewportHeight: viewport.height,
            scrollOffsetY: scroll.scrollOffset.y, contentSizeHeight: scroll.contentSize.height, insetTop: scroll.contentInsetTop,
            insetBottom: scroll.contentInsetBottom, maxScrollOffset: scroll.maxScrollOffset, edge: edge, previousHeight: previous?.frame.height ?? 0
        )
    }

    var nextOffset: CGFloat? {
        let offset = target.offset
        return offset == scroll.scrollOffset.y ? nil : offset
    }
}
