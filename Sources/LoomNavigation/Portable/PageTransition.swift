import CLoomBridge
import Foundation
import LoomCore

public struct LoomPageMetrics: Equatable {
    public var keepLeft: CGFloat, keepIn: Bool, insetLeft: CGFloat, fullSlide: Bool, opaque: Bool
    fileprivate var route: LoomRouteInput { .init(keep: keepLeft, inset: insetLeft, full: fullSlide) }

    public init(keepLeft: CGFloat = 0, keepIn: Bool = false, insetLeft: CGFloat = 0, fullSlide: Bool = false, opaque: Bool = true) {
        (self.keepLeft, self.keepIn, self.insetLeft, self.fullSlide, self.opaque) = (keepLeft, keepIn, insetLeft, fullSlide, opaque)
    }

    public func keptLeft(in width: CGFloat) -> CGFloat {
        if loomRustControls { return loom_route_kept(keepLeft, width) }
        return NavigationLayout.evaluate("anchor", [.double(width), .double(keepLeft)]).dimension("x")
    }
}

public struct LoomPage<View> {
    public let view: View, backdrop: View
    public var metrics: LoomPageMetrics
    public var opaque: Bool { metrics.opaque }

    public init(view: View, backdrop: View, opaque: Bool) {
        (self.view, self.backdrop, metrics) = (view, backdrop, LoomPageMetrics(opaque: opaque))
    }
}

extension LoomPage where View: LoomHost {
    var hosted: LoomPage<LoomHost> {
        var page = LoomPage<LoomHost>(view: view, backdrop: backdrop, opaque: opaque)
        page.metrics = metrics
        return page
    }
}

public struct LoomStageGeometry: Equatable {
    public var width: CGFloat, exitX: CGFloat, slotLeading: CGFloat, slotTrailing: CGFloat
    fileprivate var stage: LoomStageInput { .init(width: width, exitX: exitX, leading: slotLeading, trailing: slotTrailing, depth: NavigationLayout.depth) }

    public init(width: CGFloat, exitX: CGFloat? = nil, slotLeading: CGFloat = 0, slotTrailing: CGFloat = 0) {
        (self.width, self.exitX, self.slotLeading, self.slotTrailing) = (width, exitX ?? width, slotLeading, slotTrailing)
    }

    private var layout: LoomRecord {
        NavigationLayout.evaluate("stage", [.double(width), .double(slotLeading), .double(slotTrailing)])
    }

    public var slotWidth: CGFloat { loomRustControls ? loom_route_width(stage) : layout.dimension("slot") }

    public func scaled(_ base: TimeInterval) -> TimeInterval {
        loomRustControls ? loom_route_duration(stage, base) : base * Double(layout.dimension("durationScale"))
    }
}

struct LoomTransitionStaging: Equatable {
    enum Page { case incoming, outgoing }

    struct Fade: Equatable {
        let page: Page, opacity: Float, duration: TimeInterval
    }

    let incomingBackdrop: Float?, outgoingBackdrop: Float?, fade: Fade
    private let isPush: Bool

    init(isPush: Bool, interactive: Bool, duration: TimeInterval) {
        self.isPush = isPush
        if loomRustControls {
            let plan = loom_nav_stage(isPush, interactive, duration)
            incomingBackdrop = plan.incoming < 0 ? nil : plan.incoming
            outgoingBackdrop = plan.outgoing < 0 ? nil : plan.outgoing
            fade = Fade(page: plan.enter ? .incoming : .outgoing, opacity: plan.alpha, duration: plan.duration)
            return
        }
        incomingBackdrop = interactive ? nil : isPush ? 0 : 1
        outgoingBackdrop = interactive ? nil : 1
        fade = Fade(page: isPush ? .incoming : .outgoing, opacity: isPush ? 1 : 0, duration: duration / 3)
    }

    func parksBeforeAttach(isAttached: Bool) -> Bool { loomRustControls ? loom_nav_park(isPush, isAttached) : isPush && !isAttached }
}

struct LoomPageFrameChange: Equatable {
    enum Step: UInt8, Equatable { case keep, place, animate }

    let slidesFrom: CGFloat?, growsFrom: CGRect?

    static func step(from current: CGRect, to target: CGRect, animated: Bool, hasLayer: Bool) -> Step {
        if loomRustControls { return Step(rawValue: loom_nav_step(.init(current), .init(target), animated, hasLayer)) ?? .keep }
        guard current != target else { return .keep }
        return animated && hasLayer ? .animate : .place
    }

    init(shownY: CGFloat, shownBounds: CGRect, placedY: CGFloat, placedBounds: CGRect) {
        let change = loomRustControls ? loom_nav_resize(shownY, .init(shownBounds), placedY, .init(placedBounds)) : nil
        slidesFrom = (change.map { $0 & 1 == 0 } ?? (shownY == placedY)) ? nil : shownY
        growsFrom = (change.map { $0 & 2 == 0 } ?? (shownBounds.size == placedBounds.size)) ? nil : shownBounds
    }
}

public struct LoomTransitionPlan: Equatable {
    public var incomingFrom: CGFloat, incomingTo: CGFloat, outgoingFrom: CGFloat, outgoingTo: CGFloat

    public init(incomingFrom: CGFloat, incomingTo: CGFloat, outgoingFrom: CGFloat, outgoingTo: CGFloat) {
        (self.incomingFrom, self.incomingTo, self.outgoingFrom, self.outgoingTo) = (incomingFrom, incomingTo, outgoingFrom, outgoingTo)
    }

    init(isPush: Bool, geometry: LoomStageGeometry, incoming: LoomPageMetrics, outgoing: LoomPageMetrics, outgoingX: CGFloat, interactiveX: CGFloat?, shift: CGFloat?) {
        if loomRustControls {
            let p = loom_route_transition(geometry.stage, isPush, incoming.route, outgoing.route, outgoingX, interactiveX ?? .nan, shift ?? .nan)
            (incomingFrom, incomingTo, outgoingFrom, outgoingTo) = (p.start, p.end, p.origin, p.target)
            return
        }
        let plan = NavigationLayout.evaluate("transition", [.bool(isPush), .double(geometry.width), .double(geometry.exitX),
            .double(geometry.slotWidth), .double(incoming.keepLeft), .double(outgoing.keepLeft), .double(incoming.insetLeft),
            .double(outgoingX), interactiveX.map { .double($0) } ?? .null, .bool(isPush ? incoming.fullSlide : outgoing.fullSlide),
            shift.map { .double($0) } ?? .null])
        incomingFrom = plan.dimension("start")
        incomingTo = plan.dimension("end")
        outgoingFrom = plan.dimension("origin")
        outgoingTo = plan.dimension("target")
    }
}

struct LoomSwipeBackPlan {
    struct Frame: Equatable {
        let activeX: CGFloat, previousX: CGFloat, activeOpacity: Float, travelled: CGFloat
    }

    let activeRestX: CGFloat, coversPrevious: Bool
    var previousRestX: CGFloat { previousStart + previousInset }
    private let width: CGFloat, previousStart: CGFloat, previousInset: CGFloat, fullSlide: Bool

    init(geometry: LoomStageGeometry, active: LoomPageMetrics, previous: LoomPageMetrics, shift: CGFloat?) {
        (width, fullSlide, previousInset) = (geometry.width, active.fullSlide, previous.insetLeft)
        if loomRustControls {
            let plan = loom_nav_back_plan(geometry.stage, active.route, previous.route, Double(shift ?? .nan))
            (activeRestX, previousStart, coversPrevious) = (CGFloat(plan.active), CGFloat(plan.previous), plan.covers)
            return
        }
        let keptLeft = active.keptLeft(in: geometry.width)
        activeRestX = keptLeft + active.insetLeft
        coversPrevious = keptLeft == 0
        previousStart = keptLeft > 0 ? 0 : NavigationLayout.retreat(width: geometry.slotWidth, fullSlide: active.fullSlide, shift: shift)
    }

    func frame(at delta: CGFloat) -> Frame {
        let swipe = NavigationLayout.swipePosition(delta: delta, width: width, activeX: activeRestX, previousX: previousStart, fullSlide: fullSlide)
        return Frame(activeX: swipe.position, previousX: swipe.previous + previousInset, activeOpacity: swipe.opacity,
                     travelled: swipe.position - activeRestX)
    }
}
