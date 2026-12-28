import LoomCore
import LoomGeometry

extension LoomTextFills {
    func roundedRect(_ rect: CGRect, radius: CGFloat, in ctx: CGContext) {
        let path = CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
        let solid = tracker.takeEmpty(LoomRect(rect)) ? LoomFillGeometry.solidParts(of: rect, radius: radius, under: ctx.ctm) : nil
        if let solid {
            ctx.setBlendMode(.copy)
            ctx.fill(solid)
            ctx.setBlendMode(.normal)
        }
        ctx.addPath(path)
        if let solid { ctx.addRects(solid) }
        ctx.fillPath(using: solid == nil ? .winding : .evenOdd)
    }
}
