import Foundation
import LoomCore

struct CodeChange: Equatable {
    private(set) var location: Int
    private(set) var removed: Int
    private(set) var inserted: Int

    init(location: Int, removed: Int, inserted: Int) { (self.location, self.removed, self.inserted) = (location, removed, inserted) }

    mutating func join(_ next: CodeChange) {
        let start = min(location, next.location), end = max(location + inserted, next.location + next.removed)
        self = CodeChange(location: start, removed: end - start - inserted + removed, inserted: end - start - next.removed + next.inserted)
    }
}

struct CodeBuffer {
    enum Move {
        case left, right, wordLeft, wordRight, lineStart, lineEnd, start, end
    }

    private struct Step {
        let location: Int
        let removed: String
        var inserted: String
        let before: NSRange
        var after: NSRange
        var isTyped: Bool

        var written: NSRange { NSRange(location: location, length: inserted.utf16.count) }
    }

    static let undoLimit = 1000

    var syntax: CodeTyping.Syntax = .loom
    private(set) var text = ""
    private(set) var selection = NSRange(location: 0, length: 0)
    private(set) var lines = LineOffsetIndex()
    private var anchor = 0
    private var done: [Step] = []
    private var undone: [Step] = []
    private var change: CodeChange?
    private var characters = [0]

    private var source: NSString { text as NSString }
    private var positions: LoomTextEdit { LoomTextEdit(text) }
    private var typing: CodeTyping { CodeTyping(text, syntax: syntax) }
    var length: Int { lines.totalLength }
    var head: Int { selection.location == anchor ? NSMaxRange(selection) : selection.location }
    var canUndo: Bool { !done.isEmpty }
    var canRedo: Bool { !undone.isEmpty }
    var selectedCharacters: Range<Int> {
        let from = characters(before: selection.location) ?? 0, to = characters(before: NSMaxRange(selection)) ?? characters[lines.lineCount]
        return from..<max(from, to)
    }

    private func characters(before offset: Int) -> Int? {
        let units = text.utf16, line = lines.line(forOffset: offset), start = lines.offset(forLine: line)
        let lineStart = units.index(units.startIndex, offsetBy: start)
        return units.index(lineStart, offsetBy: offset - start).samePosition(in: text).map { characters[line - 1] + text.distance(from: lineStart, to: $0) }
    }

    var selectedText: String { source.substring(with: selection) }

    init(_ text: String = "", syntax: CodeTyping.Syntax = .loom) {
        self.syntax = syntax
        reset(text)
    }

    mutating func reset(_ text: String) {
        self.text = text
        lines.rebuild(text)
        characters = [0]
        count(0..<lines.lineCount, over: 0..<0)
        (done, undone, change) = ([], [], nil)
        select(NSRange(location: 0, length: 0))
    }

    mutating func select(_ range: NSRange) {
        let start = boundary(range.location, forward: false), end = boundary(range.location + max(0, range.length), forward: true)
        selection = NSRange(location: start, length: max(0, end - start))
        anchor = start
        endTyping()
    }

    mutating func moveHead(to offset: Int, extending: Bool) {
        let head = boundary(offset, forward: false), start = extending ? anchor : head
        anchor = start
        selection = NSRange(location: min(start, head), length: abs(head - start))
        endTyping()
    }

    mutating func move(_ move: Move, extending: Bool) {
        if !extending, selection.length > 0, move == .left || move == .right {
            return moveHead(to: move == .left ? selection.location : NSMaxRange(selection), extending: false)
        }
        moveHead(to: destination(move), extending: extending)
    }

    func destination(_ move: Move) -> Int {
        switch move {
        case .left: return positions.before(head)
        case .right: return positions.after(head)
        case .wordLeft: return word(from: head, forward: false)
        case .wordRight: return word(from: head, forward: true)
        case .lineStart: return lineStart(at: head)
        case .lineEnd: return content(ofLineAt: head).upperBound
        case .start: return 0
        case .end: return length
        }
    }

    func content(ofLineAt offset: Int) -> Range<Int> {
        let line = lines.line(forOffset: offset), start = lines.offset(forLine: line)
        guard line < lines.lineCount else { return start..<length }
        let end = lines.offset(forLine: line + 1) - 1
        return start..<(end > start && source.character(at: end - 1) == 13 ? end - 1 : end)
    }

    func unit(clicks: Int, at offset: Int) -> NSRange {
        if clicks >= 3 {
            let line = lines.line(forOffset: offset), start = lines.offset(forLine: line)
            return NSRange(location: start, length: (line < lines.lineCount ? lines.offset(forLine: line + 1) : length) - start)
        }
        guard clicks == 2, length > 0 else { return NSRange(location: offset, length: 0) }
        let text = source, at = min(offset, length - 1)
        guard isWord(text.character(at: at)) else { return text.rangeOfComposedCharacterSequence(at: at) }
        var start = at, end = at + 1
        while start > 0, isWord(text.character(at: start - 1)) { start -= 1 }
        while end < length, isWord(text.character(at: end)) { end += 1 }
        return NSRange(location: start, length: end - start)
    }

    mutating func type(_ typed: String) {
        guard typed.count == 1, let character = typed.first, selection.length == 0 else { return replace(selection, with: typed, typed: true) }
        if character.isNewline { return newline() }
        let edit = typing.insertion(of: character, at: selection.location)
        apply(edit, typed: edit.range == nil && edit.selection == nil)
    }

    mutating func newline() {
        let edit = typing.newline(at: selection.location)
        apply(CodeEdit(text: edit.text, range: selection, selection: edit.selection))
    }

    mutating func indent() { insert(String(repeating: " ", count: CodeTyping.indentWidth)) }

    mutating func insert(_ text: String, replacing range: NSRange? = nil) { replace(range ?? selection, with: text) }

    mutating func toggleComment() { apply(typing.commentToggle(selection)) }

    mutating func insertSnippet(_ snippet: String, replacing range: NSRange? = nil) {
        let range = range ?? selection
        let caret = CodeTyping.caret(inInserted: snippet).map { NSRange(location: range.location + $0, length: 0) }
        replace(range, with: snippet, selection: caret)
    }

    mutating func importLibrary(_ library: String) { apply(typing.libraryImport(library, preserving: selection)) }

    mutating func delete(_ move: Move) {
        if selection.length > 0 { return replace(selection, with: "") }
        if move == .left, let pair = typing.emptyPair(around: head) { return replace(pair, with: "") }
        let place = destination(move), target = boundary(place, forward: place > head)
        guard target != head else { return }
        replace(NSRange(location: min(head, target), length: abs(head - target)), with: "")
    }

    mutating func undo() {
        guard let step = done.popLast() else { return }
        write(step.removed, over: step.written)
        select(step.before)
        undone.append(step)
    }

    mutating func redo() {
        guard let step = undone.popLast() else { return }
        write(step.inserted, over: NSRange(location: step.location, length: step.removed.utf16.count))
        select(step.after)
        done.append(step)
    }

    func matchingBrackets(ignoring isIgnored: (Int) -> Bool) -> (Int, Int)? {
        selection.length == 0 ? typing.matchingBrackets(at: head, ignoring: isIgnored) : nil
    }

    private mutating func apply(_ edit: CodeEdit, typed: Bool = false) {
        if let text = edit.text {
            replace(edit.range ?? selection, with: text, selection: edit.selection, typed: typed)
        } else if let selection = edit.selection {
            select(selection)
        }
    }

    private mutating func replace(_ range: NSRange, with inserted: String, selection next: NSRange? = nil, typed: Bool = false) {
        let last = min(max(0, range.location), length), start = splitsPair(last) ? last - 1 : last, end = last + min(max(0, range.length), length - last)
        let range = NSRange(location: start, length: (splitsPair(end) ? end + 1 : end) - start)
        guard range.length > 0 || !inserted.isEmpty else { return next.map { select($0) } ?? () }
        let removed = source.substring(with: range), before = selection
        write(inserted, over: range)
        let after = next ?? NSRange(location: boundary(start + inserted.utf16.count, forward: true), length: 0)
        if typed, removed.isEmpty, let last = done.last, last.isTyped, NSMaxRange(last.written) == start {
            done[done.count - 1].inserted += inserted
            done[done.count - 1].after = after
            (selection, anchor) = (after, after.location)
        } else {
            select(after)
            done.append(Step(location: start, removed: removed, inserted: inserted, before: before, after: selection, isTyped: typed))
            if done.count > Self.undoLimit { done.removeFirst() }
        }
        undone = []
    }

    mutating func takeChange() -> CodeChange? {
        defer { change = nil }
        return change
    }

    private mutating func write(_ inserted: String, over range: NSRange) {
        let units = text.utf16
        let start = units.index(units.startIndex, offsetBy: range.location), end = units.index(start, offsetBy: range.length)
        guard !units[start..<end].elementsEqual(inserted.utf16) else { return }
        text.replaceSubrange(start..<end, with: inserted)
        let next = CodeChange(location: range.location, removed: range.length, inserted: inserted.utf16.count), lineCount = lines.lineCount
        lines.replace(range, with: inserted)
        let first = lines.line(forOffset: next.location) - 1, last = lines.line(forOffset: next.location + next.inserted)
        count(first..<last, over: first..<last + lineCount - lines.lineCount)
        if change?.join(next) == nil { change = next }
    }

    private mutating func count(_ changed: Range<Int>, over old: Range<Int>) {
        let units = text.utf16
        var total = characters[old.lowerBound], added: [Int] = [], offset = lines.offset(forLine: changed.lowerBound + 1)
        var start = units.index(units.startIndex, offsetBy: offset)
        for line in changed {
            let next = line + 1 < lines.lineCount ? lines.offset(forLine: line + 2) : length, end = units.index(start, offsetBy: next - offset)
            total += text.distance(from: start, to: end)
            added.append(total)
            (start, offset) = (end, next)
        }
        let moved = total - characters[old.upperBound]
        characters.replaceSubrange(old.lowerBound + 1..<old.upperBound + 1, with: added)
        guard moved != 0 else { return }
        for line in (changed.upperBound + 1)..<characters.count { characters[line] += moved }
    }

    private mutating func endTyping() {
        if !done.isEmpty { done[done.count - 1].isTyped = false }
    }

    private func lineStart(at offset: Int) -> Int {
        let line = content(ofLineAt: offset), text = source
        let indent = line.first { ![32, 9].contains(text.character(at: $0)) } ?? line.upperBound
        return offset == indent ? line.lowerBound : indent
    }

    private func boundary(_ offset: Int, forward: Bool) -> Int {
        let positions = positions, start = positions.character(at: offset)
        return forward && start < offset ? positions.after(start) : start
    }

    private func splitsPair(_ offset: Int) -> Bool {
        guard offset > 0, offset < length else { return false }
        return UTF16.isTrailSurrogate(source.character(at: offset)) && UTF16.isLeadSurrogate(source.character(at: offset - 1))
    }

    private func word(from offset: Int, forward: Bool) -> Int {
        let text = source
        var at = offset
        if forward {
            while at < length, !isWord(text.character(at: at)) { at += 1 }
            while at < length, isWord(text.character(at: at)) { at += 1 }
        } else {
            while at > 0, !isWord(text.character(at: at - 1)) { at -= 1 }
            while at > 0, isWord(text.character(at: at - 1)) { at -= 1 }
        }
        return at
    }

    private func isWord(_ unit: UInt16) -> Bool {
        guard unit != 95 else { return true }
        guard let scalar = Unicode.Scalar(unit) else { return true }
        return scalar.properties.isAlphabetic || scalar.properties.numericType != nil
    }
}
