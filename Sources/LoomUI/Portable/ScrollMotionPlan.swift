import CLoomBridge
import LoomCore
import Foundation
import LoomGeometry

enum LoomScrollMotionPlan {
    static let defaultDuration: Double = 0.35
    static let defaultScreenRate: Int = 60

    static func shouldCancelActiveNavigation(animated: Bool, duration: Double, hasActiveNavigation: @autoclosure () -> Bool) -> Bool {
        (loomRustControls ? loom_scroll_decision(0, 0, animated, duration).cancel : !animated || duration <= 0) && hasActiveNavigation()
    }

    static func shouldInstallFlight(displacement: CGFloat, remaining: Double) -> Bool {
        loomRustControls ? loom_scroll_install(displacement, remaining) : displacement != 0 && remaining > 0
    }

    static func resolvedVisibleOffsetY(scrollOffsetY: CGFloat, hasActiveNavigation: Bool, residualOffsetY: @autoclosure () -> CGFloat) -> CGFloat {
        guard hasActiveNavigation else { return scrollOffsetY }
        return loomRustControls ? loom_scroll_visible(scrollOffsetY, residualOffsetY()) : scrollOffsetY + residualOffsetY()
    }

    static func resolvedScreenRate(_ rate: Int?) -> Int {
        loomRustControls ? loom_scroll_rate(rate ?? 0, rate != nil) : rate ?? defaultScreenRate
    }
}
