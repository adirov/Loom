import CLoomBridge
import Foundation

public enum LoomTextDropAction: UInt8, Equatable {
    case none
    case copy
    case move
    case generic
}

public struct LoomTextDropOffer {
    public var copy: Bool
    public var move: Bool
    public var generic: Bool

    public init(local modifiers: LoomModifierFlags) {
        let offer = loom_drop_local(UInt32(truncatingIfNeeded: modifiers.rawValue))
        self.init(copy: offer.copy, move: offer.move, generic: offer.generic)
    }

    public init(copy: Bool = false, move: Bool = false, generic: Bool = false) {
        (self.copy, self.move, self.generic) = (copy, move, generic)
    }
}

public enum LoomTextDrop {
    public static let threshold: CGFloat = 3

    public static func isInside(_ index: Int, dragged: NSRange?) -> Bool {
        loom_drop_inside(index, dragged?.location ?? -1, dragged?.length ?? 0)
    }

    public static func action(offer: LoomTextDropOffer, fromSelf: Bool) -> LoomTextDropAction {
        LoomTextDropAction(rawValue: loom_drop_action(offer.copy, offer.move, offer.generic, fromSelf)) ?? .none
    }

    public static func movable(_ dragged: NSRange?, action: LoomTextDropAction, length: Int) -> NSRange? {
        removedAtTheEnd(dragged, movedAway: action == .move, length: length)
    }

    public static func index(_ index: Int, afterRemoving dragged: NSRange) -> Int {
        loom_drop_after(index, dragged.location, dragged.length)
    }

    public static func removedAtTheEnd(_ dragged: NSRange?, movedAway: Bool, length: Int) -> NSRange? {
        loom_drop_removed(dragged?.location ?? -1, dragged?.length ?? 0, movedAway, length) ? dragged : nil
    }

    public static func offer(withinApplication: Bool, isEditable: Bool) -> LoomTextDragOffer {
        let offer = loom_drag_offer(withinApplication, isEditable)
        return LoomTextDragOffer(copy: offer.copy, move: offer.move, delete: offer.remove)
    }

    public static func range(_ dragged: NSRange, afterEditing edited: NSRange, changeInLength delta: Int) -> NSRange? {
        let start = loom_drop_follow(dragged.location, dragged.length, edited.location, edited.length, delta)
        return start < 0 ? nil : NSRange(location: start, length: dragged.length)
    }
}

public struct LoomTextDragOffer: Equatable {
    public var copy: Bool
    public var move: Bool
    public var delete: Bool

    public init(copy: Bool = false, move: Bool = false, delete: Bool = false) {
        (self.copy, self.move, self.delete) = (copy, move, delete)
    }
}
