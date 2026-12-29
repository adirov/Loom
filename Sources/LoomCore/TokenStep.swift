import CLoomBridge
import Foundation

public struct LoomTokenStep: Equatable, Sendable {
    public enum Key: UInt8, Sendable { case left = 1, right, deleteBackward, insertNewline }
    public enum Action: Equatable, Sendable { case keep, select(Int?), edit, remove(Int), removeAtStart }

    public let action: Action
    public let handled: Bool

    private static func decode(_ value: LoomTokenAction) -> Action {
        switch value.tag {
        case 1: return .select(value.index < 0 ? nil : value.index)
        case 2: return .edit
        case 3: return .remove(value.index)
        case 4: return .removeAtStart
        default: return .keep
        }
    }

    public init(_ key: Key?, enabled: Bool, text: NSRange, selected: Int?, count: Int, removesAtStart: Bool) {
        let value = loom_token_step(key?.rawValue ?? 0, enabled, text.location, text.length, selected ?? -1, count, removesAtStart)
        action = Self.decode(value)
        handled = value.handled
    }

    public static func afterRemoving(_ index: Int, count: Int) -> Action {
        decode(loom_token_after_removing(index, count))
    }
}
