import CLoomBridge
import Foundation
import LoomCore

struct LoomCaughtScroll {
    let offset: CGFloat, overshoot: CGFloat?

    init(_ scroll: Element, residual: CGFloat) {
        if loomRustControls {
            let caught = loom_scroll_catch(scroll.scrollOffset.y, scroll.maxScrollOffset, residual)
            (offset, overshoot) = (CGFloat(caught.x), caught.y.isNaN ? nil : CGFloat(caught.y))
            return
        }
        let shown = scroll.scrollOffset.y + residual
        offset = scroll.clampedScrollOffset(shown)
        overshoot = abs(shown - offset) > 0.01 ? offset - shown : nil
    }
}
