import CLoomBridge
import LoomBridge
public struct LoomTextEdit: Equatable, Sendable {
    private struct Snapshot: Equatable {
        let text: String
        let anchor: Int
        let caret: Int
    }

    public enum EditKind: Sendable { case typing, deleting, other }

    private struct Run: Equatable {
        let kind: EditKind
        let end: Int

        func continues(_ kind: EditKind, _ range: Range<Int>) -> Bool {
            self.kind == kind && (kind == .typing ? range == end..<end : range.lowerBound == end || range.upperBound == end)
        }
    }

    public static let undoLimit = 200

    public static func linesPerPage(height: Double, lineHeight: Double) -> Int {
        let rows = Int(exactly: (height / max(1, lineHeight)).rounded(.down)) ?? 1
        return max(2, rows) - 1
    }

    public private(set) var text: String
    public private(set) var anchor: Int
    public private(set) var caret: Int
    public private(set) var marked: Range<Int>?
    public var limit: Int
    public var multiline: Bool
    public var allow = ""
    private var origin: Snapshot?
    private var compositionSource: Range<Int>?
    private var groupStart: Snapshot?
    private var run: Run?
    private var undo: [Snapshot] = []
    private var future: [Snapshot] = []

    public init(_ text: String = "", limit: Int = 0, multiline: Bool = false) {
        self.text = text
        self.limit = limit
        self.multiline = multiline
        caret = text.utf16.count
        anchor = caret
    }

    public var length: Int { text.utf16.count }
    public var selection: Range<Int> { min(anchor, caret)..<max(anchor, caret) }
    public var selected: String { self[selection] }
    public var isTyping: Bool { run?.kind == .typing }
    public var isDeleting: Bool { run?.kind == .deleting }
    public var undoDepth: Int { min(Self.undoLimit, undo.count + (pendingUndo == nil ? 0 : 1)) }

    public subscript(range: Range<Int>) -> String {
        let range = snapped(range)
        return String(text[index(range.lowerBound)..<index(range.upperBound)])
    }

    private func index(_ offset: Int) -> String.Index {
        let at = text.utf16.index(text.startIndex, offsetBy: max(0, min(length, offset)))
        return at.samePosition(in: text.unicodeScalars) ?? text.unicodeScalars.index(before: text.unicodeScalars.index(after: at))
    }

    public func snapped(_ offset: Int) -> Int { index(offset).utf16Offset(in: text) }

    public func snapped(_ range: Range<Int>) -> Range<Int> {
        let start = snapped(range.lowerBound)
        return start..<max(start, snapped(range.upperBound))
    }

    public func bytes(before offset: Int) -> Int { text[..<index(offset)].utf8.count }

    public func offset(byte: Int) -> Int {
        let at = text.utf8.index(text.startIndex, offsetBy: max(0, min(text.utf8.count, byte)))
        return (at.samePosition(in: text.unicodeScalars) ?? text.unicodeScalars.index(before: text.unicodeScalars.index(after: at))).utf16Offset(in: text)
    }

    private func start(holding offset: Int) -> String.Index {
        let at = index(offset)
        guard at < text.endIndex else { return at }
        let held = text[..<text.unicodeScalars.index(after: at)]
        return held.index(before: held.endIndex)
    }

    public func characters(before offset: Int) -> Int { text[..<start(holding: offset)].count }

    public func offset(character: Int) -> Int { text.prefix(max(0, character)).utf16.count }
    public func character(at offset: Int) -> Int { start(holding: offset).utf16Offset(in: text) }

    public func before(_ offset: Int) -> Int {
        let offset = snapped(offset), start = character(at: offset)
        return start < offset ? start : character(at: offset - 1)
    }

    public static func unitsKept(erasing character: String) -> Int {
        Array(character.utf16).lastIndex { 0x530..<0x1950 ~= $0 && !(0x1100..<0x1200 ~= $0) || $0 == 0x200C } ?? 0
    }

    public func erased(before offset: Int) -> Int {
        let end = snapped(offset), start = before(end)
        return start + Self.unitsKept(erasing: self[start..<end])
    }

    public func after(_ offset: Int) -> Int {
        let start = index(character(at: offset))
        return start < text.endIndex ? text.index(after: start).utf16Offset(in: text) : length
    }

    public func pasted(_ text: String) -> String {
        guard !multiline, let line = LoomSingleLine.joined(text), !line.isEmpty else { return text }
        return line
    }

    public static func isWord<Text: BidirectionalCollection<Character>>(_ characters: Text, _ at: Text.Index) -> Bool {
        let c = characters[at]
        if c.isLetter || c.isNumber || c == "_" { return true }
        let next = characters.index(after: at)
        guard joinsWords(c), at > characters.startIndex else { return false }
        let before = characters[characters.index(before: at)]
        if c == "'" || c == "\u{5F3}", isHebrew(before) { return true }
        guard next < characters.endIndex else { return false }
        let after = characters[next]
        switch c {
        case "\"", "\u{5F4}": return isHebrew(before) && isHebrew(after)
        case ",", ";", "\u{66B}", "\u{66C}": return before.isNumber && after.isNumber
        case "\u{AD}", "\u{B7}": return before.isLetter && after.isLetter
        default: return before.isNumber && after.isNumber || before.isLetter && after.isLetter
        }
    }

    static func joinsWords(_ c: Character) -> Bool {
        switch c {
        case "'", "\u{2019}", ".", ",", ";", "\"", "\u{5F3}", "\u{5F4}", "\u{66B}", "\u{66C}", "\u{AD}", "\u{B7}": return true
        default: return false
        }
    }

    private static func isHebrew(_ c: Character) -> Bool {
        c.unicodeScalars.first.map { (0x5D0...0x5F2).contains($0.value) || (0xFB1D...0xFB4F).contains($0.value) } ?? false
    }

    public func word(from offset: Int, forward: Bool) -> Int {
        var at = index(character(at: offset))
        if !forward, at < index(offset) { at = text.index(after: at) }
        func skip(_ letters: Bool) {
            while forward ? at < text.endIndex : at > text.startIndex {
                let next = forward ? at : text.index(before: at)
                guard Self.isWord(text, next) == letters else { return }
                at = forward ? text.index(after: at) : next
            }
        }
        skip(false)
        skip(true)
        return at.utf16Offset(in: text)
    }

    public func word(at offset: Int) -> Range<Int> {
        func kind(_ at: String.Index) -> Int {
            let c = text[at]
            return c.isNewline ? 0 : Self.isWord(text, at) ? 1 : c.isWhitespace ? 2 : 3
        }
        var start = index(character(at: offset))
        if start > text.startIndex, start == text.endIndex || kind(start) == 0 { start = text.index(before: start) }
        let found = start < text.endIndex ? kind(start) : 0
        guard found != 0 else {
            let empty = snapped(offset)
            return empty..<empty
        }
        var end = text.index(after: start)
        while start > text.startIndex {
            let before = text.index(before: start)
            guard kind(before) == found else { break }
            start = before
        }
        while end < text.endIndex, kind(end) == found { end = text.index(after: end) }
        return start.utf16Offset(in: text)..<end.utf16Offset(in: text)
    }

    public mutating func place(_ offset: Int, extending: Bool = false) {
        run = nil
        caret = snapped(offset)
        if !extending { anchor = caret }
    }

    public mutating func select(_ range: Range<Int>, reversed: Bool = false) {
        run = nil
        let range = snapped(range)
        anchor = reversed ? range.upperBound : range.lowerBound
        caret = reversed ? range.lowerBound : range.upperBound
    }

    public mutating func reset(_ value: String) {
        guard !Self.same(value, text) else { return }
        text = value
        marked = nil
        origin = nil
        compositionSource = nil
        run = nil
        undo = []
        future = []
        caret = snapped(caret)
        anchor = snapped(anchor)
        if groupStart != nil { groupStart = snapshot }
    }

    func clean(_ insert: String) -> String {
        var made = String.UnicodeScalarView()
        var returned = false
        for scalar in insert.unicodeScalars {
            let separator = scalar == "\r" || scalar.value == 0x85 || scalar.value == 0x2028 || scalar.value == 0x2029
            let line = separator || (scalar == "\n" && !returned)
            returned = scalar == "\r"
            if line {
                if multiline { made.append("\n") }
            } else if scalar == "\t" || (scalar.value >= 0x20 && scalar.value != 0x7f) {
                made.append(scalar)
            }
        }
        return String(made)
    }

    func normalizedInput(_ raw: String) -> String? {
        let insert = clean(raw)
        return raw.isEmpty || !insert.isEmpty ? insert : nil
    }

    func fitted(_ insert: String, _ range: Range<Int>) -> String {
        guard limit > 0, !insert.isEmpty else { return insert }
        let start = index(range.lowerBound), end = index(range.upperBound)
        guard length - text.utf16.distance(from: start, to: end) + insert.utf16.count > limit else { return insert }
        let head = text[..<start], tail = text[end...]
        let kept = (String(head) + tail).count
        let available = max(0, limit - kept)
        let joinAllowance = (head.isEmpty ? 0 : 2) + (tail.isEmpty ? 0 : 2)
        var made = available >= insert.utf8.count ? insert : String(insert.prefix(available + joinAllowance))
        while !made.isEmpty, (head + made + tail).count > limit { made.removeLast() }
        return made
    }

    private mutating func splice(_ range: Range<Int>, _ insert: String) {
        text.replaceSubrange(index(range.lowerBound)..<index(range.upperBound), with: insert)
    }

    private static func same(_ a: String, _ b: String) -> Bool {
        a.utf8.elementsEqual(b.utf8)
    }

    private var snapshot: Snapshot { Snapshot(text: text, anchor: anchor, caret: caret) }

    public var committedText: String { origin?.text ?? text }

    private var pendingUndo: Snapshot? {
        guard let groupStart, !Self.same(groupStart.text, committedText) else { return nil }
        return groupStart
    }

    mutating func beginUndoGroup() {
        groupStart = origin ?? snapshot
    }

    mutating func endUndoGroup() {
        if let pendingUndo { recordCommit(pendingUndo) }
        groupStart = nil
    }

    private mutating func record(_ old: Snapshot, as kind: EditKind = .other, over range: Range<Int> = 0..<0) {
        guard groupStart == nil, !Self.same(old.text, text) else { return }
        if run?.continues(kind, range) != true { recordCommit(old) }
        run = kind == .other ? nil : Run(kind: kind, end: caret)
    }

    private mutating func recordCommit(_ old: Snapshot) {
        run = nil
        future.removeAll(keepingCapacity: true)
        appendUndo(old)
    }

    private mutating func appendUndo(_ old: Snapshot) {
        undo.append(old)
        if undo.count > Self.undoLimit { undo.removeFirst() }
    }

    private mutating func finish() {
        marked = nil
        if let old = origin { record(old) }
        origin = nil
        compositionSource = nil
    }

    @discardableResult
    public mutating func replace(_ range: Range<Int>? = nil, with raw: String, as kind: EditKind = .other) -> Bool {
        guard let typed = normalizedInput(raw) else { return false }
        var target = range.map(snapped) ?? marked ?? selection
        var old = snapshot
        guard let insert = LoomTextFilter.admitted(typed, by: allow) else {
            if let origin, range == nil || target == marked { restore(origin) }
            return false
        }
        if let range, let kept = marked, !range.isEmpty || !insert.isEmpty, target.upperBound <= kept.lowerBound || target.lowerBound >= kept.upperBound {
            let made = fitted(insert, target)
            if !target.isEmpty || !made.isEmpty { compositionSource = nil }
            splice(target, made)
            let shift = made.utf16.count - target.count
            func moved(_ offset: Int) -> Int { offset >= target.upperBound ? offset + shift : min(offset, target.lowerBound) }
            if target.upperBound <= kept.lowerBound { marked = kept.lowerBound + shift..<kept.upperBound + shift }
            anchor = snapped(moved(anchor))
            caret = snapped(moved(caret))
            return true
        }
        if let kept = marked, target != kept {
            target = snapped(unmark(moving: target))
            old = snapshot
        }
        let made = fitted(insert, target)
        guard marked != nil || !made.isEmpty || insert.isEmpty else { return true }
        let far = made.isEmpty && range != nil && !target.contains(caret)
        let shift = caret >= target.upperBound ? target.count : 0
        splice(target, made)
        caret = snapped(far ? caret - shift : target.lowerBound + made.utf16.count)
        anchor = caret
        if marked != nil { finish() } else { record(old, as: kind, over: target) }
        return true
    }

    @discardableResult
    public mutating func drop(_ text: String, at offset: Int, moving source: Range<Int>? = nil) -> Bool {
        guard marked == nil else { return false }
        var made = self, place = character(at: offset)
        if groupStart == nil { made.beginUndoGroup() }
        if let source = source.map(snapped) {
            made.replace(source, with: "")
            if place >= source.upperBound { place -= source.count }
        }
        let rest = made.length
        made.replace(place..<place, with: made.pasted(text))
        let added = made.length - rest
        guard added > 0, source == nil || made.length == length else { return false }
        made.select(place..<place + added)
        if groupStart == nil { made.endUndoGroup() }
        self = made
        return true
    }

    public mutating func mark(_ range: Range<Int>? = nil, with raw: String, selected: Range<Int>? = nil) {
        guard let insert = normalizedInput(raw) else { return }
        guard marked != nil || !insert.isEmpty else { return }
        let target = range.map(snapped) ?? marked ?? selection
        if origin == nil {
            origin = snapshot
            compositionSource = target
        } else if target != marked {
            compositionSource = nil
        }
        splice(target, insert)
        let start = target.lowerBound, end = start + insert.utf16.count
        marked = start..<end
        if let selected {
            let from = snapped(min(end, start + max(0, selected.lowerBound)))
            anchor = max(start, from)
            caret = max(anchor, snapped(min(end, start + max(0, selected.upperBound))))
        } else {
            anchor = end
            caret = end
        }
        if insert.isEmpty { finish() }
    }

    public mutating func compose(_ range: Range<Int>) {
        let next = snapped(range)
        guard !next.isEmpty else { return unmark() }
        let keepsDraft = marked?.clamped(to: next) == marked
        guard let range = keepsDraft ? next : settle(moving: next, composing: true) else { return }
        if origin == nil {
            origin = snapshot
            compositionSource = range
        } else if keepsDraft, let draft = marked, let source = compositionSource {
            let before = draft.lowerBound - range.lowerBound
            let after = range.upperBound - draft.upperBound
            compositionSource = (source.lowerBound - before)..<(source.upperBound + after)
        } else {
            compositionSource = nil
        }
        marked = range
        if marked?.isEmpty == true { finish() }
    }

    private mutating func settle(moving range: Range<Int>, composing: Bool) -> Range<Int>? {
        guard let draft = marked, let origin, limit > 0 || !allow.isEmpty else { return range }
        let raw = self[draft]
        let checks = !allow.isEmpty && !Self.same(origin.text, text)
        guard let admitted = LoomTextFilter.admitted(raw, by: checks ? allow : "") else {
            defer { restore(origin) }
            guard composing else { return nil }
            return compositionSource.flatMap { restoredRegion(range, outside: draft, replacing: $0, in: origin.text) }
        }
        let made = fitted(admitted, draft)
        guard made.utf16.count != draft.count || (checks && !Self.same(raw, made)) else { return range }
        func moved(_ offset: Int) -> Int {
            if offset <= draft.lowerBound { return offset }
            if offset >= draft.upperBound { return offset - draft.count + made.utf16.count }
            let units = offset - draft.lowerBound
            if raw.utf16.count == admitted.utf16.count { return draft.lowerBound + min(units, made.utf16.count) }
            let prefix = raw.utf16.prefix(units)
            return draft.lowerBound + made.prefix(String(decoding: prefix, as: UTF16.self).count).utf16.count
        }
        splice(draft, made)
        anchor = moved(anchor)
        caret = moved(caret)
        return moved(range.lowerBound)..<moved(range.upperBound)
    }

    private func restoredRegion(_ range: Range<Int>, outside draft: Range<Int>, replacing source: Range<Int>, in previousText: String) -> Range<Int>? {
        guard source.lowerBound == draft.lowerBound else { return nil }
        guard range.upperBound <= draft.lowerBound || range.lowerBound >= draft.upperBound else { return nil }
        let shift = range.upperBound <= draft.lowerBound ? 0 : source.count - draft.count
        let start = range.lowerBound + shift, end = range.upperBound + shift
        guard String.Index(utf16Offset: start, in: previousText).samePosition(in: previousText) != nil,
              String.Index(utf16Offset: end, in: previousText).samePosition(in: previousText) != nil else { return nil }
        return start..<end
    }

    public mutating func unmark() { _ = unmark(moving: selection) }

    mutating func unmark(moving range: Range<Int>) -> Range<Int> {
        guard marked != nil else { return range }
        let moved = settle(moving: range, composing: false)
        finish()
        return moved ?? selection
    }

    public mutating func cancel() {
        guard marked != nil else { return }
        mark(with: "")
    }

    public mutating func delete(_ ranges: [Range<Int>]) {
        let old = snapshot
        var merged: [Range<Int>] = []
        for range in ranges.map(snapped).sorted(by: { $0.lowerBound < $1.lowerBound }) where !range.isEmpty {
            if let last = merged.last, range.lowerBound <= last.upperBound {
                merged[merged.count - 1] = last.lowerBound..<max(last.upperBound, range.upperBound)
            } else {
                merged.append(range)
            }
        }
        if let marked, merged.contains(where: { $0.lowerBound < marked.lowerBound || $0.upperBound > marked.upperBound }) {
            compositionSource = nil
        }
        for range in merged.reversed() { erase(range) }
        if origin == nil { record(old) } else if marked?.isEmpty != false { finish() }
    }

    private mutating func erase(_ range: Range<Int>) {
        splice(range, "")
        anchor = snapped(Self.moved(anchor, erasing: range))
        caret = snapped(Self.moved(caret, erasing: range))
        marked = marked.map { Self.moved($0, erasing: range) }
    }

    private static func moved(_ offset: Int, erasing range: Range<Int>) -> Int {
        offset >= range.upperBound ? offset - range.count : min(offset, range.lowerBound)
    }

    private static func moved(_ span: Range<Int>, erasing range: Range<Int>) -> Range<Int> {
        moved(span.lowerBound, erasing: range)..<moved(span.upperBound, erasing: range)
    }

    public var revertible: Bool { origin != nil || !undo.isEmpty || pendingUndo != nil }

    public var canRedo: Bool { origin == nil && !future.isEmpty && pendingUndo == nil }

    public mutating func revert() {
        if let origin {
            restore(origin)
            return
        }
        let old: Snapshot
        if let pendingUndo {
            old = pendingUndo
            future.removeAll(keepingCapacity: true)
            if undo.count == Self.undoLimit { undo.removeFirst() }
        } else if let last = undo.popLast() {
            old = last
        } else {
            return
        }
        future.append(snapshot)
        restore(old)
        if groupStart != nil { groupStart = old }
    }

    public mutating func redo() {
        guard canRedo, let next = future.popLast() else { return }
        appendUndo(snapshot)
        restore(next)
        if groupStart != nil { groupStart = next }
    }

    private mutating func restore(_ old: Snapshot) {
        run = nil
        text = old.text
        anchor = old.anchor
        caret = old.caret
        marked = nil
        origin = nil
        compositionSource = nil
    }
}

public struct LoomFieldTextRuns: Equatable, Sendable {
    public struct Run: Equatable, Sendable {
        public let line: Int
        public let joinsPrevious: Bool
        public fileprivate(set) var isBackwards: Bool
        public fileprivate(set) var bytes: Range<Int>
        public fileprivate(set) var characters: [UInt8] = []
        public fileprivate(set) var words: [UInt8] = []
        public fileprivate(set) var endsWithBreak = false
        fileprivate let offset: Int
        fileprivate var units: [UInt8] = []

        fileprivate func offset(before character: Int) -> Int { units.prefix(max(0, character)).reduce(offset) { $0 + Int($1) } }

        fileprivate func holds(_ caret: Int) -> Bool {
            let end = offset(before: units.count)
            return offset <= caret && (caret < end || caret == end && !endsWithBreak)
        }
    }

    public struct Position: Equatable, Sendable {
        public let run: Int
        public let character: Int

        public init(run: Int, character: Int) {
            self.run = run
            self.character = character
        }
    }

    public static let longestRun = Int(UInt8.max)

    public let runs: [Run]

    public init(_ text: String, lineStarts: [Int], isBackwards: (_ line: Int, _ bytes: Range<Int>) -> Bool = { _, _ in false }) {
        let starts = lineStarts.map(Int64.init)
        var text = text
        let answer = withoutActuallyEscaping(isBackwards) { direction in
            var direction = direction
            return withUnsafeMutablePointer(to: &direction) { context in
                text.withUTF8 {
                    loom_field_text_runs($0.baseAddress, $0.count, starts, starts.count, context) {
                        context, line, start, end in
                        context.assumingMemoryBound(to: Direction.self).pointee(line, start..<end)
                    }
                }
            }
        }
        runs = (try? answer.bytes()).flatMap(Self.decode) ?? [
            Run(line: 0, joinsPrevious: false, isBackwards: false, bytes: 0..<0, offset: 0)
        ]
    }

    private typealias Direction = (Int, Range<Int>) -> Bool

    private static func decode(_ data: [UInt8]) -> [Run]? {
        var runs: [Run] = []
        var cursor = 0
        while cursor < data.count {
            guard data.count - cursor >= 28 else { return nil }
            let header = data.withUnsafeBytes { bytes in
                (0..<7).map { Int(UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: cursor + 4 * $0, as: UInt32.self))) }
            }
            cursor += 28
            let characters = header[5], words = header[6]
            guard header[2] >= header[1], characters <= longestRun, words <= characters,
                  2 * characters + words <= data.count - cursor else { return nil }
            let charactersEnd = cursor + characters
            let unitsEnd = charactersEnd + characters
            let wordsEnd = unitsEnd + words
            let flags = header[4]
            runs.append(Run(
                line: header[0], joinsPrevious: flags & 1 != 0, isBackwards: flags & 2 != 0,
                bytes: header[1]..<header[2], characters: Array(data[cursor..<charactersEnd]),
                words: Array(data[unitsEnd..<wordsEnd]), endsWithBreak: flags & 4 != 0,
                offset: header[3], units: Array(data[charactersEnd..<unitsEnd])
            ))
            cursor = wordsEnd
        }
        return runs.isEmpty ? nil : runs
    }

    public func position(of offset: Int, line: Int? = nil) -> Position {
        let index = runs.lastIndex { $0.line == line && $0.holds(offset) } ?? runs.lastIndex { $0.offset <= offset } ?? 0
        var end = runs[index].offset
        let character = runs[index].units.prefix { unit in
            end += Int(unit)
            return end <= offset
        }.count
        return Position(run: index, character: character)
    }

    public func offsets(in run: Int) -> [Int] {
        guard runs.indices.contains(run) else { return [] }
        return runs[run].units.reduce(into: [runs[run].offset]) { $0.append($0[$0.count - 1] + Int($1)) }
    }

    public func offset(of position: Position) -> (offset: Int, line: Int)? {
        guard runs.indices.contains(position.run) else { return nil }
        let run = runs[position.run]
        return (run.offset(before: position.character), run.line)
    }
}
