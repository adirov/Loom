import CLoomBridge
import LoomCore
import Foundation
import LoomGeometry

enum LoomScrollMotionPlan {
    static func shouldCancelActiveNavigation(animated: Bool, duration: Double, hasActiveNavigation: @autoclosure () -> Bool) -> Bool {
        loom_scroll_decision(0, 0, animated, duration).cancel && hasActiveNavigation()
    }

    static func shouldInstallFlight(displacement: CGFloat, remaining: Double) -> Bool {
        loom_scroll_install(displacement, remaining)
    }

    static func resolvedVisibleOffsetY(scrollOffsetY: CGFloat, hasActiveNavigation: Bool, residualOffsetY: @autoclosure () -> CGFloat) -> CGFloat {
        guard hasActiveNavigation else { return scrollOffsetY }
        return loom_scroll_visible(scrollOffsetY, residualOffsetY())
    }

    static func resolvedScreenRate(_ rate: Int?) -> Int {
        loom_scroll_rate(rate ?? 0, rate != nil)
    }
}
