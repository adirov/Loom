import Foundation
import LoomCore

extension LoomView: @MainActor LoomMenuPointHost {
    func menuSegments(_ e: Element, at point: CGPoint) -> (x: CGFloat, slots: [CGRect])? {
        guard let layer = e.renderObject as? SegmentsLayer else { return nil }
        return (layer.convert(point, from: content).x, layer.slotFrames)
    }

    func tapModifiers(onPress: Bool) -> Value {
        let event: LoomInputEvent? = LoomMenuPointHostPolicy.selectsOpeningPressEvent(onPress: onPress) ? LoomOpeningPress.event(for: self) : activationEvent
        return LoomView.keyModifiers(event?.eventModifiers ?? [])
    }

    @_spi(LoomTools) public func automationMenu(_ element: Element, at local: CGPoint? = nil) -> Bool {
        var resolvedTarget: Element?
        guard LoomMenuPointHostPolicy.canOpenAutomationMenu(
            isVisible: automationVisible(element),
            hasTarget: {
                resolvedTarget = menuTarget(element)
                return resolvedTarget != nil
            }()
        ), let target = resolvedTarget else { return false }
        return openMenu(target, at: menuPoint(element, at: local))
    }
}
