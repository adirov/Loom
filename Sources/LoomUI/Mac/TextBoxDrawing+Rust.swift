import CLoomBridge
import Foundation
import LoomCore

extension TextBox {
    static func configureGlyphDrawing(in ctx: CGContext, smooth: Bool) {
        ctx.configureGlyphs(smooth: smooth)
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
    }
    static func drifts(_ line: LoomShapedLine) -> Bool { line.glyphRuns.contains { $0.isRightToLeft && $0.drifts } }

    func draw(in ctx: CGContext, color: CGColor, height: CGFloat, backingScale: CGFloat = 1, selection: (range: NSRange, color: CGColor)? = nil, spoiler: SpoilerMode = .hidden, isolated: Bool = false, onEmptyCanvas: Bool = false, within visible: ClosedRange<CGFloat>? = nil) {
        let plan = LoomTextPaint(hosted: key.host != nil, isolated: isolated, selection: selection != nil, quotes: !quotes.isEmpty, backgrounds: !backgrounds.isEmpty,
                                spoilers: !spoilers.isEmpty, shown: spoiler == .shown, only: spoiler == .only, piece: piece != nil, strikes: !legacyStrikes.isEmpty, underlined: underlined, images: !images.isEmpty)
        var steps = Array(repeating: UInt32(0), count: Int(LOOM_TEXT_STEP_LIMIT))
        let count = loom_text_steps(plan, &steps, steps.count)
        for step in steps.prefix(count) {
            switch step {
            case LOOM_TEXT_SAVE: ctx.saveGState()
            case LOOM_TEXT_RESTORE: ctx.restoreGState()
            case LOOM_TEXT_CONFIGURE: Self.configureGlyphDrawing(in: ctx, smooth: smoothFonts(at: backingScale))
            case LOOM_TEXT_SELECT:
                guard let selection, let path = selectionPath(selection.range) else { continue }
                ctx.setFillColor(selection.color)
                ctx.addPath(path)
                ctx.fillPath()
            case LOOM_TEXT_QUOTES: drawQuotes(in: ctx)
            case LOOM_TEXT_BACKGROUNDS: drawBackgrounds(in: ctx, fills: LoomTextFills(onEmptyCanvas: onEmptyCanvas && selection == nil), within: visible)
            case LOOM_TEXT_INSIDE: ctx.clip(to: spoilerRects())
            case LOOM_TEXT_OUTSIDE:
                ctx.addRects(spoilerRects())
                ctx.addRect(ctx.boundingBoxOfClipPath)
                ctx.clip(using: .evenOdd)
            case LOOM_TEXT_HOST:
                let host = LoomHostTextPlan(lines: min(lines.count, origins.count), backgroundFills: backgroundFills, lineFills: hostLineFills, fills: fills,
                                            spoilers: plan.spoilers ? spoilerRects() : nil, spoilerMaskBounds: hostSpoilerMaskBounds, decoration: hostDecoration)
                host.draw(in: ctx, spoiler: spoiler) { shown in
                    ctx.setFillColor(color)
                    if shown.lowerBound == 0 { ctx.setStrokeColor(color) }
                    for i in shown { for run in lines[i].glyphRuns { drawHostRun(run, at: origins[i], in: ctx) } }
                }
            case LOOM_TEXT_LINES: drawGlyphs(ctx, color, visible)
            case LOOM_TEXT_STRIKES: drawLegacyStrikes(color: color, in: ctx)
            case LOOM_TEXT_UNDERLINES:
                ctx.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: height))
                for (line, o) in zip(lines, origins) {
                    for u in underlines(line) {
                        ctx.setFillColor(runInk(u.attributes) ?? color)
                        let rect = CGRect(x: o.x + u.minX, y: height - o.y - 2, width: u.maxX - u.minX, height: 1)
                        guard let slabs = u.slabs else { ctx.fill(rect); continue }
                        for slab in slabs { ctx.piece(slab, o.x, rect) { ctx.fill(rect) } }
                    }
                }
                ctx.setFillColor(color)
            case LOOM_TEXT_IMAGES:
                let quality = ctx.interpolationQuality
                ctx.interpolationQuality = .high
                defer { ctx.interpolationQuality = quality }
                for (item, rect) in zip(images, embeddedRects(images.map { $0.range })) {
                    guard let r = rect else { continue }
                    let p = loom_text_image_place(LoomPaintBounds(x: r.minX, y: r.minY, width: r.width, height: r.height), item.image.width, item.image.height, imageScale, ctx.ctm.a, plan.shown, plan.only, isSpoiler(item.range))
                    guard p.width > 0 else { continue }
                    let frame = CGRect(x: p.x, y: p.y, width: p.width, height: p.height)
                    ctx.placeRaster(in: frame) { _, _ in item.image }
                }
            default: preconditionFailure("Unknown text paint step")
            }
        }
    }

    private func drawGlyphs(_ ctx: CGContext, _ color: CGColor, _ visible: ClosedRange<CGFloat>?) {
        ctx.setFillColor(color)
        ctx.setStrokeColor(color)
        let colors = colorRanges, ranges = colors.map { LoomPaintRange($0.range) }, spans = visible == nil ? [] : inkSpans()
        for (i, (line, o)) in zip(lines, origins).enumerated() {
            if let piece {
                for run in line.glyphRuns {
                    let (parts, slabs) = piece.selection(run)
                    if inkColors != nil {
                        let ink = runInk(run.attributes) ?? color
                        if ink.alpha == 0 { continue }
                        ctx.setFillColor(ink)
                    }
                    for part in parts { run.draw(in: ctx, at: o, glyphs: part) }
                    for slab in slabs { ctx.piece(slab, o.x) { run.draw(in: ctx, at: o) } }
                }
                continue
            }
            let span = i < spans.count ? spans[i] : (top: -CGFloat.infinity, bottom: CGFloat.infinity)
            let input = LoomPaintLine(span: LoomPaintRange(line.characterRange), top: span.top, bottom: span.bottom,
                                      min_y: Double(visible?.lowerBound ?? -.infinity), max_y: Double(visible?.upperBound ?? .infinity),
                                      drifts: Self.drifts(line), truncated: truncated && i == lines.count - 1, recolor: inkColors != nil, native_inks: usesNativeFont && !inks.isEmpty)
            let op = loom_text_line_paint(input, ranges, ranges.count)
            if op.save { ctx.saveGState() }
            switch op.mode {
            case LOOM_TEXT_LINE: line.draw(in: ctx, at: o)
            case LOOM_TEXT_RUNS: for run in line.glyphRuns { run.draw(in: ctx, at: o) }
            case LOOM_TEXT_RECOLOR:
                line.draw(in: ctx, at: o) { runInk($0) ?? color }
                ctx.setFillColor(color)
            case LOOM_TEXT_COLOR:
                ctx.setFillColor(colors[op.index].color)
                line.draw(in: ctx, at: o)
            case LOOM_TEXT_SPLIT:
                for run in line.glyphRuns {
                    for part in run.parts(of: colors) {
                        if let ink = part.color { ctx.setFillColor(ink) }
                        part.run.draw(in: ctx, at: o, glyphs: part.glyphs)
                    }
                }
            case LOOM_TEXT_SKIP: continue
            default: preconditionFailure("Unknown glyph plan")
            }
            if op.save { ctx.restoreGState() }
        }
        if inkColors != nil || !colors.isEmpty { ctx.setFillColor(color) }
    }

    func drawBackgrounds(in ctx: CGContext, fills: LoomTextFills = LoomTextFills(), within visible: ClosedRange<CGFloat>? = nil) {
        for (figure, color) in backgroundFigures(within: visible) { figure.fill(color, fills: fills, in: ctx) }
    }
    static func fillBlock(_ rects: [CGRect], color: CGColor, in ctx: CGContext) {
        LoomSelectionShape.fillBlock(rects, color: color, outerRadius: LoomBackgroundFigure.blockOuterRadius(rects), innerRadius: LoomBackgroundFigure.blockInnerRadius, in: ctx)
    }
}

private extension LoomPaintRange {
    init(_ range: NSRange) { self.init(start: range.location, length: range.length) }
}

private extension CGContext {
    func piece(_ slab: TextPieceSlab, _ x: CGFloat, _ line: CGRect? = nil, draw: () -> Void) {
        let t = ctm
        let p = loom_text_piece_clip(slab.minX, slab.maxX, TextPieceSlab.edge, x, t.a, t.tx, t.inverted().a, line != nil, Double(line?.minY ?? 0), Double(line?.height ?? 0))
        guard p.width > 0 else { return }
        saveGState()
        clip(to: CGRect(x: p.x, y: p.y, width: p.width, height: p.height))
        draw()
        restoreGState()
    }
}

extension LoomBackgroundFigure {
    func fill(_ color: CGColor, fills: LoomTextFills, in ctx: CGContext) {
        switch self {
        case let .rounded(rect, radius):
            ctx.setFillColor(color)
            fills.roundedRect(rect, radius: radius, in: ctx)
        case let .pill(rect): TextBox.fillBlock([rect], color: color, in: ctx)
        case let .block(rects): TextBox.fillBlock(rects, color: color, in: ctx)
        }
    }
}
