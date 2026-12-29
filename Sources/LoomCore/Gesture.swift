import Foundation

public enum LoomGestureArguments {
    public static func dragThreshold(for element: Element, default fallback: CGFloat) -> CGFloat { element.style.dragThreshold ?? fallback }
    public static func press(pressed: Bool, local: CGPoint) -> [Value] { [.bool(pressed), .double(Double(local.x)), .double(Double(local.y))] }
    public static func doubleTap(local: CGPoint) -> [Value] { [.double(Double(local.x)), .double(Double(local.y))] }
}

public struct LoomDragGesture {
    public var target: LoomGestureTarget
    public var start: CGPoint, grab: CGPoint
    public var active = false, reported = false
    public var samples = LoomDragSamples()

    public init(target: LoomGestureTarget, start: CGPoint, grab: CGPoint, time: Double? = nil) {
        (self.target, self.start, self.grab) = (target, start, grab)
        if let time { samples.add(start, at: time) }
    }

    public var element: Element? { target.element }
    public var last: CGPoint? { samples.last }

    @discardableResult
    public mutating func follow(in runtime: LoomRustSession) -> Element? { target.follow(in: runtime) }
    public mutating func sample(_ p: CGPoint, at time: Double) { samples.add(p, at: time) }
    public func reaches(_ p: CGPoint, threshold: CGFloat) -> Bool { LoomPressTravel.reaches(p, from: start, threshold: threshold) }

    public mutating func activate(to p: CGPoint, threshold: CGFloat) -> Bool {
        active = active || reaches(p, threshold: threshold)
        return active
    }

    public func finishes(at p: CGPoint, threshold: CGFloat) -> Bool { active || (threshold == 0 && reaches(p, threshold: 0)) }

    public mutating func arguments(for e: Element, to p: CGPoint, ended: Bool, time: Double, modifiers: Value) -> [Value] {
        let v = samples.velocity(at: time), began = !reported, side: CGFloat = e.rightToLeft ? -1 : 1
        reported = true
        let grabX = e.rightToLeft ? e.frame.width - grab.x : grab.x
        return [.double(Double(side * (p.x - start.x))), .double(Double(p.y - start.y)), .bool(ended),
                .double(Double(grabX)), .double(Double(grab.y)),
                .double(Double(side * v.x)), .double(Double(v.y)), .bool(began), modifiers]
    }
}

package extension LoomGestureHost {
    func endDrag() {
        guard gestures.drag != nil else { return }
        gestures.drag = nil
        dragDidEnd()
    }

    func gestureMouseDown(_ p: CGPoint, time: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        endDrag()
        if inputPage?.gesture(.dragBegin, at: p, time: time, extra: []) != nil { return }
        guard let (e, grab) = hit(runtime.root, p, { $0.style.onDrag != nil && !$0.style.disabled }), !yields(e, at: p) else { return }
        gestures.drag = LoomDragGesture(target: LoomGestureTarget(e, in: runtime), start: p, grab: grab, time: time)
        if runtime.pinchHandlers { updatePinchRouting() }
    }

    func armDragAfterLongPress(_ pressed: Element) {
        guard pressed.style.longPressDelay != nil, var g = gestures.drag, let e = g.target.element, !g.active, pressed === e || pressed.isDescendant(of: e) else { return }
        g.active = true
        gestures.drag = g
    }

    func dragThreshold(for e: Element) -> CGFloat { runtime.hasDragThresholds ? LoomGestureArguments.dragThreshold(for: e, default: dragThreshold) : dragThreshold }

    var pressSlop: CGFloat {
        guard runtime.hasDragThresholds, let e = gestures.drag?.target.element else { return dragThreshold }
        return dragThreshold(for: e)
    }

    func yields(_ e: Element, at p: CGPoint, scrollOnly: Bool = false) -> Bool {
        e.style.yieldsToControls && controlAbove(e, at: p, scrollOnly: scrollOnly)
    }

    func controlAbove(_ e: Element, at p: CGPoint, scrollOnly: Bool) -> Bool {
        e.isBelowControl(scrollOnly: scrollOnly, isInteractive: { self.isInteractive($0) }, hit: { self.hit(self.runtime.root, p, $0)?.0 })
    }

    func pointerDeclinesFocus(at p: CGPoint) -> Bool {
        guard runtime.declinesFocus else { return false }
        guard let top = hit(runtime.root, p, { $0.style.declinesFocus || $0.isPointerControl { self.isInteractive($0) } })?.0 else { return false }
        return top.style.declinesFocus
    }

    func gestureMouseDragged(_ p: CGPoint, time: TimeInterval = ProcessInfo.processInfo.systemUptime, modifiers: LoomModifierFlags? = nil) -> Bool {
        if let handled = inputPage?.gesture(.dragMove, at: p, time: time, extra: [.double(dragThreshold), .int(Int((modifiers ?? heldModifiers).rawValue))]) { return handled }
        guard var g = gestures.drag, let e = g.target.follow(in: runtime), let action = e.style.onDrag else { return false }
        g.sample(p, at: time)
        let started = g.activate(to: p, threshold: dragThreshold(for: e))
        gestures.drag = g
        guard started else { return false }
        dragWillBegin()
        tracksPointer = true
        deferOffscreenRows()
        let arguments = g.arguments(for: e, to: p, ended: false, time: time, modifiers: (modifiers ?? heldModifiers).names)
        gestures.drag = g
        runtime.perform(action: action, on: e, arguments: arguments)
        updateIfPending()
        tracksPointer = false
        return true
    }

    func doubleTapMouseUp(_ p: CGPoint, clicks: Int) {
        guard clicks == 2, let (e, local) = hit(runtime.root, p, { $0.style.onDoubleTap != nil && !$0.style.disabled }), let action = e.style.onDoubleTap else { return }
        runtime.perform(action: action, on: e, arguments: LoomGestureArguments.doubleTap(local: local), directInput: usesDirectInput)
    }

    func gestureMouseUp(_ p: CGPoint, time: TimeInterval = ProcessInfo.processInfo.systemUptime, modifiers: LoomModifierFlags? = nil) -> Bool {
        if let handled = inputPage?.gesture(.dragEnd, at: p, time: time, extra: [.double(dragThreshold), .int(Int((modifiers ?? heldModifiers).rawValue))]) { return handled }
        defer { endDrag() }
        guard var g = gestures.drag, let e = g.target.follow(in: runtime), let action = e.style.onDrag else { return false }
        guard g.finishes(at: p, threshold: dragThreshold(for: e)) else { return false }
        if g.last != p { g.sample(p, at: time) }
        runtime.perform(action: action, on: e, arguments: g.arguments(for: e, to: p, ended: true, time: time, modifiers: (modifiers ?? heldModifiers).names))
        return true
    }

    func gestureMagnify(at p: CGPoint, phase: LoomEventPhase, magnification: CGFloat) -> Bool { gesturePinch(.magnify, at: p, phase: phase, amount: magnification) }

    func gestureRotate(at p: CGPoint, phase: LoomEventPhase, degrees: CGFloat) -> Bool { gesturePinch(.rotate, at: p, phase: phase, amount: degrees) }

    func lookTarget(at p: CGPoint) -> Element? {
        guard runtime.lookHandlers, let e = hit(runtime.root, p, { $0.style.onLook != nil && !$0.style.disabled })?.0, !controlAbove(e, at: p, scrollOnly: false) else { return nil }
        return e
    }

    func pinchTarget(_ kind: LoomEventKind, at p: CGPoint) -> Element? {
        if let inputPage { return inputPage.target(of: kind == .rotate ? .rotate : .magnify, at: p) }
        return LoomPinchRule.target(
            active: nil,
            hit: { hit(runtime.root, p) { LoomPinchRule.action(kind, on: $0) != nil && !$0.style.disabled }?.0 },
            isBelowControl: { controlAbove($0, at: p, scrollOnly: false) })
    }

    func gesturePinch(_ kind: LoomEventKind, at p: CGPoint, phase: LoomEventPhase, amount: CGFloat) -> Bool {
        guard hearsPinches else { return false }
        gestures.pinchPoint = p
        if let handled = inputPage?.gesture(.pinch, at: p, time: nil, extra: [.bool(kind == .rotate), .int(Int(phase.rawValue)), .double(amount)]) { return handled }
        let ended = phase == .ended || phase == .cancelled
        if phase == .began || (phase.isEmpty && !gestures.isPinchResolved(for: kind)) {
            let resolved = activePointerTarget { LoomPinchRule.action(kind, on: $0) != nil } ?? pinchTarget(kind, at: p)
            gestures.setPinch(kind, target: resolved, resolved: true)
        }
        let target = gestures.pinchTarget(for: kind)
        if ended { gestures.setPinch(kind, target: nil, resolved: false) }
        guard let e = target, let action = LoomPinchRule.action(kind, on: e), let raw = pointInElement(p, of: e) else { return false }
        tracksPointer = true
        let local = CGPoint(x: logicalX(raw.x, in: e), y: raw.y)
        runtime.perform(action: action, on: e, arguments: LoomPinchRule.arguments(Double(amount), ended: ended, x: Double(local.x), y: Double(local.y), cancelled: phase == .cancelled))
        updateNow()
        tracksPointer = false
        return true
    }

    func pressBegin(at p: CGPoint, replacing: Bool = true) {
        guard runtime.pressHandlers, replacing || gestures.press == nil else { return }
        if replacing { pressEnd(at: nil) }
        guard let (e, local) = hit(runtime.root, p, { $0.style.onPress != nil && !$0.style.disabled }), let action = e.style.onPress, !yields(e, at: p) else { return }
        gestures.press = LoomGestureTarget(e, in: runtime)
        gestures.pressedPoint = p
        if runtime.pinchHandlers { updatePinchRouting() }
        runtime.perform(action: action, on: e, arguments: LoomGestureArguments.press(pressed: true, local: local), directInput: usesDirectInput)
    }

    func pressEnd(at p: CGPoint?) {
        let pressed = gestures.press?.follow(in: runtime)
        gestures.press = nil
        guard let e = pressed, let action = e.style.onPress else { return }
        let local = pointInElement(p ?? gestures.pressedPoint, of: e) ?? .zero
        runtime.perform(action: action, on: e, arguments: LoomGestureArguments.press(pressed: false, local: local), directInput: usesDirectInput)
    }

    func localPoint(_ p: CGPoint, in e: Element) -> CGPoint {
        let raw = pointInElement(p, of: e) ?? .zero
        return CGPoint(x: logicalX(raw.x, in: e), y: raw.y)
    }

    func logicalX(_ x: CGFloat, in e: Element) -> CGFloat {
        e.rightToLeft && !isMirrored(e) ? e.frame.width - x : x
    }

    func gestureScroll(at p: CGPoint, phase: LoomEventPhase, momentum: LoomEventPhase, dx: CGFloat, dy: CGFloat, timestamp: TimeInterval, precise: Bool = true, modifiers: LoomModifierFlags = [], inverted: Bool = false) -> Bool {
        guard hearsScrolls else { return false }
        gestures.scrollPoint = p
        switch gestures.scroll.route(phase: phase, momentum: momentum, find: { self.scrollHandler(at: p) }) {
        case .passes: return false
        case .swallowed: return true
        case let .delivers(delivery): return deliverScroll(to: delivery.element, at: p, dx: dx, dy: dy, timestamp: timestamp, precise: precise, phase: delivery.phase, momentum: delivery.momentum, modifiers: modifiers, inverted: inverted)
        }
    }

    func routeScroll(at p: CGPoint, phase: LoomEventPhase, dx: CGFloat, dy: CGFloat, timestamp: TimeInterval, precise: Bool, modifiers: LoomModifierFlags, find: () -> Element?) -> Element? {
        guard case let .delivers(delivery) = gestures.scroll.route(phase: phase, momentum: [], find: find),
              deliverScroll(to: delivery.element, at: p, dx: dx, dy: dy, timestamp: timestamp, precise: precise, phase: delivery.phase, momentum: delivery.momentum, modifiers: modifiers) else { return nil }
        return delivery.element
    }

    func scrollHandler(at p: CGPoint) -> Element? {
        if let inputPage { return inputPage.target(of: .scroll, at: p) }
        guard let e = hit(runtime.root, p, { $0.style.onScroll != nil && !$0.style.disabled })?.0, !yields(e, at: p, scrollOnly: true) else { return nil }
        return e
    }

    func cancelScrollGestures() {
        _ = gestureMagnify(at: gestures.pinchPoint, phase: .cancelled, magnification: 0)
        _ = gestureRotate(at: gestures.pinchPoint, phase: .cancelled, degrees: 0)
        let target = gestures.scroll.cancel()
        (gestures.magnifyTarget, gestures.rotateTarget) = (nil, nil)
        (gestures.magnifyResolved, gestures.rotateResolved) = (false, false)
        guard let e = target else { return }
        _ = deliverScroll(to: e, at: gestures.scrollPoint, dx: 0, dy: 0, timestamp: ProcessInfo.processInfo.systemUptime, precise: true, phase: "cancelled", modifiers: [])
    }

    func deliverScroll(to e: Element, at p: CGPoint, dx: CGFloat, dy: CGFloat, timestamp: TimeInterval, precise: Bool, phase: String = "", momentum: String = "", modifiers: LoomModifierFlags, inverted: Bool = false) -> Bool {
        guard LoomFocusTraversal.isVisible(e, in: runtime, forTab: false) || inputPage?.lends(e) == true, !e.style.disabled,
              let action = e.style.onScroll, let raw = pointInElement(p, of: e) else { return false }
        let local = CGPoint(x: logicalX(raw.x, in: e), y: raw.y)
        tracksPointer = true
        runtime.perform(action: action, on: e, arguments: LoomScrollRoute.arguments(for: e, dx: Double(dx), dy: Double(dy), at: local, phase: phase, momentum: momentum, time: timestamp, precise: precise, modifiers: modifiers.names, inverted: inverted))
        updateNow()
        tracksPointer = false
        return true
    }
}
