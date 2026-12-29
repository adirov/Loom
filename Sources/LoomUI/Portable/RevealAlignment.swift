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
        let start = loom_reveal_launch(presentedOffset, target, viewportHeight, maxScrollOffset)
        return (CGFloat(start.value), start.possible)
    }
}
