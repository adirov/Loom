import Foundation
import LoomCore

struct TextEditorFontHeight: Equatable {
    var ascent: CGFloat
    var descent: CGFloat
    var bottom: CGFloat

    init(ascent: CGFloat, descent: CGFloat, leading: CGFloat = 0) {
        self.ascent = ascent.rounded()
        self.descent = descent.rounded()
        bottom = self.descent + leading
    }

    init(_ font: LoomFont) {
        let ascent = font.ascender, descent = -font.descender
        self.init(ascent: ascent, descent: descent, leading: max(0, font.leading))
        if let family = font.familyName, Self.raisedFamilies.contains(family) { self.ascent += ((ascent + descent) * 0.2).rounded() }
    }

    private static let raisedFamilies: Set<String> = ["Helvetica", "Courier"]

    static var unstyled: Self { Self(LoomFont.named("Helvetica", size: 12) ?? .systemFont(ofSize: 12)) }

    func union(_ other: Self) -> Self {
        var result = self
        result.ascent = max(ascent, other.ascent)
        result.descent = max(descent, other.descent)
        result.bottom = max(bottom, other.bottom)
        return result
    }

    func line(_ style: TextEditorParagraphStyle, spaced: Bool = true) -> (height: CGFloat, baseline: CGFloat) {
        let body = style.height(ascent + descent)
        return (body + (spaced && style.lineSpacing > 0 ? style.lineSpacing : bottom - descent), body - descent)
    }
}

final class TextEditorTypesetLine {
    struct Piece {
        let line: LoomShapedLine
        let x: CGFloat
    }

    struct Cell {
        let range: NSRange
        let minX: CGFloat
        let maxX: CGFloat
        let isRightToLeft: Bool

        var end: CGFloat { isRightToLeft ? minX : maxX }

        func fraction(at x: CGFloat) -> CGFloat {
            guard maxX > minX else { return x < minX || isRightToLeft ? 0 : 1 }
            let part = min(1, max(0, (x - minX) / (maxX - minX)))
            return isRightToLeft ? 1 - part : part
        }
    }

    struct Edges {
        let left: CGFloat
        let right: CGFloat

        func clamp(_ x: CGFloat) -> CGFloat { min(right, max(left, x)) }
    }

    struct Frame {
        let rect: CGRect
        let used: CGRect
        let baseline: CGFloat
    }

    let range: NSRange
    let visible: NSRange
    let pieces: [Piece]
    let frame: Frame
    private let text: NSString
    let offset: Int
    private let shaped: LoomShapedLine?
    private let edges: Edges
    private let end: CGFloat
    private let shift: CGFloat
    private let gaps: (starts: [CGFloat], width: CGFloat)
    private let isRightToLeft: Bool
    private var measured: [Cell]?

    init(range: NSRange, visible: NSRange, text: NSString, offset: Int, shaped: LoomShapedLine?, isRightToLeft: Bool, style: TextEditorParagraphStyle, stretches: Bool,
         edges: Edges, end: CGFloat, padding: CGFloat, frame: (_ minX: CGFloat, _ width: CGFloat) -> Frame, piece: (NSRange) -> LoomShapedLine?) {
        self.range = range
        self.visible = visible
        self.text = text
        self.offset = offset
        self.shaped = shaped
        self.edges = edges
        self.end = end
        self.isRightToLeft = isRightToLeft
        let metrics = shaped?.metrics
        let isBlank = (metrics?.inkWidth ?? 0) <= 0
        var whole = Edges(left: 0, right: metrics?.width ?? 0), ink = isBlank && style.edge == .right ? whole : Edges(left: 0, right: metrics?.inkWidth ?? 0)
        var spaces: [Cell] = [], raw: [Cell]?
        if let shaped, stretches || shaped.containsRightToLeft {
            let cells = Self.cells(of: shaped, visible: visible, in: text, offset), end = Self.inkEnd(of: visible.moved(offset), in: text) - offset
            let inked = cells.filter { $0.range.location < end }
            raw = cells
            whole = Self.extent(of: cells) ?? whole
            ink = Self.extent(of: inked) ?? (isRightToLeft ? Edges(left: whole.right, right: whole.right) : ink)
            if stretches { spaces = inked.filter { Self.isSpace(text.character(at: $0.range.location + offset)) } }
        }
        let free = edges.right - edges.left - (ink.right - ink.left)
        gaps = (spaces.map(\.minX), spaces.isEmpty ? 0 : max(0, free) / CGFloat(spaces.count))
        switch style.edge {
        case .left: shift = edges.left - ink.left
        case .right: shift = edges.left + free - ink.left
        case .center: shift = edges.left + max(0, free / 2) - ink.left
        }
        let gaps = self.gaps, shift = self.shift
        func place(_ x: CGFloat) -> CGFloat { edges.clamp(Self.place(x, shift: shift, gaps: gaps)) }
        let minX = place(whole.left)
        self.frame = frame(minX - padding, place(whole.right) - minX + padding * 2)
        if let raw, !spaces.isEmpty {
            pieces = Self.words(raw, spaces: spaces).compactMap { word in
                guard let line = piece(word.range) else { return nil }
                let start = line.containsRightToLeft ? Self.extent(of: Self.cells(of: line, visible: word.range, in: text, offset))?.left ?? 0 : 0
                return Piece(line: line, x: Self.place(word.minX, shift: shift, gaps: gaps) - start)
            }
        } else {
            pieces = shaped.map { [Piece(line: $0, x: shift)] } ?? []
        }
    }

    var cells: [Cell] {
        if let measured { return measured }
        let cells = shaped.map { shaped in
            Self.cells(of: shaped, visible: visible, in: text, offset).map {
                Cell(range: $0.range, minX: edges.clamp(Self.place($0.minX, shift: shift, gaps: gaps)),
                     maxX: edges.clamp(Self.place($0.maxX, shift: shift, gaps: gaps)), isRightToLeft: $0.isRightToLeft)
            }
        } ?? []
        let ending = newline(after: cells), result = isRightToLeft ? ending + cells : cells + ending
        measured = result
        return result
    }

    private func newline(after cells: [Cell]) -> [Cell] {
        guard range.length > visible.length else { return [] }
        let place = frame.used.midX
        let start = isRightToLeft ? cells.map(\.minX).min() ?? place : cells.map(\.maxX).max() ?? place
        let units = NSMaxRange(visible)..<NSMaxRange(range)
        return units.map { unit in
            Cell(range: NSRange(location: unit, length: 1), minX: start, maxX: isRightToLeft || unit + 1 < units.upperBound ? start : max(start, end), isRightToLeft: isRightToLeft)
        }
    }

    func cell(at character: Int) -> Cell? {
        cells.first { NSLocationInRange(character, $0.range) }
    }

    func hit(_ x: CGFloat) -> (character: Int, fraction: CGFloat) {
        let cells = self.cells
        guard let cell = cells.first(where: { x < $0.maxX }) ?? cells.last else { return (range.location, 0) }
        return (cell.range.location, NSLocationInRange(cell.range.location, visible) || x < cell.minX ? cell.fraction(at: x) : 1)
    }

    func extent(of part: NSRange) -> (range: NSRange, minX: CGFloat, maxX: CGFloat)? {
        cells.reduce(nil) { extent, cell in
            guard NSIntersectionRange(cell.range, part).length > 0 else { return extent }
            return extent.map { (NSUnionRange($0.range, cell.range), min($0.minX, cell.minX), max($0.maxX, cell.maxX)) } ?? (cell.range, cell.minX, cell.maxX)
        }
    }

    func caret(at character: Int) -> (primary: CGFloat, secondary: CGFloat) {
        guard let shaped else { return (edges.clamp(shift), edges.clamp(shift)) }
        let caret = shaped.caret(at: character + offset)
        func placed(_ x: CGFloat) -> CGFloat { edges.clamp(Self.place(x, shift: shift, gaps: gaps)) }
        return (placed(caret.primary), placed(caret.secondary))
    }

    var rightToLeftRuns: [NSRange] { shaped?.directionRuns.filter(\.isRightToLeft).map { $0.range.moved(-offset) } ?? [] }

    private static func place(_ x: CGFloat, shift: CGFloat, gaps: (starts: [CGFloat], width: CGFloat)) -> CGFloat {
        x + shift + CGFloat(gaps.starts.prefix { $0 < x - 0.001 }.count) * gaps.width
    }

    private static func extent(of cells: [Cell]) -> Edges? {
        guard let left = cells.map(\.minX).min(), let right = cells.map(\.maxX).max() else { return nil }
        return Edges(left: left, right: right)
    }

    static func isSpace(_ unit: unichar) -> Bool { unit == 0x20 || unit == 0x3000 || (0x2000...0x200A).contains(unit) && unit != 0x2007 }

    static func inkEnd(of range: NSRange, in text: NSString) -> Int {
        var end = NSMaxRange(range)
        while end > range.location, isSpace(text.character(at: end - 1)) || text.character(at: end - 1) == 9 { end -= 1 }
        return end
    }

    static func tab(in line: LoomShapedLine, visible: NSRange, text: NSString, past width: CGFloat) -> Int? {
        let end = inkEnd(of: visible, in: text)
        return cells(of: line, visible: visible, in: text, 0).filter { cell in
            guard cell.range.location > visible.location, text.character(at: cell.range.location) == 9 else { return false }
            return cell.maxX - cell.minX < 0.01 || cell.range.location >= end && cell.maxX - min(0, cell.minX) > width
        }.map(\.range.location).min()
    }

    private static func words(_ cells: [Cell], spaces: [Cell]) -> [Cell] {
        var words: [Cell] = []
        var open = false
        for cell in cells {
            if spaces.contains(where: { $0.range.location == cell.range.location }) {
                open = false
            } else if open, let word = words.last, NSMaxRange(word.range) == cell.range.location || NSMaxRange(cell.range) == word.range.location {
                words[words.count - 1] = Cell(range: NSUnionRange(word.range, cell.range), minX: word.minX, maxX: cell.maxX, isRightToLeft: word.isRightToLeft)
            } else {
                words.append(cell)
                open = true
            }
        }
        return words
    }

    private static func cells(of line: LoomShapedLine, visible: NSRange, in text: NSString, _ offset: Int) -> [Cell] {
        let clusters = line.clusters(in: text).map { LoomLineCluster(location: $0.location - offset, extent: $0.extent) }
        let starts = clusters.map(\.location).sorted()
        let ordered = zip(starts, starts.dropFirst()).allSatisfy { $0 < $1 } && clusters.map(\.location) == starts
        let runs = line.containsRightToLeft ? line.directionRuns.filter(\.isRightToLeft).map { $0.range.moved(-offset) } : []
        return clusters.indices.map { index in
            let cluster = clusters[index]
            let next = ordered ? index + 1 < starts.count ? starts[index + 1] : nil : starts.first { $0 > cluster.location }
            return Cell(range: NSRange(location: cluster.location, length: max(0, (next ?? NSMaxRange(visible)) - cluster.location)),
                        minX: cluster.extent.minX, maxX: cluster.extent.maxX, isRightToLeft: runs.contains { NSLocationInRange(cluster.location, $0) })
        }
    }
}
