import Foundation
import LoomCore

extension LoomView {
    @_spi(LoomDesktop) public func checksWindowPointer(_ element: Element) -> Bool {
        element.style.windowPointerPress || usesWindowPointerForPressTarget?(element) == true
    }

    @_spi(LoomDesktop) public func windowPointerHit(_ target: Element?, in pressWindow: LoomPlatformWindow?, at location: CGPoint? = nil) -> (cursor: CGPoint, local: CGPoint)? {
        guard let pressWindow, window === pressWindow, !isHiddenOrHasHiddenAncestor,
              target?.style.disabled != true, let contentView = pressWindow.contentView else { return nil }
        let cursor = location ?? pressWindow.mouseLocationOutsideOfEventStream
        let point = convert(cursor, from: nil)
        guard visibleRect.contains(point) else { return nil }
        let contentPoint = contentView.superview?.convert(cursor, from: nil) ?? cursor
        guard contentView.hitTest(contentPoint) === self else { return nil }
        guard let target else { return (cursor, point) }
        return pressedHit(target, at: point).map { (cursor, $0) }
    }

    @_spi(LoomDesktop) public func pressedHit(_ element: Element, at point: CGPoint) -> CGPoint? {
        if requiresTopmostPressTarget?(element) == true {
            guard let (target, local) = hit(runtime.root, point, isInteractive), target === element else { return nil }
            return local
        }
        return hit(runtime.root, point, { $0 === element })?.1
    }
}
