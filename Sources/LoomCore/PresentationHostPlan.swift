import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomPresentationHostPlan {
    public static let dropKey = "loom.flight.drop"
    public static let standInFadeKey = "loom.flight.standIn"
    public static let standInPollInterval = 0.05
    public static let standInFadeDuration = 0.1

    public static func hitTestParentPoint(local: CGPoint, bounds: CGRect, elementFrame: CGRect, isHidden: Bool, rendered: Bool) -> CGPoint? {
        guard !isHidden, rendered, bounds.contains(local) else { return nil }
        return CGPoint(x: local.x + elementFrame.minX, y: local.y + elementFrame.minY)
    }

    public static func originalFrame(elementFrame: CGRect, offset: CGPoint) -> CGRect {
        elementFrame.offsetBy(dx: offset.x, dy: offset.y)
    }

    public static func parkedFrame(snapshotFrame: CGRect?, launchFrame: CGRect) -> CGRect { snapshotFrame ?? launchFrame }

    public static func shouldMaskParked(cornerRadius: CGFloat) -> Bool {
        loom_flight_mask(cornerRadius)
    }

    public static func shouldReleaseOverlay(usesOverlay: Bool, hasDropAnimation: @autoclosure () -> Bool) -> Bool {
        loom_flight_release(usesOverlay, !usesOverlay && hasDropAnimation())
    }

    public static func shouldFadeStandIn(now: Double, until: Double, hasVisiblePixels: @autoclosure () -> Bool) -> Bool {
        (loom_flight_due(now, until)) || hasVisiblePixels()
    }
}
