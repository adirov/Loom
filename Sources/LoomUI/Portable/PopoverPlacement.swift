import CLoomBridge
import LoomBridge
import LoomLayoutPlans
import Foundation
import LoomCore

public enum LoomPopoverEdge: String, CaseIterable { case above, below, left, right }

struct PopoverPlacement: Equatable {
    let body: CGRect, arrow: CGRect, side: String
    private static let floating: LoomBridgeObject? = {
        let bytes = [UInt8](LoomPlans.floating.encoded())
        return try? LoomBridgeObject(loom_popover_open(bytes, bytes.count))
    }()
    var arrowOrigin: CGPoint {
        let point = loom_popover_origin(.init(body), .init(arrow))
        return CGPoint(x: point.x, y: point.y)
    }

    init?(_ size: CGSize, at anchor: CGRect, in bounds: CGSize, edge: LoomPopoverEdge, arrow showsArrow: Bool, cornerRadius: CGFloat) {
        guard let plan = Self.floating, let index = LoomPopoverEdge.allCases.firstIndex(of: edge) else { return nil }
        let result = plan.use { loom_popover_position($0, size.width, size.height, .init(anchor), bounds.width, bounds.height, UInt8(index + 1), showsArrow, cornerRadius) }
        guard result.side != 0 else { return nil }
        func rect(_ r: LoomControlRect) -> CGRect { CGRect(x: r.x, y: r.y, width: r.width, height: r.height) }
        (body, arrow, side) = (rect(result.body), rect(result.arrow), LoomPopoverEdge.allCases[Int(result.side) - 1].rawValue)
    }
}
