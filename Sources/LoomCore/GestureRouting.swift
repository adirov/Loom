import CLoomBridge
import Foundation

public enum LoomPinchRule {
    public static func action(_ kind: LoomEventKind, on e: Element) -> Int32? {
        kind == .rotate ? e.style.onRotate : e.style.onMagnify
    }

    public static func target(active: Element?, hit: () -> Element?, isBelowControl: (Element) -> Bool) -> Element? {
        if let active { return active }
        guard let found = hit(), !(found.style.yieldsToControls && isBelowControl(found)) else { return nil }
        return found
    }

    public static func arguments(_ amount: Double, ended: Bool, x: Double, y: Double, cancelled: Bool) -> [Value] {
        [.double(amount), .bool(ended), .double(x), .double(y), .bool(cancelled)]
    }
}

public struct LoomViewSwipe {
    public static func takes(_ e: Element) -> Bool { e.style.onSwipe != nil && !e.style.disabled }
    public static func direction(for dx: CGFloat, rightToLeft: Bool) -> Int { (dx > 0) != rightToLeft ? -1 : 1 }

    public static func triggered(_ e: Element, dx: CGFloat) -> (action: Int32, direction: Int)? {
        guard abs(dx) > 50, !e.style.disabled, let action = e.style.onSwipe else { return nil }
        return (action, direction(for: dx, rightToLeft: e.rightToLeft))
    }

    public private(set) weak var target: Element?
    public private(set) var deltaX: CGFloat = 0
    public init() {}
    public mutating func wheel(phase: LoomEventPhase, dx: CGFloat, dy: CGFloat, hit: () -> Element?) -> (consumed: Bool, fired: (Element, Int32, Int)?) {
        if loomRustControls {
            let old = target, step = loom_view_swipe(UInt64(phase.rawValue), dx, dy, deltaX, old != nil, old?.style.disabled == false, old?.rightToLeft ?? false)
            deltaX = step.distance
            target = step.probe ? hit() : step.keep ? old : nil
            if step.direction != 0, let old, let action = old.style.onSwipe { return (step.consumed, (old, action, Int(step.direction))) }
            return (step.consumed && (!step.probe || target != nil), nil)
        }
        switch phase {
        case .began:
            deltaX = 0; target = abs(dy) > abs(dx) ? nil : hit()
            return (target != nil && dy == 0, nil)
        case .changed:
            guard target != nil else { return (false, nil) }
            if deltaX == 0, abs(dy) > abs(dx) { target = nil; return (false, nil) }
            deltaX += dx
            return (deltaX != 0, nil)
        case .ended:
            guard let e = target else { return (false, nil) }
            let dx = deltaX; reset()
            return (true, Self.triggered(e, dx: dx).map { (e, $0.action, $0.direction) })
        case .cancelled: reset(); return (false, nil)
        default: return (false, nil)
        }
    }

    public mutating func reset() { target = nil; deltaX = 0 }
}

package extension LoomGestureHost {
    func activePointerTarget(_ handles: (Element) -> Bool) -> Element? {
        for candidate in [gestures.drag?.follow(in: runtime), gestures.press?.follow(in: runtime)] {
            if let e = candidate, !e.style.disabled, !isBusy(e), handles(e) { return e }
        }
        return nil
    }

    func updatePinchRouting() {
        let needed = runtime.pinchHandlers && isInWindow
            && (activePointerTarget { $0.style.onMagnify != nil || $0.style.onRotate != nil } != nil || gestures.magnifyTarget != nil || gestures.rotateTarget != nil)
        if needed, gestures.pinchMonitor == nil {
            gestures.pinchMonitor = monitorPinches { [weak self] in self?.routePinch($0) == true }
        } else if !needed, let monitor = gestures.pinchMonitor {
            monitor.cancel()
            gestures.pinchMonitor = nil
        }
    }

    func endPinchRouting() {
        endDrag()
        updatePinchRouting()
    }

    func routePinch(_ event: LoomPinchEvent) -> Bool {
        let handled: Bool
        switch event.kind {
        case .magnify: handled = gestureMagnify(at: event.location, phase: event.phase, magnification: event.amount)
        case .rotate: handled = gestureRotate(at: event.location, phase: event.phase, degrees: event.amount)
        }
        updatePinchRouting()
        return handled
    }
}
