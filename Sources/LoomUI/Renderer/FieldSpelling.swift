#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomSpelling
import LoomUI

struct FieldSpelling {
    static let mostLetters = 4_096
    static let longestTurn: UInt64 = 4_000_000

    var sent: UInt64?
    private(set) var marks: [Range<Int>] = [] { didSet { if marks != oldValue { sent = nil } } }
    private(set) var text = ""
    private var letters: [UInt16] = []
    private var session = LoomTextCheckingSession()
    private var pending = IndexSet()
    private var selection = 0..<0
    private var revision: Int?
    private var isComposing = false

    var isPending: Bool { !pending.isEmpty }

    func waits(in seen: Range<Int>) -> Bool { pending.intersects(integersIn: seen) }

    func needsUpdate(_ checker: LoomSpellingChecker, seen: Range<Int>) -> Bool { revision != checker.revision || waits(in: seen) }

    mutating func update(_ edit: LoomTextEdit, _ checker: LoomSpellingChecker, seen: Range<Int> = 0..<Int.max, isLeft: Bool = false) {
        follow(edit.text)
        guard edit.marked == nil else { isComposing = true; return }
        let types = (edit.isTyping || isComposing) && !isLeft && edit.selection.isEmpty
        isComposing = false
        if revision != checker.revision {
            revision = checker.revision
            session.skippedRange = nil
            pending = IndexSet(integersIn: letters.indices)
        } else if isLeft || selection != edit.selection {
            let caret = NSRange(isLeft ? letters.count + 1..<letters.count + 1 : edit.selection)
            if let skipped = session.takeRecheckSkippedRange(selection: caret).flatMap({ Range($0) }) { add(skipped) }
        }
        selection = edit.selection
        check(seen, typingAt: types ? edit.caret : nil, checker)
    }

    private mutating func add(_ range: Range<Int>) {
        pending.insert(integersIn: range.isEmpty ? max(0, range.lowerBound - 1)..<min(letters.count, range.upperBound + 1) : range)
    }

    private mutating func follow(_ new: String) {
        guard text != new || text.utf16.count != new.utf16.count else { return }
        let old = letters
        (text, letters, sent) = (new, Array(new.utf16), marks.isEmpty ? sent : nil)
        var start = 0, end = 0
        let shared = min(old.count, letters.count)
        while start < shared, old[start] == letters[start] { start += 1 }
        while end < shared - start, old[old.count - 1 - end] == letters[letters.count - 1 - end] { end += 1 }
        let last = old.count - end, delta = letters.count - old.count
        func untouched(_ range: Range<Int>) -> Range<Int>? {
            range.upperBound < start ? range : range.lowerBound > last ? range.lowerBound + delta..<range.upperBound + delta : nil
        }
        marks = marks.compactMap(untouched)
        pending.remove(integersIn: start..<last)
        if delta != 0 { pending.shift(startingAt: last, by: delta) }
        add(start..<letters.count - end)
        if let skipped = session.skippedRange.flatMap({ Range($0) }) {
            session.skippedRange = nil
            if let kept = untouched(skipped) { add(kept) }
        }
    }

    private mutating func check(_ seen: Range<Int>, typingAt caret: Int?, _ checker: LoomSpellingChecker) {
        let waiting = pending.intersection(IndexSet(integersIn: seen.clamped(to: letters.indices)))
        guard let wanted = waiting.rangeView.first else { return }
        var range = LoomSpellingWord.surroundings(of: wanted, in: letters)
        if range.count > Self.mostLetters {
            let cut = range.lowerBound + Self.mostLetters
            range = range.lowerBound..<LoomSpellingWord.surroundings(of: cut..<cut, in: letters).upperBound
        }
        let words = LoomSpellingWord.words(in: letters, range)
        let typed = caret.flatMap { LoomSpellingWord.typed(at: $0, in: words) }
        var found: [Range<Int>] = []
        let start = DispatchTime.now().uptimeNanoseconds
        for word in words where word != typed {
            found += checker.misspellings(among: [word])
            guard DispatchTime.now().uptimeNanoseconds - start > Self.longestTurn, word.range.upperBound < range.upperBound else { continue }
            range = range.lowerBound..<word.range.upperBound
            break
        }
        pending.remove(integersIn: range)
        let flags = session.classifyResults(found.map { .spelling(NSRange($0)) }, activeCaret: nil, textLength: letters.count).compactMap { Range($0.range) }
        if let typed { session.skippedRange = NSRange(typed.range) }
        marks = (marks.filter { !$0.overlaps(range) } + flags).sorted { $0.lowerBound < $1.lowerBound }
    }
}

extension Field {
    static func checksSpelling(_ e: Element) -> Bool { multiline(e) && !secret(e) }
}

extension FieldLayout {
    var visible: Range<Int> {
        guard !edit.text.isEmpty else { return 0..<0 }
        let text = edit.text, bytes = text.utf8.count
        let row = max(1, block.height), last = block.lines - 1
        func line(_ y: CGFloat, _ more: Double) -> Int { Int(max(0, min(Double(last), (Double(y) - top) / row + more))) }
        func offset(_ byte: Int) -> Int { text.utf8.index(text.startIndex, offsetBy: max(0, min(bytes, byte - prefix))).utf16Offset(in: text) }
        let first = line(area.minY, -2), end = line(area.maxY, 2)
        return (first == 0 ? 0 : offset(block.start(first)))..<(end >= last ? edit.length : offset(block.end(end)))
    }

    func dots(under marks: [Range<Int>]) -> [CGRect] {
        let visible = visible
        return marks.filter { $0.overlaps(visible) }.flatMap(rects).filter { $0.maxY > area.minY && $0.minY < area.maxY }.flatMap { line in
            LoomTextCheckingSession.underlineDotRects(lineMinY: Double(line.minY), lineMaxY: Double(line.maxY), baselineOffsetY: block.ascent, boundsMinX: Double(line.minX),
                                                      boundsMaxX: Double(line.maxX), insetX: 0, originY: 0).map { CGRect(x: $0.origin.x, y: $0.origin.y, width: $0.size.width, height: $0.size.height) }
        }
    }
}

extension Painter {
    static let misspelled = (light: Ink(rgb: 0xFF3B30), dark: Ink(rgb: 0xFF453A))

    func checkSpelling(_ active: Field?, _ e: Element, _ layout: FieldLayout) -> Field? {
        guard let speller = Screen.speller, Field.checksSpelling(e) else { return nil }
        let last = leftFields.first { $0.element === e && $0.spelling.text == (active?.edit.text ?? texts.text(e)) }
        guard let field = active ?? last else { return nil }
        let seen = layout.visible
        if let active, let last { active.spelling = last.spelling; leftFields.removeAll { $0 === last } }
        if active != nil || field.spelling.needsUpdate(speller, seen: seen) { field.spelling.update(field.edit, speller, seen: seen, isLeft: active == nil) }
        if field.spelling.waits(in: seen), field.edit.marked == nil { again(1.0 / 60) }
        return field
    }

    func leave(_ field: Field) {
        guard let speller = Screen.speller, let e = field.element, Field.checksSpelling(e) else { return }
        field.spelling.update(field.edit, speller, seen: 0..<0, isLeft: true)
        leftFields.removeAll { $0.element == nil || $0.element === e }
        leftFields.append(field)
    }
}

extension Screen {
    func spellingMenu(_ field: Field, over offset: Int, at p: CGPoint, enabled: Set<EditMenu.Command>) -> EditMenu? {
        guard let speller = Self.speller, let e = field.element, Field.checksSpelling(e) else { return nil }
        field.spelling.update(field.edit, speller)
        guard let range = field.spelling.marks.first(where: { $0.lowerBound <= offset && offset <= $0.upperBound }) else { return nil }
        let word = field.edit[range], room = Int((Double(top.size.height) - EditMenu.spellingHeight) / EditMenu.row)
        let waiting = EditMenu(at: p, commands: EditMenu.Misspelling(range: range, word: word, guesses: []).commands + EditMenu.Command.editing, enabled: [], in: top.size, rightToLeft: rightToLeft)
        openMenu = waiting
        speller.suggestions(for: word, limit: min(TextEditorMenuPolicy.maxSpellingGuesses, max(1, room)), isWanted: { [weak self, weak panel = waiting.panel] in panel != nil && self?.openMenu?.panel === panel }) { [weak self, weak panel = waiting.panel] guesses in
            guard let self, let panel, self.openMenu?.panel === panel else { return }
            let miss = EditMenu.Misspelling(range: range, word: word, guesses: guesses)
            self.openMenu = EditMenu(at: p, commands: miss.commands + EditMenu.Command.editing, enabled: enabled.union(miss.commands).subtracting([.noGuesses]), misspelling: miss, on: self)
            RenderWindows.holding(self.top).perform { loom_host_redraw() }
        }
        return openMenu
    }

    func choose(_ command: EditMenu.Command, for misspelling: EditMenu.Misspelling) -> Bool {
        guard let speller = Self.speller, let field = painter.field, field.edit[misspelling.range] == misspelling.word else { return false }
        switch command {
        case let .guess(word): replace(misspelling.range, with: word, in: field)
        case .ignoreSpelling: speller.ignore(misspelling.word)
        case .learnSpelling: speller.learn(misspelling.word)
        default: return false
        }
        return true
    }
}
#endif
