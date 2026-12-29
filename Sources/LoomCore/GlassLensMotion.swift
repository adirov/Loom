import CLoomBridge
import Foundation
import LoomBridge

private extension LoomControlRect {
    var lensFrame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

private extension LoomTabClock {
    init(_ grid: MetalGlassSegmentedLens.FrameGrid?) {
        self.init(origin: grid?.origin ?? 0, period: grid?.period ?? 0, window: grid?.callbackWindow ?? 0,
                  offset: grid?.startOffset ?? 0, present: grid != nil, live: grid?.live ?? false)
    }
}

enum GlassLensMotion {
    static let tabHold = loom_tab_motion_hold()

    static func start(_ id: UInt64, _ receipt: Double, _ replaying: Bool, _ grid: MetalGlassSegmentedLens.FrameGrid?, _ timer: () -> Double?) -> LoomTabQueue {
        let tick = !replaying && grid == nil ? timer() : nil
        let event = LoomTabStart(receipt: receipt, timer: tick ?? 0, replaying: replaying, has_timer: tick != nil)
        let targets = grid?.known ?? []
        return loom_tab_motion_start(id, event, LoomTabClock(grid), targets, targets.count)
    }

    static func startTime(receipt: Double, replaying: Bool, grid: MetalGlassSegmentedLens.FrameGrid?, timerTime: @autoclosure () -> Double?) -> Double? {
        let next = start(0, receipt, replaying, grid, timerTime)
        return next.started ? next.time : nil
    }

    static func spring(centerDelta: Double, from: Double, to: Double) -> MetalGlassSpring {
        let s = loom_tab_motion_spring(centerDelta, from, to)
        return MetalGlassSpring(response: s.response, dampingFraction: s.damping)
    }
}

struct GlassLensFlex {
    fileprivate var model: LoomBridgeObject

    init(tabs: Bool = false) {
        guard let object = try? LoomBridgeObject(loom_tab_motion_new(tabs)) else { preconditionFailure() }
        model = object
    }

    fileprivate mutating func change<T>(_ body: (UInt64) -> T) -> T {
        if !isKnownUniquelyReferenced(&model) {
            guard let copy = try? LoomBridgeObject(model.use(loom_tab_motion_copy)) else { preconditionFailure() }
            model = copy
        }
        return model.use(body)
    }

    static func soft(_ value: Double, in range: ClosedRange<Double>) -> Double {
        loom_tab_motion_soft(value, range.lowerBound, range.upperBound)
    }

    func isSettled(at time: Double) -> Bool { model.use { loom_tab_flex_settled($0, time) } }

    mutating func follow(_ center: Double, from start: Double, size: CGSize, lifted: Bool, at time: Double, period: Double) {
        change { loom_tab_motion_follow($0, center, start, Double(size.width), Double(size.height), lifted, time, period) }
    }

    func apply(to frame: CGRect, at time: Double) -> CGRect {
        model.use { loom_tab_motion_apply($0, .init(frame), time).lensFrame }
    }
}

public struct LoomThumbLensPose: Equatable {
    public let start: CGRect
    public let frame: CGRect
    public let isLifted: Bool

    public var progress: CGFloat { isLifted ? 1 : 0 }

    public func thumbOpacity(covered: Bool) -> Float { isLifted && covered ? 0 : 1 }
}

public struct LoomGlassLensSprings {
    private var flex: GlassLensFlex
    private var pending = false
    public private(set) var isPlaced = false
    public var followsTabs: Bool {
        didSet {
            let tabs = followsTabs
            flex.change { loom_tab_motion_follows($0, tabs) }
        }
    }

    public init(followsTabs: Bool = false) {
        self.followsTabs = followsTabs
        flex = GlassLensFlex(tabs: followsTabs)
    }

    public mutating func place(_ frame: CGRect, progress: Double) {
        flex.change { loom_tab_motion_place($0, .init(frame), progress) }
        pending = false
        isPlaced = true
    }

    public mutating func move(to frame: CGRect, progress: Double, receipt: Double) {
        flex.change { loom_tab_motion_move($0, .init(frame), progress, receipt) }
        pending = true
    }

    public mutating func startQueued(replaying: Bool, grid: @autoclosure () -> MetalGlassSegmentedLens.FrameGrid?, timerTime: @autoclosure () -> Double?) {
        while pending {
            let next = flex.change { GlassLensMotion.start($0, 0, replaying, grid(), timerTime) }
            pending = next.pending
            if !next.started { break }
        }
    }

    public mutating func start(until time: Double) {
        if pending { pending = flex.change { loom_tab_motion_until($0, time) } }
    }

    private func sample(_ mode: UInt32, _ time: Double, _ grid: MetalGlassSegmentedLens.FrameGrid?, _ frame: CGRect = .zero) -> LoomTabSample {
        let times = grid?.known ?? [], links = grid?.linkTimes ?? []
        return flex.model.use { loom_tab_motion_sample($0, mode, time, .init(frame), LoomTabClock(grid), times, times.count, links, links.count) }
    }

    public func frame(at time: Double, grid: MetalGlassSegmentedLens.FrameGrid?) -> CGRect { sample(LOOM_TAB_FRAME, time, grid).plain.lensFrame }
    public func progress(at time: Double, grid: MetalGlassSegmentedLens.FrameGrid?) -> Double { sample(LOOM_TAB_PROGRESS, time, grid).progress }
    public func optics(at time: Double, grid: MetalGlassSegmentedLens.FrameGrid?) -> Double { sample(LOOM_TAB_OPTICS, time, grid).optics }
    public func isSettled(at time: Double) -> Bool { flex.model.use { loom_tab_motion_settled($0, time) } }

    private mutating func follow(_ s: LoomTabSample, at time: Double, period: Double?, center: (CGRect) -> Double) -> CGRect {
        let shown = s.shown.lensFrame, goal = s.goal.lensFrame
        let current = center(shown), start = center(goal)
        flex.change { loom_tab_motion_centers($0, current, start, s.progress, time, period ?? 0, period != nil) }
        return shown
    }

    public mutating func flexed(_ frame: CGRect, at time: Double, grid: MetalGlassSegmentedLens.FrameGrid?, center: (CGRect) -> Double = { Double($0.midX) }) -> CGRect {
        guard followsTabs else { return frame }
        let s = sample(LOOM_TAB_FLEX, time, grid, frame)
        return follow(s, at: time, period: grid?.period, center: center)
    }

    public mutating func presentation(at time: Double) -> (frame: CGRect, size: CGSize, optics: Double, lift: Double, moves: Bool) {
        start(until: time)
        let s = flex.change { loom_tab_motion_sample($0, LOOM_TAB_DESKTOP, time, .init(), .init(), nil, 0, nil, 0) }
        return (s.shown.lensFrame, s.plain.lensFrame.size, s.optics, s.progress, !s.settled)
    }

    package mutating func presentation(at time: Double, grid: MetalGlassSegmentedLens.FrameGrid?, still: Bool,
                                       center: (CGRect) -> Double) -> (frame: CGRect, size: CGSize, optics: Double, lift: Double) {
        let s = sample(still ? LOOM_TAB_STILL : LOOM_TAB_SHEET, time, grid)
        let frame = still || !followsTabs ? s.plain.lensFrame : follow(s, at: time, period: grid?.period, center: center)
        return (frame, s.plain.lensFrame.size, s.optics, s.progress)
    }

    public mutating func remove() {
        flex.change(loom_tab_motion_remove)
        pending = false
        isPlaced = false
    }
}
