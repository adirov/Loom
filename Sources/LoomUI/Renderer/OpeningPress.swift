#if LOOM_PORTABLE
import Foundation
@_spi(LoomDesktop) import LoomUI

extension Screen {
    func tapOnPress(_ activate: () -> Void) {
        if let hostingView { hostingView.tapOnPress(activate) } else { activate() }
    }

    public func openingPressDidPresent() {
        _ = hostedPage?.readMotion()
        cancelLongPress()
        cancelReorder()
    }

    public func openingPressDidFinish(at point: CGPoint?) {
        gestures.drag = nil
        settlePress(at: point)
        for screen in sequence(first: self, next: \.parent) { screen.pressedChild = nil }
        loom_host_redraw()
    }
}
#else
extension Screen {
    func tapOnPress(_ activate: () -> Void) { activate() }
}
#endif
