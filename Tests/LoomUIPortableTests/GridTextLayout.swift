import Foundation
import LoomCore
@testable import LoomUI

final class GridTextLayout: TextEditorLayout {
    static let cell = CGSize(width: 10, height: 20)

    var onEdit: ((NSRange, Int, Bool) -> Void)?
    var width: CGFloat = 0
    private let content = NSMutableAttributedString(string: "")
    private var marks: [(mark: LoomTextCheckingSession.Mark, range: NSRange)] = []
    private(set) var underlines: [(range: NSRange, style: TextEditorUnderline)] = []

    var text: NSAttributedString { content }

    func replace(_ range: NSRange, with text: NSAttributedString) {
        content.replaceCharacters(in: range, with: text)
        onEdit?(NSRange(location: range.location, length: text.length), text.length - range.length, true)
    }

    func setText(_ text: NSAttributedString) {
        replace(NSRange(location: 0, length: content.length), with: text)
    }

    private var characters: NSString { content.string as NSString }
    private var columns: Int { max(1, Int(width / Self.cell.width)) }

    private var rows: [NSRange] {
        let text = characters
        var rows: [NSRange] = []
        var start = 0
        while start < text.length {
            var end = start
            while end < text.length, end - start < columns, text.character(at: end) != 10 { end = NSMaxRange(text.rangeOfComposedCharacterSequence(at: end)) }
            if end < text.length, text.character(at: end) == 10 { end += 1 }
            rows.append(NSRange(location: start, length: end - start))
            start = end
        }
        return rows
    }

    private func rect(ofRow row: Int) -> CGRect {
        CGRect(x: 0, y: CGFloat(row) * Self.cell.height, width: width, height: Self.cell.height)
    }

    private func visible(_ row: NSRange) -> Int {
        row.length > 0 && characters.character(at: NSMaxRange(row) - 1) == 10 ? row.length - 1 : row.length
    }

    private var endsWithNewline: Bool { content.length > 0 && characters.character(at: content.length - 1) == 10 }

    private func row(of character: Int) -> (index: Int, range: NSRange) {
        let rows = self.rows
        let index = rows.firstIndex { NSLocationInRange(character, $0) } ?? rows.count - 1
        return (index, rows[index])
    }

    var used: CGRect {
        let rows = self.rows
        let height = CGFloat(rows.count + (endsWithNewline ? 1 : 0)) * Self.cell.height
        return CGRect(x: 0, y: 0, width: CGFloat(rows.map(visible).max() ?? 0) * Self.cell.width, height: height)
    }

    var lastEmptyLine: CGRect { endsWithNewline ? rect(ofRow: rows.count) : .zero }

    func lineHeight(_ attributes: [NSAttributedString.Key: Any]) -> CGFloat { Self.cell.height }

    func emptyLine(_ attributes: [NSAttributedString.Key: Any]) -> LoomEmptyLine { LoomEmptyLine(edge: .left, indent: 0, padding: 0, width: width) }

    func line(at character: Int) -> TextEditorLine {
        let row = self.row(of: character)
        let rect = self.rect(ofRow: row.index)
        return TextEditorLine(range: row.range, rect: rect, used: CGRect(x: 0, y: rect.minY, width: CGFloat(visible(row.range)) * Self.cell.width, height: rect.height))
    }

    func segments(of range: NSRange) -> [TextEditorSegment] {
        rows.enumerated().compactMap { index, row in
            let piece = NSIntersectionRange(row, range)
            guard piece.length > 0 else { return nil }
            let line = rect(ofRow: index)
            let start = CGFloat(piece.location - row.location) * Self.cell.width
            let end = NSMaxRange(piece) - row.location > visible(row) ? width : CGFloat(NSMaxRange(piece) - row.location) * Self.cell.width
            return TextEditorSegment(range: piece, line: line, bounds: CGRect(x: start, y: line.minY, width: end - start, height: line.height),
                                     continues: NSMaxRange(range) > NSMaxRange(row))
        }
    }

    func glyphOrigin(at character: Int) -> CGPoint {
        CGPoint(x: CGFloat(character - row(of: character).range.location) * Self.cell.width, y: 15)
    }

    func trailingX(at character: Int) -> CGFloat { glyphOrigin(at: character).x + Self.cell.width }

    func frame(of range: NSRange) -> CGRect? { segments(of: range).first?.bounds }

    func hit(_ point: CGPoint) -> (character: Int, fraction: CGFloat) {
        let rows = self.rows
        let row = rows[min(max(0, Int(point.y / Self.cell.height)), rows.count - 1)]
        let column = max(0, point.x / Self.cell.width)
        guard Int(column) < row.length else { return (NSMaxRange(row) - 1, 1) }
        return (row.location + Int(column), column - CGFloat(Int(column)))
    }

    func bidiLine(_ range: NSRange, in line: TextEditorLine) -> LoomBidiLine? { nil }
    func isRightToLeft(at index: Int) -> Bool { false }
    func alignParagraphs(around range: NSRange, interfaceRightToLeft: Bool) {}
    func aligned(_ attributes: [NSAttributedString.Key: Any], toRight: Bool) -> [NSAttributedString.Key: Any] { attributes }

    func word(at index: Int) -> NSRange {
        let word = LoomTextEdit(content.string, multiline: true).word(at: index)
        return NSRange(location: word.lowerBound, length: word.count)
    }

    func nextWord(from index: Int, forward: Bool) -> Int { LoomTextEdit(content.string, multiline: true).word(from: index, forward: forward) }

    func attachments(in range: NSRange) -> [TextEditorAttachment] {
        var found: [TextEditorAttachment] = []
        content.enumerateAttribute(.attachment, in: range, options: []) { value, range, _ in
            guard let value = value as? LoomTextInlineAttachment else { return }
            found.append(TextEditorAttachment(value: value, text: value.text, box: value.box, range: range))
        }
        return found
    }

    func underline(_ range: NSRange, _ underline: TextEditorUnderline) { underlines.append((range, underline)) }
    func clearUnderlines() { underlines = [] }
    func flag(_ range: NSRange, _ mark: LoomTextCheckingSession.Mark) { marks.append((mark, range)) }
    func clearFlags(in range: NSRange) { marks.removeAll { NSIntersectionRange($0.range, range).length > 0 } }

    func flagState(at index: Int) -> (state: Int, range: NSRange)? {
        marks.first { NSLocationInRange(index, $0.range) }.map { ($0.mark.rawValue, $0.range) }
    }

    func flags() -> [(mark: LoomTextCheckingSession.Mark, range: NSRange)] { marks }
}

final class GridEditor: LoomTextEditor {
    let grid = GridTextLayout()
    var size = CGSize(width: 100, height: 100)
    var clipboard: NSAttributedString?
    var misspellings: [NSRange] = []
    var dashes: [NSRange] = []
    var dragged: String?
    var revealed: CGRect?
    private(set) var base: [TextEditorPaint] = []
    private(set) var caret: [TextEditorPaint] = []

    init(_ text: String = "", columns: Int = 10) {
        super.init(grid, history: TextEditorUndoStack(), attributes: [:], substitutions: .init(quote: false, dash: false, correction: false, replacement: false))
        size.width = CGFloat(columns) * GridTextLayout.cell.width
        caretBlinkInterval = 0
        grid.onEdit = { [weak self] range, delta, characters in self?.processEdit(range: range, delta: delta, characters: characters, attributes: false) }
        layout()
        setFocused(true)
        setAttributedText(NSAttributedString(string: text))
    }

    override var viewport: CGSize? { size }
    override var canPaste: Bool { clipboard != nil }

    override func writeCopy(_ text: NSAttributedString) -> Bool {
        clipboard = text
        return true
    }

    override func pastedText(rich: Bool) -> NSAttributedString? { clipboard }
    override func startDrag(_ text: NSAttributedString, frame: CGRect, event: LoomInputEvent) { dragged = text.string }
    override func revealInEnclosingView(_ rect: CGRect) { revealed = rect }

    override func checkingResults(in range: NSRange, spelling: Bool, grammar: Bool) -> [LoomTextCheckingSession.CheckResult] {
        misspellings.filter { NSIntersectionRange($0, range).length > 0 }.map { .spelling($0) }
    }

    override func substitutions(_ kinds: LoomTextCheckingSession.SubstitutionKinds, in range: NSRange) -> [LoomTextCheckingSession.SubstitutionCandidate] {
        kinds.contains(.dash) ? dashes.map { .init(kind: .dash, range: $0, replacement: "\u{2014}") } : []
    }

    override func display(_ base: [TextEditorPaint]?, caret: [TextEditorPaint], invalidating area: CGRect?) {
        if let base { self.base = base }
        self.caret = caret
    }

    func type(_ text: String) {
        for character in text { insert(String(character), replacing: .none) }
    }

    @discardableResult
    func send(_ names: String...) -> Bool { names.map { performAction($0, sender: nil) }.last ?? false }

    func pointer(_ kind: LoomEventKind, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1, modifiers: LoomModifierFlags = []) {
        let event = InputEventStub()
        (event.eventKind, event.clickCount, event.eventModifiers, event.locationInWindow) = (kind, clicks, modifiers, CGPoint(x: x, y: y))
        _ = press(event, at: event.locationInWindow)
    }
}

extension NSRange {
    static let none = NSRange(location: NSNotFound, length: 0)

    init(_ location: Int, _ length: Int = 0) { self.init(location: location, length: length) }
}
