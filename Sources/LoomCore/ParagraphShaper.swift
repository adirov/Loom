import CLoomBridge
import Foundation

struct LoomParagraphShaper {
    private typealias Shape = LoomParagraphShape

    private let paragraph: LoomParagraph
    private let breaker: LoomLineBreaking
    private let options: LoomParagraphOptions
    private let width: CGFloat
    private let font: LoomFont
    private var layout: BlockLayout
    private var cursor: Int { layout.flow.slot.start }
    private var decorations = LoomParagraphDecorations()
    private var result: Shape

    init(paragraph: LoomParagraph, width: CGFloat, font: LoomFont, options: LoomParagraphOptions) {
        self.paragraph = paragraph
        breaker = paragraph.shaped.lineBreaker(offset: 100)
        self.options = options
        self.width = width
        self.font = font
        let height = LoomTextBaseline.lineHeight(font)
        let spacing = options.lineSpacing ?? LoomTextBaseline.spacing(lineHeight: height)
        let lift = options.baselineReferenceFont.map { LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing, matching: $0) }
            ?? LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing)
        let cut = options.cutouts.topLeading ?? options.cutouts.topTrailing
        let config = LoomBlockOptions(length: paragraph.label.length, limit: options.lineLimit ?? 0, width: width,
                                      lineHeight: height, spacing: spacing, lift: lift, offset: options.baselineOffset,
                                      flush: options.penFlush, cutWidth: Double(cut?.width ?? 0), cutHeight: Double(cut?.height ?? 0),
                                      leadingCut: options.cutouts.topLeading != nil, hasCut: cut != nil, quote: false,
                                      clips: false, textView: options.rules == .textView)
        layout = BlockLayout(paragraph.blocks.items, options: config)
        result = Shape(options: options)
        result.lineHeight = height
    }

    mutating func shape() -> LoomParagraphShape {
        while !layout.flow.done { appendLine() }
        result.size = CGSize(width: layout.flow.width, height: layout.flow.height)
        result.blocks = layout.backgrounds
        result.embeddedItems = decorations.placedEmbeddedItems(in: result)
        result.decorations = decorations.items
        if options.fillsWidth { result.size.width = max(result.size.width, width) }
        return result
    }

    private mutating func appendLine() {
        let slot = layout.flow.slot
        let count = slot.skipBreak ? 1 : breaker.suggestedCount(at: cursor, width: slot.room)
        guard count > 0 else {
            layout.advance(count)
            return
        }
        let line = slot.fit ? lastLine(in: slot) : breaker.line(at: cursor, count: count, offset: nil)
        let range = slot.fit ? sourceRange(of: line) : NSRange(location: cursor, length: count)
        let rtl = LoomTextDirection.isRightToLeftLine(result.lines.count, lineLimit: options.lineLimit, starts: line.startsRightToLeft, contains: line.containsRightToLeft)
        layout.advance(count, width: line.metrics.inkWidth, rtl: rtl)
        let frame = CGRect(x: slot.leading, y: slot.baseline, width: layout.flow.lineWidth, height: result.lineHeight)
        let shaped = Shape.Line(line: line, range: range, frame: frame, flush: layout.flow.flush,
                                isLastAllowedLine: slot.fit, isRightToLeft: rtl, startsInBlock: slot.index >= 0)
        if paragraph.hasDecorations {
            decorations.append(shaped, at: result.lines.count, start: slot.start, isTruncated: result.truncated,
                               paragraph: paragraph, font: font)
        }
        result.lines.append(shaped)
    }

    private mutating func lastLine(in slot: LoomBlockSlot) -> LoomShapedLine {
        let reserve = options.cutouts.bottomTrailing?.width ?? 0
        func ellipsis() -> LoomShapedLine {
            paragraph.label.ellipsis(font: font, color: options.truncationColor ?? visibleColor(near: truncationIndex(in: slot)))
        }
        let fitted = breaker.paragraphEndLine(from: cursor, maxWidth: width - reserve, truncation: options.truncation, token: ellipsis).map { (line: $0, truncated: true) }
            ?? breaker.truncated(breaker.rest(at: cursor, offset: 0), maxWidth: width, reserve: reserve, truncation: options.truncation, token: ellipsis)
        if fitted.truncated { result.truncated = true }
        return fitted.line
    }

    private func sourceRange(of line: LoomShapedLine) -> NSRange {
        NSIntersectionRange(line.characterRange, NSRange(location: 0, length: paragraph.label.length))
    }

    private func truncationIndex(in slot: LoomBlockSlot) -> Int {
        guard slot.room > 0 else { return cursor }
        return breaker.clusterEnd(at: cursor, width: slot.room)
    }

    private func visibleColor(near index: Int) -> LoomColor {
        let text = paragraph.label
        func visibleColor(_ location: Int, range: inout NSRange) -> LoomColor? {
            let value = text.foregroundColor(at: location, effectiveRange: &range) ?? .fallbackInk
            return value.alpha > 0 ? value : nil
        }
        let start = min(max(index, 0), text.length - 1)
        var location = start
        while location >= 0 {
            var range = NSRange()
            if let color = visibleColor(location, range: &range) { return color }
            location = range.location - 1
        }
        location = start + 1
        while location < text.length {
            var range = NSRange()
            if let color = visibleColor(location, range: &range) { return color }
            location = NSMaxRange(range)
        }
        return .fallbackInk
    }
}
