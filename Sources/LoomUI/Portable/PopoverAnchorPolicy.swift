import CLoomBridge
import Foundation
import LoomGeometry

enum LoomPopoverAnchorPolicy {
    static let defaultCornerRadius: CGFloat = 10

    static func canPresent(hasParent: Bool, isDescendant: Bool, hasSuperview: Bool, hasAnchor: Bool, size: CGSize) -> Bool {
        loom_popover_present(hasParent, isDescendant, hasSuperview, hasAnchor, size.width, size.height)
    }

    static func hasValidSourceWindow(sourceHasWindow: Bool, sameWindow: Bool) -> Bool {
        loom_popover_source(sourceHasWindow, sameWindow)
    }

    static func clippedAnchor(_ rect: CGRect, bounds: CGRect) -> CGRect {
        let r = loom_popover_clip(.init(rect), .init(bounds))
        return r.width == 0 ? .null : CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
    }
}
