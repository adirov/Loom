#if LOOM_PORTABLE
import Foundation
import LoomCore

public final class LoomEditorText {
    let layout: TextEditorTypesetterLayout
    var refresh: () -> Void = {}

    public convenience init(width: CGFloat, padding: CGFloat = 5) { self.init(TextEditorTypesetterLayout(width: width, padding: padding)) }

    init(_ layout: TextEditorTypesetterLayout) { self.layout = layout }

    public var text: NSMutableAttributedString { layout.storage }

    public var width: CGFloat {
        get { layout.width }
        set { layout.width = min(newValue, TextEditorTypesetSettings.unlimited) }
    }

    public var padding: CGFloat {
        get { layout.padding }
        set { layout.padding = newValue }
    }

    public var rules: LoomEditorLineRules? {
        get { layout.rules }
        set { layout.rules = newValue }
    }

    public var isOneLine: Bool {
        get { layout.isOneLine }
        set {
            layout.isOneLine = newValue
            refresh()
        }
    }

    private var whole: NSRange { NSRange(location: 0, length: layout.text.length) }

    public var usedRect: CGRect {
        let used = layout.used
        return used.isNull ? .zero : used
    }

    public var firstBaseline: CGPoint? {
        guard whole.length > 0 else { return nil }
        let line = layout.line(at: 0), origin = layout.glyphOrigin(at: 0)
        return CGPoint(x: line.rect.minX + origin.x, y: line.rect.minY + origin.y)
    }

    public var lines: [(range: NSRange, used: CGRect)] {
        var found: [(range: NSRange, used: CGRect)] = [], location = 0
        while location < whole.length {
            let line = layout.line(at: location)
            found.append((line.range, line.used))
            location = NSMaxRange(line.range)
        }
        return found
    }

    public var endsWithEmptyLine: Bool { layout.lastEmptyLine.height > 0 }

    public func invalidate() {
        layout.invalidate()
        refresh()
    }

    public func segments(of range: NSRange) -> [(range: NSRange, bounds: CGRect, line: CGRect)] {
        layout.segments(of: NSIntersectionRange(range, whole)).map { ($0.range, $0.bounds, $0.line) }
    }

    public func boxes(of range: NSRange) -> [CGRect] { layout.segments(of: NSIntersectionRange(range, whole)).map(\.box) }

    public func range(in area: CGRect) -> NSRange {
        var found: NSRange?
        layout.drawn(in: area) { line, start, _ in
            let range = line.range.moved(start)
            found = found.map { NSUnionRange($0, range) } ?? range
        }
        return found ?? NSRange(location: 0, length: 0)
    }

    public func index(at point: CGPoint) -> Int { layout.hit(point).character }

    public func setInk(_ color: LoomColor?, in range: NSRange) {
        layout.setInk(color, in: NSIntersectionRange(range, whole))
        refresh()
    }

    public func draw(_ range: NSRange, at origin: CGPoint) {
        guard let canvas = LoomTextCanvas.current, let drawing = drawing(of: range, scale: 1) else { return }
        canvas.add(drawing, size: drawing.size, at: origin)
    }

    private func drawing(of range: NSRange, scale: CGFloat) -> LoomHostTextLayout? {
        let shown = NSIntersectionRange(range, whole)
        guard shown.length > 0 else { return nil }
        guard shown != whole else { return layout.drawing(in: layout.used, scale: scale) }
        let part = TextEditorTypesetterLayout(width: layout.width, padding: layout.padding)
        part.rules = layout.rules
        part.setText(layout.text)
        part.setInk(.clear, in: NSRange(location: 0, length: shown.location))
        part.setInk(.clear, in: NSRange(location: NSMaxRange(shown), length: whole.length - NSMaxRange(shown)))
        return part.drawing(in: part.used, scale: scale)
    }
}

public final class LoomFormattedText {
    public struct Line {
        public let paragraph: Int
        public let range: NSRange
        public let frame: CGRect
        public let baseline: CGFloat
    }

    private let layout: TextEditorTypesetterLayout
    private var hidden: [NSRange] = []
    public var onEdit: (() -> Void)?

    public init(_ text: NSAttributedString, width: CGFloat) {
        layout = TextEditorTypesetterLayout(width: min(width, TextEditorTypesetSettings.unlimited))
        layout.setText(text)
        layout.onEdit = { [weak self] _, _, _, _ in self?.onEdit?() }
    }

    public var text: NSMutableAttributedString { layout.storage }

    public var width: CGFloat {
        get { layout.width }
        set { layout.width = min(newValue, TextEditorTypesetSettings.unlimited) }
    }

    public var height: CGFloat { layout.used.isNull ? 0 : layout.used.maxY }

    public func invalidate() { layout.invalidate() }

    public func hide(_ ranges: [NSRange]) {
        let whole = NSRange(location: 0, length: text.length)
        hidden = ranges
        layout.setInk(nil, in: whole)
        for range in ranges { layout.setInk(.clear, in: NSIntersectionRange(range, whole)) }
    }

    public func segments(of range: NSRange) -> [CGRect] {
        range.length > 0 ? layout.segments(of: NSIntersectionRange(range, NSRange(location: 0, length: text.length))).map(\.bounds) : [caret(at: range.location)]
    }

    private func caret(at index: Int) -> CGRect {
        let length = text.length
        if index >= length, let place = layout.endingCaret { return place }
        let line = layout.line(at: min(index, length - 1)), x: CGFloat
        var visible = line.range
        if (text.string as NSString).character(at: NSMaxRange(visible) - 1) == 10 { visible.length -= 1 }
        if let bidi = layout.bidiLine(visible, in: line), bidi.holdsCaret(at: index) {
            x = bidi.caret(index).primary
        } else {
            x = index < length ? line.rect.minX + layout.glyphOrigin(at: index).x : layout.trailingX(at: length - 1)
        }
        return CGRect(x: x, y: line.used.minY, width: 0, height: line.used.height)
    }

    public func visitLines(_ visit: (Line) -> Bool) {
        let characters = text.string as NSString
        var location = 0, paragraph = NSRange(location: 0, length: 0)
        while location < characters.length {
            if location >= NSMaxRange(paragraph) { paragraph = characters.paragraphRange(for: NSRange(location: location, length: 0)) }
            let line = layout.line(at: location)
            guard visit(Line(paragraph: paragraph.location, range: line.range, frame: line.used, baseline: line.rect.minY + layout.glyphOrigin(at: location).y)) else { return }
            location = NSMaxRange(line.range)
        }
    }

    public func index(at point: CGPoint) -> Int {
        let hit = layout.hit(point)
        guard hit.fraction > 0.5 else { return hit.character }
        let line = layout.line(at: hit.character), next = NSMaxRange((text.string as NSString).rangeOfComposedCharacterSequence(at: hit.character))
        return min(next, NSMaxRange(line.range))
    }

    public func paint(at origin: CGPoint) -> LoomContextPaint {
        let lines = text.length > 0 ? layout.drawing(in: layout.used, scale: 1) : nil, pictures = pictures
        return lines == nil && pictures.isEmpty ? .group([]) : .text(LoomContextText(lines, pictures: pictures, at: origin))
    }

    private var pictures: [LoomContextTexts.Picture] {
        layout.attachmentFrames().compactMap { place in
            guard let image = place.attachment.picture, !hidden.contains(where: { NSLocationInRange(place.range.location, $0) }) else { return nil }
            return (image, place.frame)
        }
    }
}

public struct LoomEditorParagraph: Hashable {
    public var alignment: LoomLabelAlignment = .natural
    public var firstIndent: CGFloat = 0
    public var indent: CGFloat = 0
    public var spacingBefore: CGFloat = 0
    public var spacingAfter: CGFloat = 0
    public var lineHeightMultiple: CGFloat = 0

    public init() {}

    public var attribute: AnyObject {
        var style = alignment.paragraph
        (style.firstIndent, style.indent, style.spacingBefore) = (firstIndent, indent, spacingBefore)
        (style.spacing, style.lineHeightMultiple) = (spacingAfter, lineHeightMultiple)
        return TextEditorParagraphValue(style)
    }
}
#endif
