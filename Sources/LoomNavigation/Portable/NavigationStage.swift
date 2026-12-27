import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

public struct LoomSectionMotion: Equatable {
    public var duration: TimeInterval, timing: LoomStageTiming, shift: CGFloat?

    public init(duration: TimeInterval, timing: LoomStageTiming, shift: CGFloat? = nil) {
        self.duration = max(0, duration)
        self.timing = timing
        self.shift = shift.map { max(0, $0) }
    }
}

extension LoomNavigationStage {
    public static var standardHeaderMotion: LoomSectionMotion {
        LoomSectionMotion(duration: NavigationLayout.metrics.dimension("header"), timing: LoomStageTiming(name: LoomStageCurve(rawValue: NavigationLayout.metrics.layoutName("headerCurve"))))
    }
    public static var headerMotion = standardHeaderMotion

    public struct Header<View> {
        public let view: View, height: CGFloat, realHeight: CGFloat

        public init(view: View, height: CGFloat, realHeight: CGFloat) {
            self.view = view
            self.height = height
            self.realHeight = realHeight
        }
    }

    @discardableResult
    public func layoutHeaders<View: LoomHost>(_ headers: [Header<View>], x: CGFloat, width: CGFloat, place: (View, CGRect) -> Void) -> CGFloat {
        var rows = LoomHeaderRows()
        for header in headers {
            let top = rows.add(height: header.height, realHeight: header.realHeight)
            let settle = keepHeader(header.view)
            place(header.view, CGRect(x: x, y: top, width: width, height: header.realHeight))
            settle()
        }
        return rows.overflow
    }

    public func raiseHeaders<View: LoomHost>(_ headers: [Header<View>]) {
        for header in headers {
            insert(header.view, above: true, relativeTo: nil)
        }
    }

    public static var directionDidChange: Notification.Name { LoomInterfaceDirection.didChange }

    public static var rightToLeft: Bool {
        get { LoomInterfaceDirection.isRightToLeft }
        set { LoomInterfaceDirection.isRightToLeft = newValue }
    }

    public static func pageX(_ x: CGFloat, width: CGFloat, in containerWidth: CGFloat) -> CGFloat {
        NavigationLayout.pageX(x, width: width, in: containerWidth, rightToLeft: rightToLeft)
    }

    public static var sectionMotion: LoomSectionMotion?

    public static func retreat(width: CGFloat, fullSlide: Bool) -> CGFloat {
        NavigationLayout.retreat(width: width, fullSlide: fullSlide, shift: sectionMotion?.shift)
    }

    public static func swipePosition(delta: CGFloat, width: CGFloat, activeX: CGFloat, previousX: CGFloat, fullSlide: Bool) -> (position: CGFloat, previous: CGFloat, opacity: Float) {
        NavigationLayout.swipePosition(delta: delta, width: width, activeX: activeX, previousX: previousX, fullSlide: fullSlide)
    }
}

extension LoomSwipeTracker {
    public init?(_ event: LoomInputEvent, inverted: Bool) {
        guard let scroll = Scroll(event) else { return nil }
        self.init(scroll, inverted: inverted, rightToLeft: LoomNavigationStage.rightToLeft)
    }

    public func advanced(by event: LoomInputEvent?, inverted: Bool, width: CGFloat, flings: Bool) -> Self? {
        advanced(by: event.flatMap(Scroll.init), inverted: inverted, rightToLeft: LoomNavigationStage.rightToLeft, width: width, flings: flings)
    }
}

extension LoomSwipeTracker.Scroll {
    init?(_ event: LoomInputEvent) {
        guard event.eventKind == .scroll else { return nil }
        self.init(phase: event.eventPhase, deltaX: event.scrollingDeltaX, deltaY: event.scrollingDeltaY, time: event.timestamp)
    }
}

public extension LoomNavigationStage {
    static func installLayoutTokens(_ tokens: [String: Int]) { NavigationLayout.install(tokens) }
}

public struct LoomPageMotion {
    public var duration: TimeInterval, timing: LoomStageTiming?
}

extension LoomStageGeometry {
    public func motion(base: TimeInterval) -> LoomPageMotion {
        if let section = LoomNavigationStage.sectionMotion {
            return LoomPageMotion(duration: section.duration, timing: section.timing)
        }
        return LoomPageMotion(duration: scaled(base), timing: nil)
    }
}

extension LoomTransitionPlan {
    public init(isPush: Bool, geometry: LoomStageGeometry, incoming: LoomPageMetrics, outgoing: LoomPageMetrics, outgoingX: CGFloat, interactiveX: CGFloat?) {
        self.init(isPush: isPush, geometry: geometry, incoming: incoming, outgoing: outgoing, outgoingX: outgoingX,
                  interactiveX: interactiveX, shift: LoomNavigationStage.sectionMotion?.shift)
    }
}

extension LoomNavigationStage {
    public func logicalX(of page: LoomHost) -> CGFloat {
        Self.pageX(page.frame.minX, width: page.frame.width, in: frame.width)
    }

    func place(_ page: LoomHost, at x: CGFloat) {
        page.moveOnStage(to: CGPoint(x: Self.pageX(x, width: page.frame.width, in: frame.width), y: page.frame.minY))
    }

    func slide(_ page: LoomHost, to x: CGFloat, duration: TimeInterval, animated: Bool = true, curve: LoomStageCurve? = nil, timing: LoomStageTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        Self.move(page, to: Self.pageX(x, width: page.frame.width, in: frame.width), duration: duration, animated: animated, curve: curve, timing: timing, completion: completion)
    }

    public func transition<View: LoomHost>(isPush: Bool, incoming: LoomPage<View>, outgoing: LoomPage<View>, plan: LoomTransitionPlan, motion: LoomPageMotion, interactive: Bool, commit: () -> Void, updateHeaders: () -> Void, outgoingFinished: @escaping (Bool) -> Void, incomingFinished: @escaping (Bool) -> Void) {
        let staging = LoomTransitionStaging(isPush: isPush, interactive: interactive, duration: motion.duration)
        if let opacity = staging.incomingBackdrop { incoming.backdrop.stageOpacity = opacity }
        if let opacity = staging.outgoingBackdrop { outgoing.backdrop.stageOpacity = opacity }
        commit()

        let incomingUnderlay = incoming.opaque ? nil : underlay(in: incoming.view)
        let outgoingUnderlay = outgoing.opaque ? nil : underlay(in: outgoing.view)

        let parksBeforeAttach = staging.parksBeforeAttach(isAttached: incoming.view.isPlaced)
        if parksBeforeAttach {
            place(incoming.view, at: plan.incomingFrom)
        }
        let reveal = prepareTransition(to: incoming.view, from: outgoing.view, isPush: isPush, updateHeaders: updateHeaders)

        LoomStageTransaction.begin()
        defer {
            reveal()
            LoomStageTransaction.commit()
        }
        place(outgoing.view, at: plan.outgoingFrom)
        if !parksBeforeAttach {
            place(incoming.view, at: plan.incomingFrom)
        }

        let fade = staging.fade
        if fade.page == .incoming {
            Self.fade(incoming.backdrop, to: fade.opacity, duration: fade.duration, animated: true, curve: nil, timing: motion.timing)
        }
        slide(outgoing.view, to: plan.outgoingTo, duration: motion.duration, timing: motion.timing, completion: { [weak outgoingUnderlay] finished in
            outgoingUnderlay?.removeFromSuperlayer()
            outgoingFinished(finished)
        })
        slide(incoming.view, to: plan.incomingTo, duration: motion.duration, timing: motion.timing, completion: { [weak incomingUnderlay] finished in
            incomingUnderlay?.removeFromSuperlayer()
            incomingFinished(finished)
        })
        if fade.page == .outgoing {
            Self.fade(outgoing.backdrop, to: fade.opacity, duration: fade.duration, animated: true, curve: nil, timing: motion.timing)
        }
    }
}

public final class LoomSwipeBack {
    private final class Underlay {
        weak var layer: LoomHostLayer?

        init(_ layer: LoomHostLayer) {
            self.layer = layer
        }
    }

    private var underlays: [Underlay] = []

    public func removeUnderlays() {
        let views = underlays
        underlays.removeAll()
        for underlay in views {
            underlay.layer?.removeFromSuperlayer()
        }
    }

    public func begin<View: LoomHost>(on stage: LoomNavigationStage, active: LoomPage<View>, previous: LoomPage<View>) {
        stage.insert(previous.view, above: false, relativeTo: active.view)
        removeUnderlays()
        if !previous.opaque, let underlay = stage.underlay(in: previous.view) {
            underlays.append(Underlay(underlay))
        }
        if !active.opaque, let underlay = stage.underlay(in: active.view) {
            underlays.append(Underlay(underlay))
        }
    }

    public func update(on stage: LoomNavigationStage, delta: CGFloat, geometry: LoomStageGeometry, active: LoomHost, activeMetrics: LoomPageMetrics, previous: LoomHost, previousMetrics: LoomPageMetrics) -> CGFloat {
        let plan = LoomSwipeBackPlan(geometry: geometry, active: activeMetrics, previous: previousMetrics, shift: LoomNavigationStage.sectionMotion?.shift)
        let frame = plan.frame(at: delta)
        stage.place(active, at: frame.activeX)
        stage.place(previous, at: frame.previousX)
        active.stageOpacity = frame.activeOpacity
        return frame.travelled
    }

    public func cancel(on stage: LoomNavigationStage, geometry: LoomStageGeometry, active: LoomHost, activeMetrics: LoomPageMetrics, previous: LoomHost, previousMetrics: LoomPageMetrics, duration: TimeInterval, curve: LoomStageCurve?, animated: Bool, previousStillHidden: @escaping () -> Bool) {
        let plan = LoomSwipeBackPlan(geometry: geometry, active: activeMetrics, previous: previousMetrics, shift: LoomNavigationStage.sectionMotion?.shift)
        let motion = geometry.motion(base: duration)
        stage.slide(active, to: plan.activeRestX, duration: motion.duration, animated: animated, curve: curve, timing: motion.timing)
        LoomNavigationStage.fade(active, to: 1, duration: motion.duration / 2, animated: animated, curve: .easeOut, timing: motion.timing)
        stage.slide(previous, to: plan.previousRestX, duration: motion.duration, animated: animated, curve: curve, timing: motion.timing, completion: { [weak self, weak previous] completed in
            if completed {
                self?.removeUnderlays()
            }
            if completed, plan.coversPrevious, previousStillHidden() {
                previous?.removeFromSuperview()
            }
        })
    }
}
