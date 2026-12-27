import CLoomBridge
import LoomCore
import Foundation
import LoomCoreAnimation

enum LoomStageChange {
    case run(LoomBasicAnimation), stop, keep

    init(from model: Double, to target: Double, running: Bool, shown: @autoclosure () -> Double?, duration: TimeInterval, animated: Bool) {
        let from = running ? shown() ?? model : model
        if loomRustControls {
            let step = loom_nav_stage_change(model, target, running, from, duration, animated)
            if step != 2 { self = step == 1 ? .stop : .keep; return }
        }
        if let animation = LoomBasicAnimation(from: from, to: target, duration: duration, animated: animated) {
            self = .run(animation)
        } else if running, !animated || !duration.isFinite || duration <= 0 || target != model {
            self = .stop
        } else {
            self = .keep
        }
    }
}

struct LoomHeaderRows {
    private var reserved: CGFloat = 0, bottom: CGFloat = 0, extra: CGFloat = 0
    var overflow: CGFloat { loomRustControls ? extra : max(0, bottom - reserved) }

    mutating func add(height: CGFloat, realHeight: CGFloat) -> CGFloat {
        if loomRustControls {
            let step = loom_nav_header(reserved, bottom, height, realHeight)
            (reserved, bottom, extra) = (CGFloat(step.reserved), CGFloat(step.bottom), CGFloat(step.overflow))
            return step.top
        }
        let top = max(reserved, bottom)
        bottom = top + realHeight
        reserved += height
        return top
    }

    static func dismissal(top: CGFloat, height: CGFloat) -> CGFloat? {
        if loomRustControls { let travel = loom_nav_dismiss(top, height); return travel.isNaN ? nil : travel }
        let travel = height + top
        return travel == 0 ? nil : travel
    }
}
