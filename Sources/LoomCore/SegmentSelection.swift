import Foundation

public struct LoomSegmentSelection: Equatable {
    public enum Change: Equatable {
        case keep
        case clear
        case move(to: CGFloat, animated: Bool)
    }

    public var index: Int?
    public var followedPosition: Double?

    public static func allowsNone(_ value: Double, overlapping: Bool) -> Bool { overlapping || value == -1 }

    public static func index(of value: Double, count: Int, overlapping: Bool) -> Int? {
        allowsNone(value, overlapping: overlapping) ? exactIndex(of: value, count: count) : nearestIndex(of: value, count: count)
    }

    static func exactIndex(of value: Double, count: Int) -> Int? {
        Int(exactly: value.rounded(.towardZero)).flatMap { $0 >= 0 && $0 < count ? $0 : nil }
    }

    public static func nearestIndex(of value: Double, count: Int) -> Int? {
        guard !value.isNaN, count > 0 else { return nil }
        let last = count - 1
        return value >= Double(last) ? last : Int(max(0, value))
    }

    public mutating func update(to next: Int?, position: Double?, shown: CGFloat?, count: Int, overlapping: Bool, contentChanged: Bool) -> Change {
        if next != index || overlapping && contentChanged, overlapping || next != nil {
            let wasSelected = index != nil
            let moved = position.flatMap { $0 != followedPosition ? Self.clamped($0, count: count) : nil }
            index = next
            followedPosition = position
            guard let next else { return .clear }
            let target = moved ?? CGFloat(next)
            return .move(to: target, animated: wasSelected && target == CGFloat(next))
        }
        guard let next, let position, position != followedPosition else { return .keep }
        followedPosition = position
        let target = Self.clamped(position, count: count)
        return target == shown ? .keep : .move(to: target, animated: target == CGFloat(next))
    }

    private static func clamped(_ position: Double, count: Int) -> CGFloat {
        min(max(CGFloat(position), 0), CGFloat(max(0, count - 1)))
    }
}
