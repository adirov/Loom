import Foundation
import LoomGeometry
import LoomCore

final class TextEditorTypesetterLayout: TextEditorLayout {
    private struct Entry {
        var length: Int
        var typeset: TextEditorTypesetParagraph?
        var edited: (paragraph: TextEditorTypesetParagraph, edit: TextEditorTypesetParagraph.Edit)?
    }

    var onEdit: ((_ range: NSRange, _ delta: Int, _ characters: Bool, _ attributes: Bool) -> Void)?
    private(set) var underlines = TextEditorMarks<TextEditorUnderline>()
    var system = LoomSystem.current
    let storage: NSMutableAttributedString
    private var changesItself = false
    private var spelling = TextEditorMarks<LoomTextCheckingSession.Mark>()
    private var settings: TextEditorTypesetSettings
    private let heights = TextEditorFontHeights()
    private var entries: [Entry] = []
    private var starts: [Int] = [0]
    private var tops: [CGFloat] = [0]
    private var knownUsed: CGRect?

    init(width: CGFloat = 0, padding: CGFloat = 0) {
        settings = TextEditorTypesetSettings(width: width, padding: padding)
        let storage = TextEditorStorage.empty()
        self.storage = storage
        storage.onChange = { [weak self] in self?.follow($0, length: $1, characters: $2) }
    }

    var linePadding: CGFloat { settings.padding }

    var padding: CGFloat {
        get { settings.padding }
        set { set(\.padding, newValue) }
    }

    func setInk(_ color: LoomColor?, in range: NSRange) {
        guard range.length > 0 else { return }
        if let color { settings.inks.set(color, in: range) } else { settings.inks.clear(range) }
        reset(range)
    }

    private func reset(_ range: NSRange) {
        guard !entries.isEmpty else { return }
        let region = paragraphs(from: range.location, through: max(range.location, NSMaxRange(range) - 1))
        for index in region { entries[index] = Entry(length: entries[index].length) }
        moved(from: region.lowerBound)
    }

    private func follow(_ range: NSRange, length: Int, characters: Bool) {
        guard !changesItself else { return }
        guard characters else {
            reset(range)
            onEdit?(range, 0, false, true)
            return
        }
        let last = starts[starts.count - 1], region = paragraphs(from: max(0, range.location - 1), through: min(last, NSMaxRange(range)))
        edited(range, length: length, in: region)
    }

    private func edited(_ range: NSRange, length: Int, in region: Range<Int>) {
        let delta = length - range.length
        split(region, edit: range, delta: delta)
        spelling.edit(range, length: length)
        underlines.edit(range, length: length)
        settings.inks.edit(range, length: length)
        onEdit?(NSRange(location: range.location, length: length), delta, true, true)
    }

    var isOneLine: Bool {
        get { settings.isOneLine }
        set { set(\.isOneLine, newValue) }
    }

    private func set<Value: Equatable>(_ setting: WritableKeyPath<TextEditorTypesetSettings, Value>, _ value: Value) {
        guard value != settings[keyPath: setting] else { return }
        settings[keyPath: setting] = value
        invalidate()
    }

    private var shown: Range<Int> { settings.isOneLine ? 0..<min(1, entries.count) : entries.indices }

    var text: NSAttributedString { storage }

    var width: CGFloat {
        get { settings.width }
        set { set(\.width, newValue) }
    }

    var rules: LoomEditorLineRules? {
        get { settings.rules }
        set {
            settings.rules = newValue
            invalidate()
        }
    }

    func invalidate() {
        for index in entries.indices { entries[index] = Entry(length: entries[index].length) }
        moved(from: 0)
    }

    func replace(_ range: NSRange, with text: NSAttributedString) {
        let last = storage.length
        let region = paragraphs(from: max(0, range.location - 1), through: min(last, NSMaxRange(range)))
        changesItself = true
        storage.replaceExactly(in: range, with: text.storable)
        changesItself = false
        edited(range, length: text.length, in: region)
    }

    private var characters: NSString { storage.mutableString }

    private func paragraphs(from first: Int, through last: Int) -> Range<Int> {
        guard !entries.isEmpty else { return 0..<0 }
        return paragraph(at: first)..<(paragraph(at: last) + 1)
    }

    private func paragraph(at character: Int) -> Int {
        min(entries.count - 1, max(0, starts.prefixEnd { $0 <= character } - 1))
    }

    private func split(_ region: Range<Int>, edit: NSRange, delta: Int) {
        let characters = self.characters, end = starts[region.upperBound] + delta
        var fresh: [Entry] = []
        var location = starts[region.lowerBound]
        while location < end {
            var next = 0
            characters.getParagraphStart(nil, end: &next, contentsEnd: nil, for: NSRange(location: location, length: 0))
            fresh.append(Entry(length: next - location))
            location = next
        }
        if fresh.count == region.count {
            for (index, old) in zip(fresh.indices, region) {
                let start = starts[old], length = entries[old].length
                if edit.location >= start + length || NSMaxRange(edit) <= start, fresh[index].length == length {
                    fresh[index].typeset = entries[old].typeset
                } else if edit.location >= start, NSMaxRange(edit) <= start + length, let typeset = entries[old].typeset {
                    fresh[index].edited = (typeset, (edit.location - start, edit.length + delta, delta))
                }
            }
        }
        entries.replaceSubrange(region, with: fresh)
        starts.removeSubrange((region.lowerBound + 1)...)
        starts.reserveCapacity(entries.count + 1)
        for entry in entries[region.lowerBound...] { starts.append(starts[starts.count - 1] + entry.length) }
        if settings.rules != nil {
            for index in max(0, region.lowerBound - 1)..<min(entries.count, region.lowerBound + fresh.count + 1) { entries[index] = Entry(length: entries[index].length) }
        }
        moved(from: max(0, region.lowerBound - 1))
    }

    private func moved(from index: Int) {
        tops.removeSubrange(min(tops.count, index + 1)...)
        knownUsed = nil
    }

    private func typeset(_ index: Int) -> TextEditorTypesetParagraph {
        if let known = entries[index].typeset, known.isFirst == (index == 0) || !known.hasSpaceBefore { return known }
        let range = NSRange(location: starts[index], length: entries[index].length)
        let paragraph = TextEditorTypesetParagraph(storage, range, isFirst: index == 0, settings: settings, heights: heights, previous: entries[index].edited)
        entries[index].typeset = paragraph
        entries[index].edited = nil
        return paragraph
    }

    private func top(of index: Int) -> CGFloat {
        while tops.count <= index { tops.append(tops[tops.count - 1] + typeset(tops.count - 1).height) }
        return tops[index]
    }

    private typealias Place = (line: TextEditorTypesetLine, window: TextEditorTypesetWindow, start: Int, top: CGFloat)

    private func place(at character: Int) -> Place? {
        guard !entries.isEmpty else { return nil }
        let index = paragraph(at: character), window = typeset(index).window(at: character - starts[index]), start = starts[index] + window.start
        return (window.line(at: character - start), window, start, top(of: index) + window.top)
    }

    private func enumerate(_ range: NSRange, _ body: (Place, NSRange) -> Void) {
        guard range.length > 0, !entries.isEmpty else { return }
        for index in paragraphs(from: range.location, through: NSMaxRange(range) - 1).clamped(to: shown) {
            let paragraph = typeset(index), top = top(of: index)
            for window in paragraph.windows[max(0, paragraph.windows.prefixEnd { $0.start + starts[index] <= range.location } - 1)...] {
                let start = starts[index] + window.start, first = max(0, range.location - start)
                let local = NSRange(location: first, length: max(0, NSMaxRange(range) - start - first))
                for line in window.lines[max(0, window.lines.prefixEnd { $0.range.location <= first } - 1)...] {
                    let part = NSIntersectionRange(line.range, local)
                    guard part.length > 0 else { break }
                    body((line, window, start, top + window.top), part)
                }
            }
        }
    }

    var used: CGRect {
        if let knownUsed { return knownUsed }
        var result = CGRect.null
        for index in shown {
            let top = top(of: index)
            result = result.union(typeset(index).used.offsetBy(dx: 0, dy: top))
        }
        if let ending { result = result.union(ending.used) }
        knownUsed = result
        return result
    }

    var lastEmptyLine: CGRect { ending?.rect ?? .zero }

    var endingCaret: CGRect? { ending.map { CGRect(x: $0.used.midX, y: $0.used.minY, width: 0, height: $0.used.height) } }

    private var ending: (rect: CGRect, used: CGRect)? {
        let length = storage.length
        if length > 0 {
            guard !settings.isOneLine, let scalar = Unicode.Scalar(characters.character(at: length - 1)), TextEditorTypesetParagraph.lineBreaks.contains(scalar) else { return nil }
        }
        let fields = length > 0 ? storage.attributes(at: length - 1, effectiveRange: nil) : [:]
        let style = TextEditorParagraphStyle(fields[.paragraphStyle]), size = heights.height(LoomFont.attribute(fields[.font]))
        let height = style.height(size.ascent + size.descent) + (size.bottom - size.descent).rounded()
        let before = settings.before(style, isFirst: length == 0, character: length)
        let rect = settings.rect(height: before + height, character: length).offsetBy(dx: 0, dy: top(of: entries.count))
        let edges = settings.edges(rect, style, isFirst: true), x: CGFloat
        switch style.edge {
        case .left: x = edges.left
        case .right: x = edges.right
        case .center: x = (edges.left + edges.right) / 2
        }
        return (rect, CGRect(x: x - settings.padding, y: rect.minY + before, width: settings.padding * 2, height: height))
    }

    func lineHeight(_ attributes: [NSAttributedString.Key: Any]) -> CGFloat {
        let height = heights.height(LoomFont.attribute(attributes[.font]) ?? .systemFont(ofSize: LoomFont.systemFontSize))
        return (height.ascent + height.bottom).rounded()
    }

    func line(at character: Int) -> TextEditorLine {
        guard let (line, _, start, top) = place(at: character) else {
            return TextEditorLine(range: NSRange(location: 0, length: 0), rect: lastEmptyLine, used: used)
        }
        return TextEditorLine(range: line.range.moved(start), rect: line.frame.rect.offsetBy(dx: 0, dy: top), used: line.frame.used.offsetBy(dx: 0, dy: top))
    }

    func segments(of range: NSRange) -> [TextEditorSegment] {
        var segments: [TextEditorSegment] = []
        enumerate(range) { place, part in
            let (line, _, start, top) = place
            guard let extent = line.extent(of: part) else { return }
            let used = line.frame.used.offsetBy(dx: 0, dy: top)
            segments.append(TextEditorSegment(
                range: extent.range.moved(start), line: line.frame.rect.offsetBy(dx: 0, dy: top),
                bounds: CGRect(x: extent.minX, y: used.minY, width: extent.maxX - extent.minX, height: used.height),
                continues: NSMaxRange(range) > NSMaxRange(line.range) + start))
        }
        return segments
    }

    func boxes(of range: NSRange) -> [CGRect]? {
        var boxes: [CGRect] = []
        enumerate(range) { place, part in
            let (line, _, _, top) = place
            let used = line.frame.used
            boxes += line.cells.filter { NSIntersectionRange($0.range, part).length > 0 }.map { CGRect(x: $0.minX, y: used.minY + top, width: $0.maxX - $0.minX, height: used.height) }
        }
        return boxes
    }

    func glyphOrigin(at character: Int) -> CGPoint {
        guard let (line, window, start, _) = place(at: character), let cell = line.cell(at: character - start) else { return .zero }
        let x = cell.range.location == character - start ? cell.minX : cell.end
        return CGPoint(x: x - line.frame.rect.minX, y: line.frame.baseline + window.drop(at: character - start))
    }

    func trailingX(at character: Int) -> CGFloat {
        guard let (line, _, start, _) = place(at: character), let cell = line.cell(at: character - start) else { return 0 }
        return cell.maxX
    }

    func hit(_ point: CGPoint) -> (character: Int, fraction: CGFloat) {
        guard !entries.isEmpty, point.y >= 0 else { return (0, 0) }
        while tops.count <= entries.count, tops[tops.count - 1] <= point.y { _ = top(of: tops.count) }
        guard tops[tops.count - 1] > point.y else { return (storage.length - 1, 1) }
        let index = tops.prefixEnd { $0 <= point.y } - 1
        let window = typeset(index).window(atHeight: point.y - tops[index])
        let hit = window.line(atHeight: point.y - tops[index] - window.top).hit(point.x)
        return (starts[index] + window.start + hit.character, hit.fraction)
    }

    func bidiLine(_ range: NSRange, in line: TextEditorLine) -> LoomBidiLine? {
        guard range.length > 0, range.location == line.range.location && isRightToLeft(at: range.location) || characters.substring(with: range).unicodeScalars.contains(where: LoomTextDirection.belongsToRightToLeftScript),
              let (typeset, _, start, _) = place(at: range.location) else { return nil }
        let runs = typeset.rightToLeftRuns.map { NSIntersectionRange($0.moved(start), range) }.filter { $0.length > 0 }
        return LoomBidiLine(range: range, full: line.range, rightToLeftBase: isRightToLeft(at: range.location), rightToLeftRuns: runs) { typeset.caret(at: $0 - start) }
    }

    func isRightToLeft(at index: Int) -> Bool { LoomWritingDirection.paragraphIsRightToLeft(storage, characters: characters, at: index) ?? false }

    func alignParagraphs(around range: NSRange, interfaceRightToLeft: Bool) {
        let first = min(range.location, storage.length)
        guard characters.paragraphRange(for: NSRange(location: first, length: 0)).length > 0 else { return }
        for index in paragraphs(from: first, through: max(first, min(NSMaxRange(range), storage.length) - 1)) {
            let paragraph = NSRange(location: starts[index], length: entries[index].length)
            let changes = LoomWritingDirection.paragraphAlignmentChanges(in: storage, paragraph: paragraph, rightToLeft: isRightToLeft(at: paragraph.location) || interfaceRightToLeft)
            guard let first = changes.first, let last = changes.last else { continue }
            changesItself = true
            for change in changes { storage.addAttribute(.paragraphStyle, value: change.value, range: change.range) }
            changesItself = false
            entries[index] = Entry(length: entries[index].length)
            moved(from: index)
            onEdit?(NSUnionRange(first.range, last.range), 0, false, true)
        }
    }

    func word(at index: Int) -> NSRange {
        guard !entries.isEmpty else { return NSRange(location: 0, length: 0) }
        let paragraph = self.paragraph(at: index), start = starts[paragraph]
        let word = edit(start, entries[paragraph].length).dictionaryWord(at: index - start)
        return NSRange(location: start + word.lowerBound, length: word.count)
    }

    func nextWord(from index: Int, forward: Bool) -> Int {
        guard !entries.isEmpty else { return 0 }
        var paragraph = self.paragraph(at: forward ? index : max(0, index - 1)), index = index
        while entries.indices.contains(paragraph) {
            let before = forward || paragraph == 0 ? 0 : 1
            let start = starts[paragraph] - before, end = starts[paragraph + 1]
            let found = start + edit(start, end - start).dictionaryWord(from: index - start, forward: forward, on: system)
            if forward ? found < end || system == .windows : found > start { return found }
            index = forward ? end : starts[paragraph]
            paragraph += forward ? 1 : -1
        }
        return index
    }

    private func edit(_ start: Int, _ length: Int) -> LoomTextEdit {
        LoomTextEdit(characters.substring(with: NSRange(location: start, length: length)), multiline: true)
    }

    func underline(_ range: NSRange, _ underline: TextEditorUnderline) { underlines.set(underline, in: range) }
    func clearUnderlines() { underlines = TextEditorMarks() }
    func flag(_ range: NSRange, _ mark: LoomTextCheckingSession.Mark) { spelling.set(mark, in: range) }
    func clearFlags(in range: NSRange) { spelling.clear(range) }
    func flagState(at index: Int) -> (state: Int, range: NSRange)? { spelling.run(at: index).map { ($0.value.rawValue, $0.range) } }
    func flags() -> [(mark: LoomTextCheckingSession.Mark, range: NSRange)] { spelling.runs.map { ($0.value, $0.range) } }

    func drawn(in area: CGRect, visit: (_ line: TextEditorTypesetLine, _ start: Int, _ top: CGFloat) -> Void) {
        for index in shown {
            let top = top(of: index)
            guard top < area.maxY else { return }
            let paragraph = typeset(index)
            guard top + paragraph.height > area.minY else { continue }
            for window in paragraph.windows {
                let top = top + window.top
                for line in window.lines where line.frame.rect.minY + top < area.maxY && line.frame.rect.maxY + top > area.minY { visit(line, starts[index] + window.start, top) }
            }
        }
    }
}

private extension NSAttributedString {
    var storable: NSAttributedString {
        #if canImport(Darwin)
        return self
        #else
        var runs: [(range: NSRange, fields: [NSAttributedString.Key: Any])] = [], isStorable = true, end = 0
        while end < length {
            var range = NSRange()
            let fields = attributes(at: end, effectiveRange: &range).mapValues { value -> Any in
                guard type(of: value) == CGFloat.self, let number = value as? CGFloat else { return value }
                isStorable = false
                return Double(number)
            }
            runs.append((range, fields))
            end = NSMaxRange(range)
        }
        guard !isStorable else { return self }
        let result = NSMutableAttributedString(string: string)
        for run in runs { result.setAttributes(run.fields, range: run.range) }
        return result
        #endif
    }
}
