import Foundation
import LoomCompiler
@testable import LoomCore

final class PinchMonitor: LoomEventMonitor {
    let handle: (LoomPinchEvent) -> Bool
    private(set) var isCancelled = false

    init(_ handle: @escaping (LoomPinchEvent) -> Bool) {
        self.handle = handle
    }

    func cancel() {
        isCancelled = true
    }
}

class GestureSurface: LoomGestureHost {
    let session: LoomLayoutSession
    var gestures = LoomGestureState()
    var dragThreshold: CGFloat = 3
    var heldModifiers: LoomModifierFlags = []
    var isInWindow = true
    var tracksPointer = false
    var monitors: [PinchMonitor] = []
    var finishedDrags = 0
    private let size = CGSize(width: 400, height: 300)

    init(_ source: String, rightToLeft: Bool = false) throws {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedMeasurer(), visibleRowsOnly: true)
        session.engine.rightToLeft = rightToLeft
        updateNow()
    }

    private(set) lazy var runtime = session.runtime

    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? {
        var inner = p
        if !e.kind.isTransparent {
            guard e.frame.contains(p) else { return nil }
            inner = CGPoint(x: p.x - e.frame.minX, y: p.y - e.frame.minY)
        }
        for child in e.children.reversed() {
            if let found = hit(child, inner, match) { return found }
        }
        return !e.kind.isTransparent && match(e) ? (e, inner) : nil
    }

    func isInteractive(_ e: Element) -> Bool {
        e.style.onTap != nil
    }

    func rect(of e: Element) -> CGRect {
        var frame = e.frame
        var parent = e.layoutParent
        while let ancestor = parent {
            frame.origin.x += ancestor.frame.minX
            frame.origin.y += ancestor.frame.minY
            parent = ancestor.layoutParent
        }
        return frame
    }

    func dragDidEnd() {
        finishedDrags += 1
    }

    func updateIfPending() {
        updateNow()
    }

    func updateNow() {
        _ = session.layout(in: size)
    }

    func monitorPinches(_ handle: @escaping (LoomPinchEvent) -> Bool) -> LoomEventMonitor? {
        let monitor = PinchMonitor(handle)
        monitors.append(monitor)
        return monitor
    }

    func number(_ name: String) -> Double {
        runtime.value(of: name)?.asDouble ?? .nan
    }

    func list(_ name: String) -> [Value] {
        if case let .list(items)? = runtime.value(of: name) { return items }
        return []
    }
}
