import Foundation

public struct LoomGestureTarget {
    public weak var element: Element?
    private let anchor: LoomLazyAnchor?

    public init(_ element: Element, in runtime: LoomRustSession) {
        self.element = element
        anchor = LoomLazyAnchor.capture(for: element, in: runtime)
    }

    public mutating func current(in runtime: LoomRustSession) -> Element? {
        if let anchor { element = anchor.resolve(current: element, in: runtime) }
        return element
    }

    @discardableResult
    public mutating func follow(in runtime: LoomRustSession) -> Element? {
        if anchor != nil { return current(in: runtime) }
        return element.flatMap { LoomLazyAnchor.isAttached($0, in: runtime) ? $0 : nil }
    }
}

package struct LoomGestureState {
    package var drag: LoomDragGesture?
    package var press: LoomGestureTarget?
    package var pressedPoint: CGPoint = .zero
    package weak var magnifyTarget: Element?, rotateTarget: Element?
    package var magnifyResolved = false, rotateResolved = false
    package var pinchMonitor: LoomEventMonitor?
    package var scroll = LoomScrollRoute()
    package var scrollPoint: CGPoint = .zero
    var pinchPoint: CGPoint = .zero

    package init() {}

    package var isActive: Bool { drag?.active == true || magnifyTarget != nil || rotateTarget != nil }

    package func pinchTarget(for kind: LoomEventKind) -> Element? { kind == .rotate ? rotateTarget : magnifyTarget }

    func isPinchResolved(for kind: LoomEventKind) -> Bool { kind == .rotate ? rotateResolved : magnifyResolved }

    mutating func setPinch(_ kind: LoomEventKind, target: Element?, resolved: Bool) {
        if kind == .rotate { (rotateTarget, rotateResolved) = (target, resolved) }
        else { (magnifyTarget, magnifyResolved) = (target, resolved) }
    }
}

package enum LoomPageGesture: Int { case pinch = 16, dragBegin, dragMove, dragEnd }
package enum LoomPageInput { case scroll, swipe, reveal, magnify, rotate }

package protocol LoomInputPage: AnyObject {
    var monitorsPinches: Bool { get }
    func gesture(_ kind: LoomPageGesture, at point: CGPoint, time: Double?, extra: [Value]) -> Bool?
    func target(of input: LoomPageInput, at p: CGPoint) -> Element?
    func pager(at point: CGPoint) -> Element?
    func keepPage(_ index: Int, in pager: Element)
    func blocksPaging(_ point: CGPoint) -> Bool
    func lends(_ e: Element) -> Bool
}

package protocol LoomGestureHost: AnyObject {
    var inputPage: LoomInputPage? { get }
    var runtime: LoomRustSession { get }
    var gestures: LoomGestureState { get set }
    var dragThreshold: CGFloat { get }
    var heldModifiers: LoomModifierFlags { get }
    var isInWindow: Bool { get }
    var tracksPointer: Bool { get set }
    var usesDirectInput: Bool { get }

    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)?
    func isInteractive(_ e: Element) -> Bool
    func isBusy(_ e: Element) -> Bool
    func isMirrored(_ e: Element) -> Bool
    func rect(of e: Element) -> CGRect
    func pointInElement(_ p: CGPoint, of e: Element) -> CGPoint?
    func dragWillBegin()
    func deferOffscreenRows()
    func dragDidEnd()
    func updateIfPending()
    func updateNow()
    func monitorPinches(_ handle: @escaping (LoomPinchEvent) -> Bool) -> LoomEventMonitor?
}

package extension LoomGestureHost {
    var inputPage: LoomInputPage? { nil }
    var hearsScrolls: Bool { runtime.scrollHandlers || inputPage != nil }
    var hearsPinches: Bool { runtime.pinchHandlers || inputPage != nil }
    var heldModifiers: LoomModifierFlags { [] }
    var isInWindow: Bool { false }
    var usesDirectInput: Bool { false }
    func isBusy(_ e: Element) -> Bool { runtime.hasBusy && e.isInBusySubtree }
    func isMirrored(_ e: Element) -> Bool { false }
    func pointInElement(_ p: CGPoint, of e: Element) -> CGPoint? {
        let origin = rect(of: e).origin
        return CGPoint(x: p.x - origin.x, y: p.y - origin.y)
    }
    func dragWillBegin() {}
    func deferOffscreenRows() {}
    func dragDidEnd() {}
    func updateIfPending() {}
    func monitorPinches(_ handle: @escaping (LoomPinchEvent) -> Bool) -> LoomEventMonitor? { nil }
}
