import AppKit
import LoomCore

final class TextKitLayout: TextEditorLayout {
    let storage = NSTextStorage()
    let manager = NSLayoutManager()
    let container: NSTextContainer

    init(_ container: NSTextContainer?) {
        self.container = container ?? NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        if container == nil {
            self.container.lineFragmentPadding = 0
            self.container.widthTracksTextView = false
        }
        manager.addTextContainer(self.container)
        storage.addLayoutManager(manager)
    }

    var text: NSAttributedString { storage }
    func replace(_ range: NSRange, with text: NSAttributedString) { storage.replaceCharacters(in: range, with: text) }
    func setText(_ text: NSAttributedString) { storage.setAttributedString(text) }

    var width: CGFloat {
        get { container.size.width }
        set { container.size = CGSize(width: newValue, height: CGFloat.greatestFiniteMagnitude) }
    }

    var linePadding: CGFloat { container.lineFragmentPadding }

    var used: CGRect {
        complete()
        return manager.usedRect(for: container)
    }

    var lastEmptyLine: CGRect {
        complete()
        return manager.extraLineFragmentRect
    }

    private func complete() { manager.ensureLayout(for: container) }

    func lineHeight(_ attributes: [NSAttributedString.Key: Any]) -> CGFloat {
        manager.defaultLineHeight(for: LoomFont.attribute(attributes[.font]) ?? LoomFont.systemFont(ofSize: LoomFont.systemFontSize))
    }

    private func glyphs(_ range: NSRange) -> NSRange { manager.glyphRange(forCharacterRange: range, actualCharacterRange: nil) }
    private func characters(_ glyphs: NSRange) -> NSRange { manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil) }

    func line(at character: Int) -> TextEditorLine {
        complete()
        let glyph = manager.glyphIndexForCharacter(at: character)
        var lineGlyphs = NSRange(location: 0, length: 0)
        let rect = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &lineGlyphs)
        return TextEditorLine(range: characters(lineGlyphs), rect: rect, used: manager.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil))
    }

    func segments(of range: NSRange) -> [TextEditorSegment] {
        complete()
        let glyphs = self.glyphs(range)
        let end = min(NSMaxRange(glyphs), manager.numberOfGlyphs)
        var segments: [TextEditorSegment] = []
        var glyph = glyphs.location
        while glyph < end {
            var lineGlyphs = NSRange(location: 0, length: 0)
            let line = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &lineGlyphs)
            guard lineGlyphs.length > 0 else { break }
            let piece = NSIntersectionRange(lineGlyphs, glyphs)
            segments.append(TextEditorSegment(range: characters(piece), line: line, bounds: manager.boundingRect(forGlyphRange: piece, in: container),
                                              continues: NSMaxRange(glyphs) > NSMaxRange(lineGlyphs)))
            glyph = NSMaxRange(lineGlyphs)
        }
        return segments
    }

    func glyphOrigin(at character: Int) -> CGPoint {
        complete()
        return manager.location(forGlyphAt: manager.glyphIndexForCharacter(at: character))
    }

    func trailingX(at character: Int) -> CGFloat {
        complete()
        return manager.boundingRect(forGlyphRange: NSRange(location: manager.glyphIndexForCharacter(at: character), length: 1), in: container).maxX
    }

    func frame(of range: NSRange) -> CGRect? {
        let glyphs = self.glyphs(range)
        return glyphs.length > 0 ? manager.boundingRect(forGlyphRange: glyphs, in: container) : nil
    }

    func hit(_ point: CGPoint) -> (character: Int, fraction: CGFloat) {
        complete()
        var fraction: CGFloat = 0
        let glyph = manager.glyphIndex(for: point, in: container, fractionOfDistanceThroughGlyph: &fraction)
        return (manager.characterIndexForGlyph(at: glyph), fraction)
    }

    func bidiLine(_ range: NSRange, in line: TextEditorLine) -> LoomBidiLine? {
        Self.bidiLine(storage, range: range, full: line.range, origin: line.used.minX)
    }

    static func bidiLine(_ textStorage: NSTextStorage, range: NSRange, full: NSRange, origin: CGFloat = 0) -> LoomBidiLine? {
        guard range.length > 0, (textStorage.string as NSString).substring(with: range).unicodeScalars.contains(where: LoomTextDirection.belongsToRightToLeftScript) else { return nil }
        let rightToLeft = LoomWritingDirection.paragraphIsRightToLeft(textStorage, at: range.location) ?? false
        let content = NSMutableAttributedString(attributedString: textStorage.attributedSubstring(from: range))
        let style = NSMutableParagraphStyle()
        style.baseWritingDirection = rightToLeft ? .rightToLeft : .leftToRight
        content.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: content.length))
        let line = LoomTypesetter.line(content)
        let runs = line.directionRuns.filter(\.isRightToLeft).map { NSRange(location: range.location + $0.range.location, length: $0.range.length) }
        return LoomBidiLine(range: range, full: full, rightToLeftBase: rightToLeft, rightToLeftRuns: runs) { let x = origin + line.caret(at: $0 - range.location).primary; return (x, x) }
    }

    func alignParagraphs(around range: NSRange, interfaceRightToLeft: Bool) {
        LoomWritingDirection.alignParagraphs(storage, around: range, interfaceRightToLeft: interfaceRightToLeft)
    }

    func word(at index: Int) -> NSRange { storage.doubleClick(at: index) }
    func nextWord(from index: Int, forward: Bool) -> Int { storage.nextWord(from: index, forward: forward) }

    func underline(_ range: NSRange, _ underline: TextEditorUnderline) {
        let style: NSUnderlineStyle = underline == .clause ? .thick : .single
        manager.addTemporaryAttribute(.underlineStyle, value: style.rawValue, forCharacterRange: range)
    }

    func clearUnderlines() {
        manager.removeTemporaryAttribute(.underlineStyle, forCharacterRange: NSRange(location: 0, length: storage.length))
    }

    func flag(_ range: NSRange, _ mark: LoomTextCheckingSession.Mark) {
        manager.addTemporaryAttribute(.spellingState, value: mark.rawValue, forCharacterRange: range)
    }

    func clearFlags(in range: NSRange) {
        manager.removeTemporaryAttribute(.spellingState, forCharacterRange: range)
    }

    func flagState(at index: Int) -> (state: Int, range: NSRange)? {
        var range = NSRange(location: 0, length: 0)
        let value = manager.temporaryAttribute(.spellingState, atCharacterIndex: index, effectiveRange: &range) as? Int
        return value.map { ($0, range) }
    }

    func flags() -> [(mark: LoomTextCheckingSession.Mark, range: NSRange)] {
        let length = storage.length
        var flags: [(mark: LoomTextCheckingSession.Mark, range: NSRange)] = []
        var index = 0
        while index < length {
            var run = NSRange(location: 0, length: 0)
            let value = manager.temporaryAttribute(.spellingState, atCharacterIndex: index, longestEffectiveRange: &run,
                                                   in: NSRange(location: index, length: length - index)) as? Int
            if let value, let mark = LoomTextCheckingSession.Mark(state: value), run.length > 0 { flags.append((mark, run)) }
            index = max(index + 1, NSMaxRange(run))
        }
        return flags
    }
}

extension LoomWritingDirection {
    public static func paragraphIsRightToLeft(_ textStorage: NSTextStorage, at index: Int) -> Bool? {
        paragraphIsRightToLeft(textStorage as NSAttributedString, at: index)
    }

    public static func alignParagraphs(_ textStorage: NSTextStorage, around editedRange: NSRange, interfaceRightToLeft: Bool = false) {
        let string = textStorage.string as NSString
        guard string.length > 0 else { return }
        let location = min(editedRange.location, string.length)
        let paragraphs = string.paragraphRange(for: NSRange(location: location, length: min(editedRange.length, string.length - location)))
        string.enumerateSubstrings(in: paragraphs, options: [.byParagraphs, .substringNotRequired]) { _, contents, enclosing, _ in
            guard enclosing.length > 0 else { return }
            let style = enclosing.location < textStorage.length ? textStorage.attribute(.paragraphStyle, at: enclosing.location, effectiveRange: nil) : nil
            let rightToLeft = isRightToLeft(string.substring(with: contents), style: TextEditorParagraphStyle(style))
            for change in paragraphAlignmentChanges(in: textStorage, paragraph: enclosing, rightToLeft: rightToLeft || interfaceRightToLeft) {
                textStorage.addAttribute(.paragraphStyle, value: change.value, range: change.range)
            }
        }
    }
}
