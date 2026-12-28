import Foundation
import LoomCore

extension TextBox {
    var supportsPieces: Bool { key.host == nil && spoilers.isEmpty && emojis.isEmpty && images.isEmpty && backgrounds.isEmpty && quotes.isEmpty }

    func snapshot() -> TextBox {
        let copy = piece(TextPieceRange(from: 0, to: 0))
        copy.piece = piece
        copy.pieceSource = pieceSource
        copy.backgrounds = backgrounds
        copy.quotes = quotes
        copy.inkRanges = inkRanges
        copy.legacyStrikes = legacyStrikes
        return copy
    }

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
        copy.hostSplitsLetters = hostSplitsLetters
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

    func iconFrame(_ icon: LoomPixelImage, of quote: TextQuote) -> CGRect {
        TextQuoteMetrics.icon(CGSize(width: CGFloat(icon.width) / imageScale, height: CGFloat(icon.height) / imageScale), in: quote.frame, hasHeader: quote.header != nil)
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
        geometry.selectedRange(start: start, current: current, dragX: selectionGeometry?.dragX, word: byWord ? {
            if loomRustControls { return LoomShownTextSelection.word(in: self.string, atUTF16: $0) ?? NSRange(location: $0, length: 0) }
            return LoomCoreTextBackend.wordRange(self.string as String, at: $0)
        } : nil)
    }

    func wordRange(at point: CGPoint, nativeParagraph: Bool = false) -> NSRange? {
        let index = findCharacterIndex(point, nativeParagraph: nativeParagraph, underPoint: true)
        guard index != -1, index < string.length else { return nil }
        return links.first(where: { NSLocationInRange(index, $0.range) })?.range ?? LoomShownTextSelection.word(in: string, atUTF16: index).map(string.rangeOfComposedCharacterSequences)
    }

    func paragraphRange(at point: CGPoint, nativeParagraph: Bool = false) -> NSRange? {
        let index = findCharacterIndex(point, nativeParagraph: nativeParagraph, underPoint: true)
        guard index != -1, string.length > 0 else { return nil }
        return LoomShownTextSelection.paragraph(in: string as String, atUTF16: index)
    }

    func visualSpans(_ range: NSRange, in line: LoomShapedLine) -> [ClosedRange<CGFloat>] {
        line.leftToRightSpan(of: range, in: string).map { [$0] } ?? line.visualSpans(range, skipsTokens: truncationSource != nil)
    }

    func highlightSpans(_ range: NSRange, in line: LoomShapedLine) -> [ClosedRange<CGFloat>] {
        let mixed = line.mixesDirections
        if !inkRanges.isEmpty, mixed {
            let spans = line.runSpans(range, skipsTokens: truncationSource != nil, in: line.directionRuns(splitAt: inkBorders))
            if !spans.isEmpty { return spans }
        }
        guard !mixed, let start = runEdge(at: range.location, in: line), let end = runEdge(at: NSMaxRange(range), in: line) else {
            return visualSpans(range, in: line)
        }
        return [min(start, end)...max(start, end)]
    }

    func runEdge(at index: Int, in line: LoomShapedLine) -> CGFloat? {
        guard index >= 0, index < string.length else { return nil }
        let atBorder = inkRanges.dropFirst().contains { $0.range.location == index }
        guard let edge = (atBorder ? line.edge(insideRunAt: index) : nil) ?? line.runEdge(at: index),
              string.rangeOfComposedCharacterSequence(at: index).location == index else { return nil }
        return edge
    }

    func selectionRects(_ selection: NSRange, maxY: CGFloat? = nil, overTiles: Bool = false) -> [CGRect] {
        geometry.selectionRects(selection, maxY: maxY, overTiles: overTiles, stopsAfterSelection: key.host == nil, paintX: selectionGeometry?.paintX)
    }
}
