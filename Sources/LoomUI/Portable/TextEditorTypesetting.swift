import Foundation
import LoomCore

struct TextEditorTypesetting {
    let style: TextEditorParagraphStyle
    let value: NSObject?
    let isRightToLeft: Bool
    private let storage: NSMutableAttributedString
    private let range: NSRange
    private let isFirst: Bool
    private let settings: TextEditorTypesetSettings
    private let heights: TextEditorFontHeights
    private let contents: Int

    init(_ storage: NSMutableAttributedString, _ range: NSRange, isFirst: Bool, settings: TextEditorTypesetSettings, heights: TextEditorFontHeights) {
        self.storage = storage
        self.range = range
        self.isFirst = isFirst
        self.settings = settings
        self.heights = heights
        let value = storage.attribute(.paragraphStyle, at: range.location, effectiveRange: nil)
        self.value = value as? NSObject
        style = TextEditorParagraphStyle(value)
        var end = 0
        storage.mutableString.getParagraphStart(nil, end: nil, contentsEnd: &end, for: NSRange(location: range.location, length: 0))
        contents = end - range.location
        isRightToLeft = LoomWritingDirection.isRightToLeft(storage.mutableString.substring(with: NSRange(location: range.location, length: contents)), style: style)
    }

    func window(from start: Int, top: CGFloat, stop: Int?) -> TextEditorTypesetWindow {
        var reach = TextEditorTypesetWindow.length + TextEditorTypesetWindow.margin
        while true {
            if let window = window(from: start, top: top, stop: stop, reach: min(reach, contents - start)) { return window }
            reach *= 2
        }
    }

    private func window(from start: Int, top: CGFloat, stop: Int?, reach: Int) -> TextEditorTypesetWindow? {
        let isWhole = start + reach == contents, end = stop.flatMap { $0 < reach ? $0 : nil } ?? (isWhole ? reach : TextEditorTypesetWindow.length)
        let source = Source(storage, NSRange(location: range.location + start, length: reach), isFirst: start == 0, isRightToLeft: isRightToLeft, style: style, inks: settings.inks)
        var lines: [TextEditorTypesetLine] = []
        var location = 0, y: CGFloat = 0
        func add(_ visible: NSRange, _ length: Int, isLast: Bool) {
            let line = line(source, start: start, visible: visible, length: length, isLast: isLast, y: y)
            lines.append(line)
            y = line.frame.rect.maxY
            location += length
        }
        while location < end {
            let edges = settings.edges(settings.rect(height: 0, character: range.location + start + location), style, isFirst: start + location == 0)
            let visible = NSRange(location: location, length: settings.isOneLine ? reach : source.count(from: location, width: edges.right - edges.left, offset: start + location == 0 ? style.firstIndent : style.indent))
            guard isWhole || NSMaxRange(visible) < reach else { return nil }
            let stop = source.text.rangeOfCharacter(from: TextEditorTypesetParagraph.lineBreaks, options: .literal, range: visible.moved(source.offset))
            if stop.length > 0 {
                let length = stop.location - source.offset - location
                add(NSRange(location: location, length: length), settings.isOneLine ? range.length : length + 1, isLast: start + location + length + 1 == range.length)
            } else {
                let isLast = isWhole && NSMaxRange(visible) == reach
                add(visible, isLast ? range.length - start - location : visible.length, isLast: isLast)
            }
        }
        if isWhole, location >= reach, start + location < range.length { add(NSRange(location: location, length: 0), range.length - start - location, isLast: true) }
        return TextEditorTypesetWindow(start: start, top: top, reach: isWhole ? range.length - start : reach, end: location, height: y, lines: lines, items: source.items)
    }

    private func line(_ source: Source, start: Int, visible: NSRange, length: Int, isLast: Bool, y: CGFloat) -> TextEditorTypesetLine {
        let isTerminated = length > visible.length, opens = start + visible.location == 0, character = range.location + start + visible.location
        let room = settings.edges(settings.rect(height: 0, character: character), style, isFirst: opens)
        let shaped = source.line(visible, offset: opens ? style.firstIndent : style.indent, cut: settings.isOneLine ? room.right - room.left : nil)
        let height = shaped.map { source.height(of: $0, visible, heights) } ?? heights.height(LoomFont.attribute(storage.attribute(.font, at: character, effectiveRange: nil)))
        let size = height.line(style, spaced: !isLast || isTerminated)
        let before = opens ? settings.before(style, isFirst: isFirst, character: character) : 0
        let after = isLast && isTerminated ? settings.rules?.after(NSMaxRange(range) - 1) ?? style.spacing : 0
        let rect = settings.rect(height: before + size.height + after, character: character).offsetBy(dx: 0, dy: y)
        return TextEditorTypesetLine(
            range: NSRange(location: visible.location, length: length), visible: visible, text: source.text, offset: source.offset, shaped: shaped,
            isRightToLeft: isRightToLeft, style: style, stretches: style.isJustified && !isLast && !isTerminated,
            edges: settings.edges(rect, style, isFirst: opens), end: rect.maxX - settings.padding, padding: settings.padding
        ) { minX, width in
            .init(rect: rect, used: CGRect(x: minX, y: rect.minY + before, width: width, height: size.height),
                  baseline: before + (shaped == nil ? size.height : size.baseline))
        } piece: { source.line($0, offset: 0) }
    }
}

private struct Source {
    let text: NSString
    let offset: Int
    private let content: NSMutableAttributedString
    let items: [(location: Int, box: InlineAttachmentBox)]
    private let breaker: LoomTypesetter.Breaker?
    private let hasTabs: Bool

    init(_ storage: NSMutableAttributedString, _ range: NSRange, isFirst: Bool, isRightToLeft: Bool, style: TextEditorParagraphStyle, inks: TextEditorMarks<LoomColor>) {
        let context = isFirst || range.length == 0 ? "" : isRightToLeft ? "\u{05D0}" : "a", offset = context.utf16.count
        let content = NSMutableAttributedString(string: context + storage.mutableString.substring(with: range))
        var found: [(location: Int, box: InlineAttachmentBox)] = []
        self.offset = offset
        self.content = content
        text = content.string as NSString
        hasTabs = text.range(of: "\t", options: .literal).length > 0
        guard range.length > 0 else {
            items = []
            breaker = nil
            return
        }
        storage.enumerateAttributes(in: range, options: []) { fields, part, _ in
            var kept: [NSAttributedString.Key: Any] = [:]
            for key in [NSAttributedString.Key.font, .kern, .underlineStyle, .strikethroughStyle] { kept[key] = fields[key] }
            if let kern = kept[.kern] as? CGFloat { kept[.kern] = Double(kern) }
            if let color = LoomTypesetter.color(fields[.foregroundColor]) { kept[LoomCoreTextBackend.colorKey] = color }
            kept[.paragraphStyle] = TextEditorParagraphStyle.typesetting(fields[.paragraphStyle])
            let local = part.moved(-range.location)
            if offset > 0, local.location == 0 { content.setAttributes(kept, range: NSRange(location: 0, length: offset)) }
            if let item = fields[.attachment] as? TextEditorInlineItem {
                let box = item.box(in: fields)
                kept[LoomTypesetter.spacerKey] = LoomTypesetter.field(box.spacer)
                for unit in local.location..<NSMaxRange(local) { found.append((unit, box)) }
            }
            content.setAttributes(kept, range: local.moved(offset))
        }
        for ink in inks.runs {
            let part = NSIntersectionRange(ink.range, range)
            if part.length > 0 { content.addAttribute(LoomCoreTextBackend.colorKey, value: ink.value, range: part.moved(offset - range.location)) }
        }
        items = found
        breaker = LoomTypesetter.breaker(content, offset: Double(style.indent))
    }

    func line(_ range: NSRange, offset indent: CGFloat, cut width: CGFloat? = nil) -> LoomShapedLine? {
        guard range.length > 0, let line = breaker?.line(at: range.location + offset, count: range.length, offset: Double(indent)) else { return nil }
        guard let width else { return line }
        return LoomTypesetter.truncate(line, maxWidth: width, truncation: .end) {
            let token = NSMutableAttributedString(string: "…", attributes: content.attributes(at: range.location + offset, effectiveRange: nil))
            token.removeAttribute(LoomTypesetter.spacerKey, range: NSRange(location: 0, length: 1))
            return LoomTypesetter.breaker(token).line(at: 0, count: 1)
        }.line
    }

    func count(from location: Int, width: CGFloat, offset indent: CGFloat) -> Int {
        guard let breaker else { return 0 }
        let start = location + offset, least = text.rangeOfComposedCharacterSequence(at: start).length
        func suggested(_ width: CGFloat) -> Int { min(max(breaker.suggestedCount(at: start, width: width), least), text.length - start) }
        var count = suggested(width)
        if count == least { while start + count < text.length, TextEditorTypesetLine.isSpace(text.character(at: start + count)) { count += 1 } }
        guard hasTabs, text.range(of: "\t", options: .literal, range: NSRange(location: start, length: count)).length > 0 else { return count }
        func ink(_ offset: CGFloat) -> CGFloat {
            let end = TextEditorTypesetLine.inkEnd(of: NSRange(location: start, length: count), in: text)
            return end > start ? breaker.line(at: start, count: end - start, offset: Double(offset)).metrics.width : 0
        }
        if indent != 0 {
            count = suggested(width + LoomTabStops.interval)
            while count > least, ink(indent) > width { count = min(count - 1, suggested(ink(0) - 0.01)) }
        }
        let line = breaker.line(at: start, count: count, offset: Double(indent))
        guard let tab = TextEditorTypesetLine.tab(in: line, visible: NSRange(location: start, length: count), text: text, past: width) else { return count }
        return max(least, tab - start)
    }

    func height(of line: LoomShapedLine, _ visible: NSRange, _ heights: TextEditorFontHeights) -> TextEditorFontHeight {
        let spacers = items.lazy.filter { NSLocationInRange($0.location, visible) }.map(\.box.spacer)
        let all = line.fonts.map { heights.height($0) } + spacers.map { TextEditorFontHeight(ascent: $0.ascent, descent: $0.descent) }
        return all.dropFirst().reduce(all.first ?? .unstyled) { $0.union($1) }
    }
}

final class TextEditorFontHeights {
    private var known: [LoomFont: TextEditorFontHeight] = [:]

    func height(_ font: LoomFont?) -> TextEditorFontHeight {
        guard let font else { return .unstyled }
        if let height = known[font] { return height }
        let height = TextEditorFontHeight(font)
        known[font] = height
        return height
    }
}

extension InlineAttachmentBox {
    var spacer: LoomTextSpacer {
        let drop = baselineOffset.rounded(.up)
        return LoomTextSpacer(width: size.width.rounded(.down), ascent: size.height.rounded(.down) - drop, descent: drop)
    }
}

extension NSRange {
    func moved(_ offset: Int) -> NSRange { NSRange(location: location + offset, length: length) }
}

extension LoomShapedLine {
    #if canImport(CoreText)
    func moved(by _: Int) -> LoomShapedLine { self }
    var fonts: [LoomFont] { glyphRuns.compactMap { $0.attributes[LoomTypesetter.spacerKey.rawValue] == nil ? $0.font : nil } }
    #else
    var fonts: [LoomFont] {
        glyphs.reduce(into: []) { fonts, glyph in
            if glyph.style.attachment == nil, fonts.last !== glyph.style.font { fonts.append(glyph.style.font) }
        }
    }
    #endif
}
