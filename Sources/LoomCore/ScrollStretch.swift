import CLoomBridge
import LoomBridge
import Foundation

public struct LoomScrollStretch {
    public struct Track: Equatable {
        static let unbounded: CGFloat = 1e8

        let furthest: CGFloat, length: CGFloat, start: Bool, end: Bool
        package var edges: LoomScrollEdges { .init(limit: furthest, length: length, top: start, bottom: end) }

        init(furthest: CGFloat, length: CGFloat, start: Bool, end: Bool) {
            (self.furthest, self.length, self.start, self.end) = (furthest, length, start, end)
        }

        public init(_ scroll: Element, bounces: Bool = true) {
            let isStrip = scroll.kind == .hscroll, elastic = isStrip ? scroll.style.stripElastic : scroll.style.elastic, mirrored = isStrip && scroll.rightToLeft
            self.init(furthest: scroll.furthestScrollOffset, length: isStrip ? scroll.frame.width : scroll.frame.height,
                      start: bounces && (mirrored ? elastic.bottom : elastic.top), end: bounces && (mirrored ? elastic.top : elastic.bottom))
        }

        public func stretches(_ offset: CGFloat) -> Bool { loom_stretches(edges, offset) }

        public func reaches(_ offset: CGFloat) -> Bool { loom_stretch_reaches(edges, offset) }

        public func stretches(_ element: Element, by delta: CGFloat) -> Bool {
            loom_scroll_stretches(edges, element.kind.isScroll, element.scrollPosition, delta)
        }

        public func held(_ offset: CGFloat) -> CGFloat {
            loom_stretch_held(edges, offset)
        }

        package var geometry: ScrollRubberBandModel.Geometry {
            .init(minimumOffset: start ? 0 : -Double(Self.unbounded), maximumOffset: Double(max(0, furthest) + (end ? 0 : Self.unbounded)), clipHeight: Double(length))
        }

        package func glide(at time: Double, from offset: CGFloat, velocity: CGFloat, scale: CGFloat, frames: LoomGlideFrames? = nil) -> LoomGlidePlan {
            LoomGlidePlan(at: time, from: offset, velocity: velocity, maxY: furthest, clipHeight: length, bounceTop: start, bounceBottom: end, scale: scale, frames: frames)
        }
    }

    private var rust: LoomBridgeObject?
    var settling: LoomGlidePlan? { rust.flatMap { $0.use { LoomGlidePlan(loom_stretch_plan($0)) } } }

    @discardableResult
    private mutating func advance(_ action: UInt8, _ track: Track, _ offset: CGFloat, _ delta: CGFloat, _ scale: CGFloat, _ now: Double, event: LoomInputEvent? = nil) -> CGFloat {
        let tick = LoomStretchTick(track: track.edges, offset: offset, delta: delta, scale: scale, now: now, timestamp: event?.timestamp ?? 0, phase: UInt64(event?.eventPhase.rawValue ?? 0), action: action)
        let step = withExtendedLifetime(rust) { loom_stretch_advance(rust?.id ?? 0, tick) }
        rust = try? LoomBridgeObject(step.state)
        return step.offset
    }
    private var placed = (offset: CGFloat(0), over: CGFloat(0))

    public init() {}

    public var isSettling: Bool { rust?.use { loom_stretch_settling($0) } ?? false }

    package mutating func reset() { self = LoomScrollStretch() }

    package mutating func offset(after event: LoomInputEvent, from offset: CGFloat, along track: Track, scale: CGFloat, at now: Double) -> CGFloat {
        return advance(0, track, offset, event.scrollingDeltaX, scale, now, event: event)
    }

    public mutating func pull(from offset: CGFloat, by delta: CGFloat, along track: Track, scale: CGFloat) -> CGFloat {
        return advance(1, track, offset, delta, scale, 0)
    }

    package mutating func release(from offset: CGFloat, along track: Track, scale: CGFloat, at now: Double) {
        advance(2, track, offset, 0, scale, now)
    }

    public mutating func settle(from offset: CGFloat, velocity: CGFloat, along track: Track, scale: CGFloat, at now: Double) {
        advance(3, track, offset, velocity, scale, now)
    }

    public mutating func follow(_ track: Track, stretched: CGFloat) {
        advance(4, track, 0, stretched, 1, 0)
    }

    public mutating func settledOffset(at now: Double) -> CGFloat? {
        let y = advance(5, Track(furthest: 0, length: 0, start: false, end: false), 0, 0, 1, now)
        return y.isNaN ? nil : y
    }

    public func isPlaced(in element: Element) -> Bool {
        loom_scroll_placed(element.overscroll, placed.over, element.scrollPosition, placed.offset)
    }
    public mutating func place(in element: Element) { placed = (element.scrollPosition, element.overscroll) }
    public mutating func bounce(_ element: Element, by delta: CGFloat, since last: Double?, at now: Double, along track: Track, scale: CGFloat) {
        let speed = CGFloat(loom_scroll_bounce_speed(delta, now, last ?? .nan))
        settle(from: element.scrollPosition, velocity: speed, along: track, scale: scale, at: now)
        place(in: element)
    }
    public mutating func settledOffset(of element: Element, at now: Double) -> CGFloat? {
        follow(.init(element), stretched: element.overscroll)
        return settledOffset(at: now)
    }
}

public extension Element {
    var overscrollY: CGFloat { loom_scroll_elastic(scrollOffset.y, maxScrollOffset) }
}
