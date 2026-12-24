import Foundation
import LoomCore

extension TextBox {
    func piece(_ range: TextPieceRange) -> TextBox {
        let copy = TextBox(key: key, width: width, lines: lines, origins: origins, size: size, usesNativeFont: usesNativeFont)
        copy.piece = range
        copy.pieceSource = serial
        copy.links = links
        copy.string = string
        copy.lineHeight = lineHeight
        copy.imageScale = imageScale
        copy.inks = inks
        copy.inkColors = inkColors
        copy.inkVersion = inkVersion
        copy.usedInks = usedInks
        copy.drawnColors = drawnColors
        copy.truncationInk = truncationInk
        copy.paletteIdentity = paletteIdentity
        copy.hasStrike = hasStrike
        copy.wrapped = wrapped
        copy.truncated = truncated
        copy.truncationSource = truncationSource
        return copy
    }

    func isPiece(of source: TextBox, _ range: TextPieceRange) -> Bool {
        pieceSource == source.serial && piece == range && inkVersion == source.inkVersion
    }

    private var geometry: TextLineGeometry<LoomShapedLine> {
        TextLineGeometry(lines: lines, origins: origins, lineHeight: lineHeight, string: string, skipsTokens: truncationSource != nil)
    }

    private func constrainsLeadingEdge(_ line: Int) -> Bool {
        selectionGeometry?.constrainsLeadingEdge(line) ?? (key.align != .center)
    }

    func lineFrame(_ i: Int) -> CGRect { geometry.frame(ofLine: i) }
    func lineRange(_ i: Int) -> NSRange { lines[i].characterRange }
    func findIndex(_ location: CGPoint) -> Int { geometry.line(near: location) }

    func isOutsideText(_ point: CGPoint, line i: Int, nativeParagraph: Bool = false) -> Bool {
        geometry.isOutsideText(point, line: i, constrainsLeadingEdge: nativeParagraph ? constrainsLeadingEdge : nil)
    }

    func findCharacterIndex(_ point: CGPoint, nativeParagraph: Bool = false, underPoint: Bool = false, allowsEnd: Bool = false) -> Int {
        geometry.character(at: point, constrainsLeadingEdge: nativeParagraph ? constrainsLeadingEdge : nil, underPoint: underPoint, allowsEnd: allowsEnd)
    }

    func selectedRange(start: CGPoint, current: CGPoint, byWord: Bool) -> NSRange {
        geometry.selectedRange(start: start, current: current, dragX: selectionGeometry?.dragX,
                               word: byWord ? { LoomCoreTextBackend.wordRange(self.string as String, at: $0) } : nil)
    }

    func wordRange(at point: CGPoint, nativeParagraph: Bool = false) -> NSRange? {
        let index = findCharacterIndex(point, nativeParagraph: nativeParagraph, underPoint: true)
        guard index != -1, index < string.length else { return nil }
        return links.first(where: { NSLocationInRange(index, $0.range) })?.range ?? TextUnits.word(in: string, at: index).map(string.rangeOfComposedCharacterSequences)
    }

    func paragraphRange(at point: CGPoint, nativeParagraph: Bool = false) -> NSRange? {
        let index = findCharacterIndex(point, nativeParagraph: nativeParagraph, underPoint: true)
        guard index != -1, string.length > 0 else { return nil }
        return TextUnits.paragraph(in: string, at: index)
    }

    func visualSpans(_ range: NSRange, in line: LoomShapedLine) -> [ClosedRange<CGFloat>] {
        line.leftToRightSpan(of: range, in: string).map { [$0] } ?? line.visualSpans(range, skipsTokens: truncationSource != nil)
    }

    func highlightSpans(_ range: NSRange, in line: LoomShapedLine) -> [ClosedRange<CGFloat>] {
        if !inkRanges.isEmpty, line.mixesDirections {
            let spans = line.runSpans(range, skipsTokens: truncationSource != nil, in: line.directionRuns(splitAt: inkBorders))
            if !spans.isEmpty { return spans }
        }
        guard let start = runEdge(at: range.location, in: line), let end = runEdge(at: NSMaxRange(range), in: line),
              !line.mixesDirections else { return visualSpans(range, in: line) }
        return [min(start, end)...max(start, end)]
    }

    func runEdge(at index: Int, in line: LoomShapedLine) -> CGFloat? {
        guard index >= 0, index < string.length, let edge = (inkBorders.contains(index) ? line.edge(insideRunAt: index) : nil) ?? line.runEdge(at: index),
              string.rangeOfComposedCharacterSequence(at: index).location == index else { return nil }
        return edge
    }

    func selectionRects(_ selection: NSRange, maxY: CGFloat? = nil, overTiles: Bool = false) -> [CGRect] {
        geometry.selectionRects(selection, maxY: maxY, overTiles: overTiles, stopsAfterSelection: key.host == nil, paintX: selectionGeometry?.paintX)
    }
}

extension TextBox {
    convenience init(key: TextKey, layout: LoomHostTextLayout) {
        self.init(key: key, width: layout.size.width, lines: layout.lines, origins: layout.origins, size: layout.size)
        paletteIdentity = layout.paletteIdentity
        links = layout.links.filter { link in
            let range = link.range
            return range.location >= 0 && range.location <= layout.string.length && range.length > 0 && range.length <= layout.string.length - range.location
        }
        actions = layout.actions.filter { action in
            guard case let .range(range) = action.area else { return true }
            return range.location >= 0 && range.location <= layout.string.length && range.length > 0 && range.length <= layout.string.length - range.location
        }
        quotes = layout.quotes
        imageScale = layout.quoteScale
        hostSpans = layout.sourceSpans
        backgroundFills = layout.backgroundFills
        fills = layout.fills
        hostLineFills = layout.lineFills
        if !layout.spoilers.isEmpty {
            spoilers = layout.spoilers.map { $0.range }
            hostSpoilerRects = layout.spoilers.map { $0.rect }
            hostSpoilerColor = layout.spoilerColor
            hostSpoilerMaskBounds = layout.spoilerMaskBounds
            hostSpoilerReveal = layout.onSpoilerReveal
        }
        if !layout.emojis.isEmpty {
            emojis = layout.emojis.map { (range: $0.range, id: $0.id) }
            hostEmojiRects = layout.emojis.map { $0.rect }
            hostInlineMediaTint = layout.inlineMediaTint
        }
        #if !LOOM_PORTABLE
        nativeParagraph = layout.nativeParagraph
        #endif
        hostDecoration = layout.decoration
        hostSelectionGeometry = layout.selectionGeometry
        hostGlyphInk = layout.glyphInk?.bounds
        usesRectangularSelection = layout.usesRectangularSelection
        string = layout.string
        lineHeight = layout.lineHeight
    }
}
