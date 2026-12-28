import CLoomBridge
import Foundation
import LoomGeometry

package enum LoomListAnchor {
    package static func survivor(count: Int, inGrid: Bool, excluding moved: Set<ObjectIdentifier>, row: (Int) -> Element, at place: (Int) -> CGFloat?) -> (index: Int, y: CGFloat)? {
        func position(_ index: Int) -> CGFloat? { moved.contains(ObjectIdentifier(row(index))) ? nil : place(index) }
        let ys = (0..<count).map { Double(position($0) ?? .nan) }, index = loom_pin_survivor(ys, ys.count, inGrid)
        return index < 0 ? nil : (index, CGFloat(ys[index]))
    }

    package static func stable(_ ranks: [Int?]) -> Int? {
        firstLongest(count: ranks.count, value: { ranks[$0] }, precedes: <)
    }

    package static func stablePosition(count: Int, at position: (Int) -> CGFloat?) -> Int? {
        firstLongest(count: count, value: position, precedes: <=)
    }

    private static func firstLongest<T>(count: Int, value: (Int) -> T?, precedes: (T, T) -> Bool) -> Int? {
        var first: Int?, previous: T?
        for i in 0..<count {
            guard let current = value(i) else { continue }
            if let previous, !precedes(previous, current) { return firstAfterReorder(count: count, value: value, precedes: precedes) }
            if first == nil { first = i }
            previous = current
        }
        return first
    }

    private static func firstAfterReorder<T>(count: Int, value: (Int) -> T?, precedes: (T, T) -> Bool) -> Int? {
        var starts: [T] = []
        starts.reserveCapacity(count)
        var first: Int?
        for i in (0..<count).reversed() {
            guard let current = value(i) else { continue }
            let low = starts.prefixEnd { precedes(current, $0) }
            if low == starts.count { starts.append(current) } else { starts[low] = current }
            if low == starts.count - 1 { first = i }
        }
        return first
    }
}
