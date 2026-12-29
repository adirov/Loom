import Foundation

package enum ChartPieHoverPolicy {
    package static func shouldTick(animated: Bool, reduceMotion: @autoclosure () -> Bool) -> Bool {
        animated && !reduceMotion()
    }
}

package enum ChartMotionTickPolicy {
    case settle, startTicking, snap

    package static func sync(animate: Bool, hasRenderedOnce: Bool, isMoving: @autoclosure () -> Bool) -> Self {
        if !animate || !hasRenderedOnce { return .settle }
        return isMoving() ? .startTicking : .snap
    }
}
