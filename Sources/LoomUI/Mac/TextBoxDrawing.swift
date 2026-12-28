import Foundation
import LoomCore
import CLoomBridge

extension TextBox {
    private static func ink(covering range: NSRange, in colors: [(range: NSRange, color: CGColor)]) -> CGColor? {
        colors.first { $0.range.location <= range.location && $0.range.location + $0.range.length >= range.location + range.length }?.color
    }

    func draw(in ctx: CGContext, color: CGColor, height: CGFloat, backingScale: CGFloat = 1, selection: (range: NSRange, color: CGColor)? = nil, spoiler: SpoilerMode = .hidden, isolated: Bool = false, onEmptyCanvas: Bool = false, within visible: ClosedRange<CGFloat>? = nil) {
        if key.host != nil { return drawHost(in: ctx, color: color, backingScale: backingScale, selection: selection, spoiler: spoiler) }
        drawSelection(selection, in: ctx)
        if !quotes.isEmpty || !backgrounds.isEmpty {
            let fills = LoomTextFills(onEmptyCanvas: onEmptyCanvas && selection == nil)
            drawQuotes(in: ctx, fills: fills)
            drawBackgrounds(in: ctx, fills: fills, within: visible)
        }
        let restore = !isolated || !images.isEmpty
        if restore { ctx.saveGState() }
        if !spoilers.isEmpty, spoiler != .shown {
            let rects = spoilerRects()
            if spoiler == .only {
                ctx.clip(to: rects)
            } else {
                ctx.addRects(rects)
                ctx.addRect(ctx.boundingBoxOfClipPath)
                ctx.clip(using: .evenOdd)
            }
        }
        Self.configureGlyphDrawing(in: ctx, smooth: smoothFonts(at: backingScale))
        ctx.setFillColor(color)
        ctx.setStrokeColor(color)
        let recolored = inkColors != nil
        if let piece {
            drawPiece(piece, recolored: recolored, color: color, in: ctx)
            if underlined { drawUnderlines(height: height, color: color, in: ctx) }
            if restore { ctx.restoreGState() }
            return
        }
        let spans = visible != nil ? inkSpans() : [], colors = colorRanges
        var fillMatchesDefault = true
        for (i, (line, o)) in zip(lines, origins).enumerated() {
            if let visible, i < spans.count, spans[i].bottom < visible.lowerBound || spans[i].top > visible.upperBound { continue }
            if !colors.isEmpty {
                let singleInk = Self.ink(covering: line.characterRange, in: colors)
                let runs = line.glyphRuns
                let leavesColor = runs.contains { $0.isRightToLeft && $0.drifts }
                if let singleInk, !leavesColor, (!truncated || i < lines.count - 1) {
                    let change = !fillMatchesDefault || !(singleInk === color || singleInk == color)
                    if !fillMatchesDefault { ctx.saveGState() }
                    if change { ctx.setFillColor(singleInk) }
                    line.draw(in: ctx, at: o)
                    if !fillMatchesDefault { ctx.restoreGState() }
                    else if change { ctx.setFillColor(color) }
                } else {
                    if !leavesColor { ctx.saveGState() }
                    for run in runs {
                        if !run.isToken, let runInk = Self.ink(covering: run.characterRange, in: colors) {
                            ctx.setFillColor(runInk)
                            run.draw(in: ctx, at: o)
                            continue
                        }
                        for part in run.parts(of: colors) {
                            if let ink = part.color { ctx.setFillColor(ink) }
                            part.run.draw(in: ctx, at: o, glyphs: part.glyphs)
                        }
                    }
                    if leavesColor { fillMatchesDefault = false }
                    else { ctx.restoreGState() }
                }
            } else if recolored {
                line.draw(in: ctx, at: o) { runInk($0) ?? color }
                ctx.setFillColor(color)
                fillMatchesDefault = true
            } else if usesNativeFont && !inks.isEmpty || TextBox.drifts(line) {
                for run in line.glyphRuns { run.draw(in: ctx, at: o) }
            } else {
                line.draw(in: ctx, at: o)
            }
        }
        if !fillMatchesDefault { ctx.setFillColor(color) }
        if !legacyStrikes.isEmpty { drawLegacyStrikes(color: color, in: ctx) }
        if underlined { drawUnderlines(height: height, color: color, in: ctx) }
        if restore { ctx.restoreGState() }
        if !images.isEmpty { drawImages(in: ctx, spoiler: spoiler) }
    }

    private func drawHost(in ctx: CGContext, color: CGColor, backingScale: CGFloat, selection: (range: NSRange, color: CGColor)?, spoiler: SpoilerMode) {
        ctx.saveGState()
        Self.configureGlyphDrawing(in: ctx, smooth: smoothFonts(at: backingScale))
        drawSelection(selection, in: ctx)
        if !quotes.isEmpty, spoiler != .only { drawQuotes(in: ctx) }
        let plan = LoomHostTextPlan(lines: min(lines.count, origins.count), backgroundFills: backgroundFills, lineFills: hostLineFills, fills: fills,
                                    spoilers: spoilers.isEmpty ? nil : spoilerRects(), spoilerMaskBounds: hostSpoilerMaskBounds, decoration: hostDecoration)
        plan.draw(in: ctx, spoiler: spoiler) { shown in
            ctx.setFillColor(color)
            if shown.lowerBound == 0 { ctx.setStrokeColor(color) }
            for (line, origin) in zip(lines[shown], origins[shown]) {
                for run in line.glyphRuns { drawHostRun(run, at: origin, in: ctx) }
            }
        }
        ctx.restoreGState()
    }

    static func drifts(_ line: LoomShapedLine) -> Bool { line.glyphRuns.contains { $0.isRightToLeft && $0.drifts } }

    static func configureGlyphDrawing(in ctx: CGContext, smooth: Bool) {
        ctx.configureGlyphs(smooth: smooth)
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
    }

    private func drawSelection(_ selection: (range: NSRange, color: CGColor)?, in ctx: CGContext) {
        guard let selection, let path = selectionPath(selection.range) else { return }
        ctx.setFillColor(selection.color)
        ctx.addPath(path)
        ctx.fillPath()
    }

    private func clipped(_ slab: TextPieceSlab, origin: CGFloat, in ctx: CGContext, underline: CGRect? = nil, draw: () -> Void) {
        #if LOOM_NO_SWIFT_ENGINE
        let t = ctx.ctm
        let clip = loom_text_piece_clip(slab.minX, slab.maxX, TextPieceSlab.edge, origin, t.a, t.tx, t.inverted().a, underline != nil, Double(underline?.minY ?? 0), Double(underline?.height ?? 0))
        let frame = CGRect(x: clip.x, y: clip.y, width: clip.width, height: clip.height)
        #else
        let frame = slab.clip(origin, ctx, underline)
        #endif
        guard frame.size.width > 0 else { return }
        ctx.saveGState()
        ctx.clip(to: frame)
        draw()
        ctx.restoreGState()
    }

    private func drawPiece(_ range: TextPieceRange, recolored: Bool, color: CGColor, in ctx: CGContext) {
        for (line, o) in zip(lines, origins) {
            for run in line.glyphRuns {
                let (parts, slabs) = range.selection(run)
                guard !parts.isEmpty || !slabs.isEmpty else { continue }
                if recolored {
                    let fill = runInk(run.attributes) ?? color
                    if fill.alpha == 0 { continue }
                    ctx.setFillColor(fill)
                }
                for part in parts { run.draw(in: ctx, at: o, glyphs: part) }
                for slab in slabs { clipped(slab, origin: o.x, in: ctx) { run.draw(in: ctx, at: o) } }
            }
        }
        if recolored { ctx.setFillColor(color) }
    }

    private func drawUnderlines(height: CGFloat, color: CGColor, in ctx: CGContext) {
        ctx.translateBy(x: 0, y: height)
        ctx.scaleBy(x: 1, y: -1)
        for (line, o) in zip(lines, origins) {
            for underline in underlines(line) {
                ctx.setFillColor(runInk(underline.attributes) ?? color)
                let rect = CGRect(x: o.x + underline.minX, y: height - o.y - 2, width: underline.maxX - underline.minX, height: 1)
                guard let slabs = underline.slabs else { ctx.fill(rect); continue }
                for slab in slabs { clipped(slab, origin: o.x, in: ctx, underline: rect) { ctx.fill(rect) } }
            }
        }
        ctx.setFillColor(color)
    }

    private func drawImages(in ctx: CGContext, spoiler: SpoilerMode) {
        let scale = max(1, abs(ctx.ctm.a))
        let rects = embeddedRects(images.map { $0.range })
        for (item, rect) in zip(images, rects) {
            guard let rect = rect else { continue }
            if spoiler != .shown, isSpoiler(item.range) != (spoiler == .only) { continue }
            let image = item.image
            let size = CGSize(width: CGFloat(image.width) / imageScale, height: CGFloat(image.height) / imageScale)
            let place = LoomInlineMediaFrame.onPixels(LoomInlineMediaFrame.picture(size, in: rect), scale: scale)
            ctx.saveGState()
            ctx.translateBy(x: place.minX, y: place.maxY)
            ctx.scaleBy(x: 1, y: -1)
            ctx.interpolationQuality = .high
            ctx.draw(image, in: CGRect(origin: .zero, size: size))
            ctx.restoreGState()
        }
    }

    func drawBackgrounds(in ctx: CGContext, fills: LoomTextFills = LoomTextFills(), within visible: ClosedRange<CGFloat>? = nil) {
        for (figure, color) in backgroundFigures(within: visible) { figure.fill(color, fills: fills, in: ctx) }
    }

    static func fillBlock(_ rects: [CGRect], color: CGColor, in ctx: CGContext) {
        LoomSelectionShape.fillBlock(rects, color: color, outerRadius: LoomBackgroundFigure.blockOuterRadius(rects), innerRadius: LoomBackgroundFigure.blockInnerRadius, in: ctx)
    }
}

extension LoomBackgroundFigure {
    func fill(_ color: CGColor, fills: LoomTextFills, in ctx: CGContext) {
        switch self {
        case let .rounded(rect, radius):
            ctx.setFillColor(color)
            fills.roundedRect(rect, radius: radius, in: ctx)
        case let .pill(rect):
            fills.note(rect)
            TextBox.fillBlock([rect], color: color, in: ctx)
        case let .block(rects):
            TextBox.fillBlock(rects, color: color, in: ctx)
        }
    }
}
