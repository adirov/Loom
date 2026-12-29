import Foundation
import LoomCore

enum LoomRevealRow {
    static func target(of row: CGRect, in scroll: Element, viewport: CGRect, scale: CGFloat) -> CGFloat? {
        let rowY = LoomRevealRuntimePlan.revealContentOffset(rowMinY: row.minY, scrollMinY: viewport.minY, scrollOffsetY: scroll.scrollOffset.y)
        let geometry = LoomRevealGeometry(viewport: scroll.frame.height, insetTop: scroll.contentInsetTop, insetBottom: scroll.contentInsetBottom, contentHeight: scroll.contentSize.height, scale: scale)
        return geometry.centeredOffset(rowY: rowY, rowHeight: row.height)
    }
}
