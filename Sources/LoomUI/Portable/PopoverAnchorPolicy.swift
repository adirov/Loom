import CLoomBridge
import LoomCore
import Foundation
import LoomGeometry

enum LoomPopoverAnchorPolicy {
    static let defaultCornerRadius: CGFloat = 10

    static func canPresent(hasParent: Bool, isDescendant: Bool, hasSuperview: Bool, hasAnchor: Bool, size: CGSize) -> Bool {
        if loomRustControls { return loom_popover_present(hasParent, isDescendant, hasSuperview, hasAnchor, size.width, size.height) }
        return hasParent && !isDescendant && !hasSuperview && hasAnchor
            && size.width.isFinite && size.height.isFinite && size.width > 0 && size.height > 0
    }

    static func hasValidSourceWindow(sourceHasWindow: Bool, sameWindow: Bool) -> Bool {
        sourceHasWindow && sameWindow
    }

    static func clippedAnchor(_ rect: CGRect, bounds: CGRect) -> CGRect {
        guard loomRustControls else { return rect.intersection(bounds) }
        let r = loom_popover_clip(.init(rect), .init(bounds))
        return r.width == 0 ? .null : CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
    }
}
