@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class TypingRecordingTests: DesktopTextTestCase {
    func testTypingInAFieldFollowsTheRecordings() throws {
        for part in ["", "-emoji", "-accents", "-words", "-lines", "-undo", "-paste", "-return", "-right-to-left", "-composition", "-limits", "-search", "-secret", "-focus", "-page"] { try replay("typing" + part) }
    }

    #if os(Windows)
    func testTheKeysOfWindowsFollowTheRecording() throws { try replay("typing-keys-windows") }
    #elseif os(Linux)
    func testTheKeysOfLinuxFollowTheRecording() throws { try replay("typing-keys-linux") }
    #endif

    private var screen: Screen!
    private var happened: [String] = []

    override func tearDown() {
        screen = nil
        super.tearDown()
    }

    private func replay(_ name: String) throws {
        try EventRecording.replay(name) { event in
            happened = []
            try perform(event)
            for _ in 0..<2 { screen.frame(screen.size, scale: 1, time: event.at) }
            return RecordedState(happened: happened, values: state(), measured: lines())
        }
    }

    private func shown(_ value: Value) -> String {
        if case let .string(text) = value { return EventRecording.quoted(text) }
        return value.text
    }

    private func edit(_ kind: UInt32, _ text: String = "", range: Range<Int>? = nil, selected: Range<Int>? = nil) {
        screen.edit(kind, session: screen.painter.field?.session ?? 0, range: range, text: text, selected: selected)
    }

    private func perform(_ event: RecordedEvent) throws {
        let text = event.text("text") ?? ""
        func range(_ units: [Double]) -> Range<Int>? { units.count == 2 ? Int(units[0])..<Int(units[1]) : nil }
        switch event.kind {
        case "open":
            screen = try open(event.texts("loom").joined(separator: "\n"), size: CGSize(width: event.number("width") ?? 0, height: event.number("height") ?? 0))
            screen.hear { [unowned self] name, arguments in happened.append(([name] + arguments.map(shown)).joined(separator: " ")) }
        case "set":
            let state = try XCTUnwrap(event.text("state")), value = event.text("to").map(Value.string) ?? .bool(event.value("to") as? Bool == true)
            screen.change(0) { $0.set(state, value) }
        case "focus": if let id = event.text("id") { XCTAssertTrue(screen.focus(on: id)) } else { screen.blurAll() }
        case "type": text.forEach { edit(0, String($0)) }
        case "insert": edit(0, text)
        case "paste": screen.paste(text)
        case "mark": edit(1, text, selected: range(event.numbers("selected")))
        case "unmark": edit(2)
        case "select": edit(3, range: range(["from", "to"].compactMap(event.number)))
        case "key":
            let bits: [String: UInt32] = ["shift": 1, "ctrl": 18, "alt": 4]
            screen.key(try XCTUnwrap(event.text("key")), modifiers: event.texts("modifiers").reduce(0) { $0 | (bits[$1] ?? 0) })
        default: XCTFail("an unknown kind of event: \(event.kind)")
        }
    }

    private func state() -> [(key: String, value: String)] {
        var values: [(key: String, value: String)] = []
        if let field = screen.painter.field, let element = field.element {
            let edit = field.edit
            values = [("focus", element.style.id), ("text", EventRecording.quoted(edit.text)), ("selection", "\(edit.anchor) \(edit.caret)")]
            if let marked = edit.marked { values.append(("marked", "\(marked.lowerBound) \(marked.upperBound)")) }
            values += [("undo", "\(edit.undoDepth)"), ("redo", "\(edit.canRedo)")]
            if let place = place() { values.append(("caret", place)) }
        }
        for node in screen.accessNodes() where !node.element.style.id.isEmpty {
            let isField = node.role == .field || node.role == .area || node.role == .search
            values.append(("reads." + node.element.style.id, EventRecording.quoted(isField ? node.value : node.label)))
        }
        return values
    }

    private struct Letter {
        let range: Range<Int>
        let left: Double
        let right: Double
        let isBackwards: Bool
    }

    private func layout() -> (FieldLayout, [[Letter]])? {
        guard let field = screen.painter.field, let element = field.element, !element.style.secure, !field.edit.text.isEmpty else { return nil }
        let layout = FieldLayout(element, screen.type, field: field, texts: screen.painter.texts), block = layout.block, text = field.edit.text
        guard block.lines > 1 || block.isTwoWay else { return nil }
        return (layout, (0..<block.lines).map { line in
            var letters: [Letter] = [], byte = block.start(line), at = text.utf8.index(text.startIndex, offsetBy: byte)
            while at < text.endIndex, byte + text[at].utf8.count <= block.end(line) {
                let glyph = block.glyph(line, byte), offset = at.utf16Offset(in: text)
                letters.append(Letter(range: offset..<offset + text[at].utf16.count, left: glyph.left, right: glyph.right, isBackwards: glyph.backwards))
                byte += text[at].utf8.count
                at = text.index(after: at)
            }
            return letters.sorted { $0.left < $1.left }
        })
    }

    private func lines() -> [(key: String, value: String)] {
        guard let (layout, lines) = layout() else { return [] }
        return lines.enumerated().map { line, letters in
            var runs: [(start: Int, end: Int)] = []
            for letter in letters {
                let (start, end) = letter.isBackwards ? (letter.range.upperBound, letter.range.lowerBound) : (letter.range.lowerBound, letter.range.upperBound)
                if let last = runs.last, last.end == start, (last.start < last.end) == (start < end) { runs[runs.count - 1].end = end } else { runs.append((start, end)) }
            }
            let empty = layout.edit.offset(byte: layout.block.start(line)), base = layout.isRightToLeft(at: empty) ? "rtl " : ""
            return ("line.\(line)", base + (runs.isEmpty ? "\(empty)>\(empty)" : runs.map { "\($0.start)\($0.start < $0.end ? ">" : "<")\($0.end)" }.joined(separator: " ")))
        }
    }

    private func place() -> String? {
        guard let (layout, lines) = layout() else { return nil }
        let caret = layout.caret(layout.edit.caret), block = layout.block
        let tops = block.baselines.map { abs(layout.top + $0 - block.ascent - Double(caret.minY)) }
        let line = tops.indices.min { tops[$0] < tops[$1] } ?? 0
        let x = Double(caret.minX) - layout.lead(line)
        return "\(line) \(lines[line].filter { ($0.left + $0.right) / 2 < x }.count)"
    }
}
