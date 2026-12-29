import CLoomBridge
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

public struct ScrollRouteResult: Equatable, Sendable, RandomAccessCollection {
    public let lockedAxis: ScrollAxis
    fileprivate let head: ScrollStep?
    fileprivate let tail: [ScrollStep]
    public var startIndex: Int { 0 }
    public var endIndex: Int { head == nil ? 0 : tail.count + 1 }
    public subscript(index: Int) -> ScrollStep { index == 0 ? head! : tail[index - 1] }
    public var steps: [ScrollStep] { Array(self) }
    public let unconsumed: Double
}

public struct ScrollRouter: Equatable, Sendable {
    public var lockedAxis: ScrollAxis?
    public var ownerID: String?
    public var lastEventTime: Double?
    public let gestureTimeout: Double
    private var claimed = false

    public init(gestureTimeout: Double = 0.25) {
        self.gestureTimeout = loom_chain_begin(gestureTimeout, false, 0).timeout
    }

    private func state(_ owner: Int = -1) -> LoomChainState {
        LoomChainState(last: lastEventTime ?? 0, timeout: gestureTimeout, owner: owner, axis: lockedAxis.map { $0 == .horizontal ? 1 : 2 } ?? 0, timed: lastEventTime != nil, claimed: claimed)
    }

    private mutating func adopt(_ state: LoomChainState, _ chain: [ScrollTarget] = []) {
        lockedAxis = state.axis == 0 ? nil : state.axis == 1 ? .horizontal : .vertical
        lastEventTime = state.timed ? state.last : nil
        claimed = state.claimed
        ownerID = chain.indices.contains(state.owner) ? chain[state.owner].id : nil
    }

    public mutating func reset() { self = Self(gestureTimeout: gestureTimeout) }
    public func isLocked(at time: Double) -> Bool { loom_chain_status(state(), time) & 1 != 0 }
    public func isClaimed(at time: Double) -> Bool { loom_chain_status(state(), time) & 2 != 0 }
    public func isOwned(by id: String, at time: Double) -> Bool { loom_chain_status(state(ownerID == id ? 0 : -1), time) & 4 != 0 }
    public mutating func claim(at time: Double) { adopt(loom_chain_begin(gestureTimeout, true, time)) }

    @inline(__always) public mutating func route(chain: [ScrollTarget], dx: Double, dy: Double, precise: Bool, time: Double) -> ScrollRouteResult {
        let owner = ownerID.map { id in chain.firstIndex { $0.id == id } ?? chain.count } ?? -1
        func row(_ t: ScrollTarget) -> LoomChainTarget {
            LoomChainTarget(offset: t.offset, limit: t.maxOffset, consumed: 0, horizontal: t.axis == .horizontal, redirects: t.mapsVerticalWheel, mirrored: t.mirrorsVerticalWheel)
        }
        var first: ScrollStep?, others: [ScrollStep] = []
        func append(_ i: Int, _ target: LoomChainTarget) {
            guard target.consumed != 0 else { return }
            let step = ScrollStep(targetID: chain[i].id, axis: chain[i].axis, newOffset: target.offset, consumed: target.consumed)
            if first == nil { first = step } else { others.append(step) }
        }
        let result: LoomChainResult
        if chain.count <= 2 {
            let pair = loom_chain_short(state(owner), chain.isEmpty ? .init() : row(chain[0]), chain.count == 2 ? row(chain[1]) : .init(), chain.count, dx, dy, precise, time)
            result = pair.result
            append(0, pair.first)
            append(1, pair.second)
        } else {
            var rows = chain.map(row)
            result = loom_chain_route(state(owner), &rows, rows.count, dx, dy, precise, time)
            for i in rows.indices { append(i, rows[i]) }
        }
        adopt(result.next, chain)
        let axis: ScrollAxis = result.horizontal ? .horizontal : .vertical
        return ScrollRouteResult(lockedAxis: axis, head: first, tail: others, unconsumed: result.remaining)
    }

    public static func pageOffset(offset: Double, maxOffset: Double, viewportHeight: Double, direction: Double) -> Double {
        loom_chain_page(offset, maxOffset, viewportHeight, direction)
    }
}
