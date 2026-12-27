import Foundation
import LoomCore

public enum LoomPopoverEdge: String {
    case above, below, left, right
}

struct PopoverPlacement: Equatable {
    let body: CGRect
    let arrow: CGRect
    let side: String

    var arrowOrigin: CGPoint { CGPoint(x: arrow.minX - body.minX, y: arrow.minY - body.minY) }

    init?(_ size: CGSize, at anchor: CGRect, in bounds: CGSize, edge: LoomPopoverEdge, arrow showsArrow: Bool, cornerRadius: CGFloat) {
        guard !anchor.isEmpty else { return nil }
        let plan = ModalFloatingPlan.evaluate("popover", [
            .double(bounds.width), .double(bounds.height), .double(size.width), .double(size.height),
            .double(anchor.minX), .double(anchor.minY), .double(anchor.width), .double(anchor.height),
            .string(edge.rawValue), .int(showsArrow ? 8 : 0), .double(cornerRadius)
        ])
        body = plan.frame("body")
        guard body.width >= 2, body.height >= 2 else { return nil }
        arrow = plan.frame("arrow")
        side = plan.layoutName("edge")
    }

    static func visibleAnchor(_ target: Element, in visible: @autoclosure () -> CGRect, frame rect: (Element) -> CGRect) -> CGRect? {
        guard !target.style.hidden else { return nil }
        var frame = LoomPopoverAnchorPolicy.clippedAnchor(rect(target), bounds: visible())
        var ancestor = target.parent
        while let parent = ancestor {
            if parent.style.hidden { return nil }
            if parent.kind.isScroll || (parent.style.clip && !parent.kind.isTransparent) {
                frame = LoomPopoverAnchorPolicy.clippedAnchor(frame, bounds: rect(parent))
            }
            ancestor = parent.parent
        }
        return frame.isEmpty ? nil : frame
    }
}
