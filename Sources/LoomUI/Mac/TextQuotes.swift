import Foundation
import LoomCore

extension TextQuote {
    func drawBar(in ctx: CGContext) {
        ctx.saveGState()
        LoomHostTextLayout.drawQuoteBar(ctx, frame: frame, radius: TextQuoteMetrics.radius, lineWidth: TextQuoteMetrics.bar, tint: color, secondary: secondary, tertiary: tertiary)
        ctx.restoreGState()
    }

    func drawIcon(_ icon: LoomPixelImage, at rect: CGRect, in ctx: CGContext) {
        ctx.saveGState()
        ctx.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: rect.minY + rect.maxY))
        ctx.clip(to: rect, mask: icon)
        ctx.setFillColor(color); ctx.fill(rect)
        ctx.restoreGState()
    }
}

extension TextBox {
    func drawQuotes(in ctx: CGContext, fills: LoomTextFills = LoomTextFills()) {
        let radius = TextQuoteMetrics.radius
        for q in quotes {
            ctx.setFillColor(q.fill)
            fills.roundedRect(q.frame, radius: radius, in: ctx)
            if let line = q.header, let bar = q.headerFrame {
                ctx.move(to: CGPoint(x: bar.minX, y: bar.maxY))
                ctx.addLine(to: CGPoint(x: bar.minX, y: bar.minY + radius))
                ctx.addArc(tangent1End: CGPoint(x: bar.minX, y: bar.minY), tangent2End: CGPoint(x: bar.minX + radius, y: bar.minY), radius: radius)
                ctx.addLine(to: CGPoint(x: bar.maxX - radius, y: bar.minY))
                ctx.addArc(tangent1End: CGPoint(x: bar.maxX, y: bar.minY), tangent2End: CGPoint(x: bar.maxX, y: bar.minY + radius), radius: radius)
                ctx.addLine(to: CGPoint(x: bar.maxX, y: bar.maxY))
                ctx.closePath(); ctx.setFillColor(q.headerFill); ctx.fillPath()
                line.draw(in: ctx, at: q.headerOrigin)
            }
            if let icon = q.icon { q.drawIcon(icon, at: iconFrame(icon, of: q), in: ctx) }
            q.drawBar(in: ctx)
        }
    }
}

public extension LoomHostTextLayout {
    static func drawQuoteBar(_ ctx: CGContext, frame: CGRect, radius: CGFloat, lineWidth: CGFloat, tint: CGColor, secondary: CGColor?, tertiary: CGColor?) {
        let bar = TextQuoteMetrics.barFrame(in: frame, width: lineWidth), clamped = TextQuoteStripes.radius(bar, maxRadius: radius)
        ctx.move(to: CGPoint(x: bar.minX, y: bar.minY + clamped))
        ctx.addArc(tangent1End: CGPoint(x: bar.minX, y: bar.minY), tangent2End: CGPoint(x: bar.minX + clamped, y: bar.minY), radius: clamped)
        ctx.addLine(to: CGPoint(x: bar.minX + clamped, y: bar.maxY))
        ctx.addArc(tangent1End: CGPoint(x: bar.minX, y: bar.maxY), tangent2End: CGPoint(x: bar.minX, y: bar.maxY - clamped), radius: clamped)
        ctx.closePath(); ctx.clip()
        guard let secondary else { ctx.setFillColor(tint); ctx.fill(bar); return }
        let stripes = TextQuoteStripes(secondaryAlpha: secondary.alpha, hasTertiary: tertiary != nil), monochrome = stripes.isMonochrome
        ctx.setFillColor(monochrome ? (tint.copy(alpha: tint.alpha * TextQuoteStripes.monochromeBaseAlpha) ?? tint) : tint)
        ctx.fill(bar)
        ctx.setFillColor(monochrome ? tint : secondary)
        func dashes(isTertiary: Bool) {
            for top in stripes.tops(in: bar, isTertiary: isTertiary) {
                ctx.addLines(between: stripes.parallelogram(top, in: bar))
                ctx.fillPath()
            }
        }
        dashes(isTertiary: false)
        if let tertiary {
            ctx.setFillColor(monochrome ? (tint.copy(alpha: TextQuoteStripes.monochromeTertiaryAlpha) ?? tint) : tertiary)
            dashes(isTertiary: true)
        }
    }
}
