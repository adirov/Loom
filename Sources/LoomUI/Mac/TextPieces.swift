import Foundation
import LoomCore

extension TextPieceSlab {
    func clip(_ origin: CGFloat, _ ctx: CGContext, _ underline: CGRect?) -> CGRect {
        func snap(_ x: CGFloat) -> CGFloat {
            let position = origin + x
            guard abs(underline == nil ? position : x) < TextPieceSlab.edge else { return position }
            let d = ctx.convertToDeviceSpace(CGPoint(x: position, y: 0))
            return ctx.convertToUserSpace(CGPoint(x: d.x.rounded(), y: d.y)).x
        }
        let left = snap(minX), right = snap(maxX)
        return CGRect(x: left, y: underline?.minY ?? -TextPieceSlab.edge, width: right - left, height: underline?.height ?? (2 * TextPieceSlab.edge))
    }
}
