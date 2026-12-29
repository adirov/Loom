import CLoomBridge
import LoomCore
import Foundation
import LoomCoreAnimation

enum LoomStageChange {
    case run(LoomBasicAnimation), stop, keep

    init(from model: Double, to target: Double, running: Bool, shown: @autoclosure () -> Double?, duration: TimeInterval, animated: Bool) {
        let from = running ? shown() ?? model : model
        switch loom_nav_stage_change(model, target, running, from, duration, animated) {
        case 1: self = .stop
        case 2: self = LoomBasicAnimation(from: from, to: target, duration: duration).map(Self.run) ?? .keep
        default: self = .keep
        }
    }
}

struct LoomHeaderRows {
    private var rows = LoomHeaderStep()
    var overflow: CGFloat { rows.overflow }

    mutating func add(height: CGFloat, realHeight: CGFloat) -> CGFloat {
        rows = loom_nav_header(rows.reserved, rows.bottom, height, realHeight)
        return rows.top
    }

    static func dismissal(top: CGFloat, height: CGFloat) -> CGFloat? {
        let travel = loom_nav_dismiss(top, height)
        return travel.isNaN ? nil : travel
    }
}
