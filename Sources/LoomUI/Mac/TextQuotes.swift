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
        ctx.translateBy(x: 0, y: rect.minY + rect.maxY)
        ctx.scaleBy(x: 1, y: -1)
        ctx.clip(to: rect, mask: icon)
        ctx.setFillColor(color)
        ctx.fill(rect)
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
                let path = CGMutablePath()
                path.move(to: CGPoint(x: bar.minX, y: bar.maxY))
                path.addLine(to: CGPoint(x: bar.minX, y: bar.minY + radius))
                path.addArc(tangent1End: CGPoint(x: bar.minX, y: bar.minY), tangent2End: CGPoint(x: bar.minX + radius, y: bar.minY), radius: radius)
                path.addLine(to: CGPoint(x: bar.maxX - radius, y: bar.minY))
                path.addArc(tangent1End: CGPoint(x: bar.maxX, y: bar.minY), tangent2End: CGPoint(x: bar.maxX, y: bar.minY + radius), radius: radius)
                path.addLine(to: CGPoint(x: bar.maxX, y: bar.maxY))
                path.closeSubpath()
                ctx.setFillColor(q.headerFill)
                ctx.addPath(path)
                ctx.fillPath()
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
        ctx.closePath()
        ctx.clip()
        guard let secondary else {
            ctx.setFillColor(tint)
            ctx.fill(bar)
            return
        }
        let stripes = TextQuoteStripes(secondaryAlpha: secondary.alpha, hasTertiary: tertiary != nil), monochrome = stripes.isMonochrome
        ctx.setFillColor(monochrome ? (tint.copy(alpha: tint.alpha * TextQuoteStripes.monochromeBaseAlpha) ?? tint) : tint)
        ctx.fill(bar)
        ctx.setFillColor(monochrome ? tint : secondary)
        func dashes(isTertiary: Bool) {
            for top in stripes.tops(in: bar, isTertiary: isTertiary) {
                let points = stripes.parallelogram(top, in: bar)
                ctx.move(to: points[0])
                for point in points.dropFirst() { ctx.addLine(to: point) }
                ctx.closePath()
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
