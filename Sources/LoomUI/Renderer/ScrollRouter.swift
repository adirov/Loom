import Foundation

public enum ScrollAxis: String, Equatable, Sendable {
    case vertical
    case horizontal
}

public struct ScrollTarget: Equatable, Sendable {
    public let id: String
    public let axis: ScrollAxis
    public var offset: Double
    public let maxOffset: Double
    var mapsVerticalWheel = false
    var mirrorsVerticalWheel = false

    public init(id: String, axis: ScrollAxis, offset: Double, maxOffset: Double) {
        self.id = id
        self.axis = axis
        self.offset = offset.isFinite ? max(0, offset) : 0
        self.maxOffset = maxOffset.isFinite ? max(0, maxOffset) : 0
    }
}

public struct ScrollStep: Equatable, Sendable {
    public let targetID: String
    public let axis: ScrollAxis
    public let newOffset: Double
    public let consumed: Double

    public init(targetID: String, axis: ScrollAxis, newOffset: Double, consumed: Double) {
        self.targetID = targetID
        self.axis = axis
        self.newOffset = newOffset
        self.consumed = consumed
    }
}

public struct ScrollRouteResult: Equatable, Sendable {
    public let lockedAxis: ScrollAxis
    public let steps: [ScrollStep]
    public let unconsumed: Double
}

public struct ScrollRouter: Equatable, Sendable {
    public var lockedAxis: ScrollAxis?
    public var ownerID: String?
    public var lastEventTime: Double?
    public let gestureTimeout: Double
    private var claimed = false

    public init(gestureTimeout: Double = 0.25) {
        self.gestureTimeout = (gestureTimeout.isFinite && gestureTimeout > 0) ? gestureTimeout : 0.25
    }

    public mutating func reset() {
        lockedAxis = nil
        ownerID = nil
        lastEventTime = nil
        claimed = false
    }

    private func continues(at time: Double) -> Bool {
        guard time.isFinite, let last = lastEventTime else { return false }
        return time >= last && time - last <= gestureTimeout
    }

    public func isLocked(at time: Double) -> Bool { lockedAxis != nil && continues(at: time) }

    public func isClaimed(at time: Double) -> Bool { claimed && continues(at: time) }

    public func isOwned(by id: String, at time: Double) -> Bool { ownerID == id && continues(at: time) }

    public mutating func claim(at time: Double) {
        lockedAxis = .horizontal
        ownerID = nil
        lastEventTime = time
        claimed = true
    }

    public mutating func route(
        chain: [ScrollTarget],
        dx: Double,
        dy: Double,
        precise: Bool,
        time: Double
    ) -> ScrollRouteResult {
        let safeDX = dx.isFinite ? dx : 0
        let safeDY = dy.isFinite ? dy : 0
        if !precise || !continues(at: time) { reset() }
        claimed = false
        if time.isFinite { lastEventTime = time }

        var start = ownerID.flatMap { id in chain.firstIndex { $0.id == id && ($0.axis == .vertical || $0.maxOffset > 0) } }
        if start == nil {
            if lockedAxis == .horizontal, ownerID != nil { lockedAxis = nil }
            ownerID = nil
            start = lockedAxis.flatMap { axis in chain.firstIndex { $0.axis == axis && $0.maxOffset > 0 } }
        }
        let axis: ScrollAxis
        if let lockedAxis, start != nil {
            axis = lockedAxis
        } else {
            let strip = chain.firstIndex { $0.axis == .horizontal && $0.maxOffset > 0 }
            axis = strip.map { chain[$0].mapsVerticalWheel } == true || abs(safeDX) > abs(safeDY) ? .horizontal : .vertical
            start = axis == .horizontal ? strip : chain.firstIndex { $0.axis == .vertical && $0.maxOffset > 0 }
            lockedAxis = precise && start != nil ? axis : nil
        }

        var remaining = axis == .horizontal ? -safeDX : -safeDY
        guard let start else { return ScrollRouteResult(lockedAxis: axis, steps: [], unconsumed: remaining) }
        let redirect = chain[start].mapsVerticalWheel
        if redirect, safeDY != 0 { remaining = chain[start].mirrorsVerticalWheel ? safeDY : -safeDY }
        var steps: [ScrollStep] = []
        for target in chain[start...] where target.axis == axis {
            if abs(remaining) <= 1e-6 { break }
            let startOffset = min(max(0, target.offset), target.maxOffset)
            let clamped = min(max(0, startOffset + remaining), target.maxOffset)
            let consumed = clamped - startOffset
            if abs(consumed) > 1e-6 {
                steps.append(ScrollStep(targetID: target.id, axis: axis, newOffset: clamped, consumed: consumed))
                remaining -= consumed
                if precise, ownerID == nil {
                    ownerID = target.id
                }
            }
            if redirect { break }
        }

        return ScrollRouteResult(lockedAxis: axis, steps: steps, unconsumed: abs(remaining) <= 1e-6 ? 0 : remaining)
    }

    public static func pageOffset(
        offset: Double,
        maxOffset: Double,
        viewportHeight: Double,
        direction: Double
    ) -> Double {
        guard offset.isFinite, maxOffset.isFinite, viewportHeight.isFinite, direction.isFinite else {
            return 0
        }
        let maxClamped = max(0, maxOffset)
        let step = max(0, viewportHeight) * 0.9 * (direction >= 0 ? 1 : -1)
        return min(max(0, offset + step), maxClamped)
    }
}
