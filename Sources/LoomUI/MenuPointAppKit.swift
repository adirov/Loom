import Foundation
import LoomCore

extension LoomView: @MainActor LoomMenuPointHost {
    func menuSegments(_ e: Element, at point: CGPoint) -> (x: CGFloat, slots: [CGRect])? {
        rustPage?.segmentSlots(e, at: point)
    }

    func tapModifiers(onPress: Bool) -> Value {
        let event: LoomInputEvent? = onPress ? LoomOpeningPress.event(for: self) : activationEvent
        return LoomView.keyModifiers(event?.eventModifiers ?? [])
    }

    @_spi(LoomTools) public func automationMenu(_ element: Element, at local: CGPoint? = nil) -> Bool {
        guard automationVisible(element), let target = element.menuOwner else { return false }
        return openMenu(target, at: menuPoint(element, at: local))
    }
}
