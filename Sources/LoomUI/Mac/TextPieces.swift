import Foundation
import LoomCore

extension TextBox {
    func pieceDevice(_ position: CGFloat, x: CGFloat, in ctx: CGContext) -> CGFloat {
        guard abs(x) < TextPieceSlab.edge else { return position }
        let d = ctx.convertToDeviceSpace(CGPoint(x: position, y: 0))
        return ctx.convertToUserSpace(CGPoint(x: d.x.rounded(), y: d.y)).x
    }

    func drawPiece(_ range: TextPieceRange, recolored: Bool, color: CGColor, in ctx: CGContext) {
        for (line, o) in zip(lines, origins) {
            for run in line.glyphRuns {
                let slabs = run.isRightToLeft ? range.slabs(of: run) : nil
                let parts = slabs == nil ? range.parts(of: run) : []
                guard !(slabs?.isEmpty ?? parts.isEmpty) else { continue }
                if recolored {
                    let fill = runInk(run.attributes) ?? color
                    if fill.alpha == 0 { continue }
                    ctx.setFillColor(fill)
                }
                if let slabs {
                    for slab in slabs {
                        let minX = pieceDevice(o.x + slab.minX, x: o.x + slab.minX, in: ctx), maxX = pieceDevice(o.x + slab.maxX, x: o.x + slab.maxX, in: ctx)
                        guard maxX > minX else { continue }
                        ctx.saveGState()
                        ctx.clip(to: CGRect(x: minX, y: -TextPieceSlab.edge, width: maxX - minX, height: 2 * TextPieceSlab.edge))
                        run.draw(in: ctx, at: o)
                        ctx.restoreGState()
                    }
                    continue
                }
                for part in parts { run.draw(in: ctx, at: o, glyphs: part) }
            }
        }
        if recolored { ctx.setFillColor(color) }
    }
}
