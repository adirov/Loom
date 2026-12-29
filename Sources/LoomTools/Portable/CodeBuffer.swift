import CLoomBridge
import Foundation
import LoomBridge

struct CodeChange: Equatable {
    let location: Int
    let removed: Int
    let inserted: Int

    var bridged: LoomCodeChange { LoomCodeChange(location: location, removed: removed, inserted: inserted, present: true) }
}

struct CodeHandle {
    private var object: LoomBridgeObject?

    init(_ answer: LoomBridgeAnswer) { object = try? LoomBridgeObject(answer) }

    func use<R>(_ call: (UInt64) -> R) -> R { object?.use(call) ?? call(0) }

    mutating func change<R>(_ call: (UInt64) -> R) -> R {
        if object != nil, !isKnownUniquelyReferenced(&object) { self = CodeHandle(use(loom_code_copy)) }
        return use(call)
    }
}

extension Array {
    init(_ blank: Element, room: Int, _ fill: (inout [Element]) -> Int) {
        self.init(repeating: blank, count: room)
        removeLast(room - fill(&self))
    }
}

extension NSRange {
    init(_ span: LoomCodeSpan) { self.init(location: span.location, length: span.length) }
}

struct CodeLines {
    fileprivate let handle: CodeHandle
    let lineCount: Int

    var starts: [Int] { (0..<lineCount).map { offset(forLine: $0 + 1) } }

    func line(forOffset offset: Int) -> Int { handle.use { loom_code_buffer_line($0, offset) } }
    func offset(forLine line: Int) -> Int { handle.use { loom_code_buffer_line_start($0, line) } }
}

struct CodeBuffer {
    enum Move: Int {
        case left, right, wordLeft, wordRight, lineStart, lineEnd, start, end
    }

    private enum Action: UInt8 {
        case read, reset, select, moveHead, move, type, newline, insert, comment, snippet, library, delete, undo, redo, syntax
    }

    var syntax: CodeTyping.Syntax { didSet { act(.syntax, Int(syntax.rawValue)) } }
    private(set) var text: String
    private var handle: CodeHandle
    private var state = LoomCodeState()

    var length: Int { state.length }
    var head: Int { state.head }
    var canUndo: Bool { state.undo }
    var canRedo: Bool { state.redo }
    var selection: NSRange { NSRange(state.selection) }
    var selectedText: String { (text as NSString).substring(with: selection) }
    var lines: CodeLines { CodeLines(handle: handle, lineCount: state.lines) }
    var selectedCharacters: Range<Int> { Range(NSRange(handle.use(loom_code_buffer_characters))) ?? 0..<0 }

    init(_ text: String = "", syntax: CodeTyping.Syntax = .loom) {
        (self.text, self.syntax) = (text, syntax)
        handle = CodeHandle(loom_code_buffer_new(syntax.rawValue, text, text.utf8.count))
        act(.read)
    }

    private mutating func act(_ action: Action, _ first: Int = 0, _ second: Int = 0, extending: Bool = false, text: String = "") {
        state = handle.change { loom_code_buffer_act($0, action.rawValue, first, second, extending, text, text.utf8.count) }
    }

    private mutating func edit(_ action: Action, _ range: NSRange = NSRange(), _ inserted: String = "") {
        act(action, range.location, range.length, text: inserted)
        let change = state.change
        guard change.present, let added = try? handle.use({ loom_code_buffer_text($0, change.location, change.inserted) }).bytes() else { return }
        let start = text.utf16.index(text.startIndex, offsetBy: change.location), end = text.utf16.index(start, offsetBy: change.removed)
        text.replaceSubrange(start..<end, with: String(decoding: added, as: UTF8.self))
    }

    func use<R>(_ call: (UInt64) -> R) -> R { handle.use(call) }

    mutating func reset(_ text: String) {
        act(.reset, text: text)
        self.text = text
    }

    mutating func select(_ range: NSRange) { act(.select, range.location, range.length) }
    mutating func moveHead(to offset: Int, extending: Bool) { act(.moveHead, offset, extending: extending) }
    mutating func move(_ move: Move, extending: Bool) { act(.move, move.rawValue, extending: extending) }
    mutating func type(_ typed: String) { edit(.type, selection, typed) }
    mutating func newline() { edit(.newline) }
    mutating func indent() { insert(String(repeating: " ", count: CodeTyping.indentWidth)) }
    mutating func insert(_ text: String, replacing range: NSRange? = nil) { edit(.insert, range ?? selection, text) }
    mutating func toggleComment() { edit(.comment) }
    mutating func insertSnippet(_ snippet: String, replacing range: NSRange? = nil) { edit(.snippet, range ?? selection, snippet) }
    mutating func importLibrary(_ library: String) { edit(.library, selection, library) }
    mutating func delete(_ move: Move) { edit(.delete, NSRange(location: move.rawValue, length: 0)) }
    mutating func undo() { edit(.undo) }
    mutating func redo() { edit(.redo) }

    mutating func takeChange() -> CodeChange? {
        let change = handle.change(loom_code_buffer_change)
        return change.present ? CodeChange(location: change.location, removed: change.removed, inserted: change.inserted) : nil
    }

    func content(ofLineAt offset: Int) -> Range<Int> { Range(NSRange(handle.use { loom_code_buffer_content($0, offset) })) ?? 0..<0 }
    func unit(clicks: Int, at offset: Int) -> NSRange { NSRange(handle.use { loom_code_buffer_unit($0, max(0, clicks), offset) }) }

    func matchingBrackets(ignoring isIgnored: (Int) -> Bool) -> (Int, Int)? {
        CodeTyping.brackets(ignoring: isIgnored) { search, ignored in handle.use { loom_code_buffer_brackets($0, search, ignored) } }
    }
}
