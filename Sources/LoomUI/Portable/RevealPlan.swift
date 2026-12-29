import Foundation
import LoomCore
import CLoomBridge

extension LoomRevealGeometry {
    func shows(rowY: CGFloat, rowHeight: CGFloat, offset: CGFloat) -> Bool {
        loom_reveal_shows(rowY, rowHeight, offset, insetTop, insetBottom, viewport)
    }
}
