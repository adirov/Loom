import CLoomHost
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class TypingRecordingTests: DesktopTextTestCase {
    func testTypingInAFieldFollowsTheRecordings() throws {
        for part in ["", "-emoji", "-accents", "-words", "-lines", "-undo", "-paste", "-return", "-right-to-left", "-composition", "-limits", "-search", "-secret", "-focus", "-page", "-rows", "-list"] { try replay("typing" + part) }
    }

    #if os(Windows)
    func testTheKeysOfWindowsFollowTheRecording() throws { try replay("typing-keys-windows") }
    #elseif os(Linux)
    func testTheKeysOfLinuxFollowTheRecording() throws { try replay("typing-keys-linux") }
    #endif

    func testDraggedTextFollowsTheRecording() throws { try replay("typing-drag", drags: true) }

    private var screen: Screen!
    private var happened: [String] = []
    private var drags = false
    private var isAtEdge = false

    override func tearDown() {
        screen = nil
        super.tearDown()
    }

    private func replay(_ name: String, drags: Bool = false) throws {
        let current = RenderWindows.current, window = TestRenderWindow()
        self.drags = drags
        if drags { RenderWindows.current = window }
        defer { RenderWindows.current = current }
        try EventRecording.replay(name) { event in
            (happened, window.offers) = ([], [])
            if drags, event.kind != "open" { screen.frame(screen.size, scale: 1, time: event.at) }
            try perform(event)
            for _ in 0..<2 { screen.frame(screen.size, scale: 1, time: event.at) }
            happened += window.offers.map { "offer " + EventRecording.quoted($0) }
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

    private func modifiers(_ event: RecordedEvent) -> UInt32 {
        let bits: [String: UInt32] = ["shift": 1, "ctrl": 18, "alt": 4]
        return event.texts("modifiers").reduce(0) { $0 | (bits[$1] ?? 0) }
    }

    private func point(_ event: RecordedEvent) throws -> CGPoint {
        guard let id = event.text("id") else { return CGPoint(x: event.number("x") ?? 0, y: event.number("y") ?? 0) }
        let element = try element(screen, id)
        let field = [screen.painter.textDrag?.target?.field, screen.painter.field].compactMap { $0 }.first { $0.element === element }
        let layout = FieldLayout(element, screen.type, field: field, texts: screen.painter.texts), area = layout.area
        func local() -> CGPoint {
            let inside = CGFloat(event.number("inside") ?? 0)
            switch event.text("edge") {
            case "left": return CGPoint(x: area.minX + inside, y: area.midY)
            case "right": return CGPoint(x: area.maxX - inside, y: area.midY)
            case "top": return CGPoint(x: area.midX, y: area.minY + inside)
            case "bottom": return CGPoint(x: area.midX, y: area.maxY - inside)
            default:
                let caret = layout.caret(Int(event.number("offset") ?? 0))
                return CGPoint(x: caret.minX + CGFloat(event.number("dx") ?? 0), y: caret.midY)
            }
        }
        return screen.window(element).apply(local())
    }

    private func perform(_ event: RecordedEvent) throws {
        let text = event.text("text") ?? ""
        if event.kind != "wait" { isAtEdge = event.text("edge") != nil }
        func range(_ units: [Double]) -> Range<Int>? { units.count == 2 ? Int(units[0])..<Int(units[1]) : nil }
        switch event.kind {
        case "open":
            screen = try open(event.texts("loom").joined(separator: "\n"), size: CGSize(width: event.number("width") ?? 0, height: event.number("height") ?? 0), held: drags)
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
            screen.key(try XCTUnwrap(event.text("key")), modifiers: modifiers(event))
        case "down": screen.down(try point(event), button: 0, clicks: 1, modifiers: modifiers(event))
        case "move": screen.move(try point(event), held: true, modifiers: modifiers(event))
        case "up": screen.up(try point(event), button: 0, clicks: 1, modifiers: modifiers(event))
        case "wheel": screen.scroll(try point(event), dx: 0, dy: event.number("dy") ?? 0, precise: true)
        case "cancel": XCTAssertTrue(screen.takes("escape", modifiers: 0))
        case "wait": break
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
        if drags { values += drag() }
        for node in screen.accessNodes() where !node.element.style.id.isEmpty {
            let isField = node.role == .field || node.role == .area || node.role == .search
            values.append(("reads." + node.element.style.id, EventRecording.quoted(isField ? node.value : node.label)))
        }
        return values
    }

    private func drag() -> [(key: String, value: String)] {
        guard let drag = screen.painter.textDrag else { return [] }
        guard drag.isActive else { return [("drag", "held")] }
        let cursors = [UInt32(LOOM_CURSOR_ARROW): "arrow", UInt32(LOOM_CURSOR_DRAG_COPY): "copy", UInt32(LOOM_CURSOR_NOT_ALLOWED): "no"]
        var values = [("drag", EventRecording.quoted(drag.label)), ("drag.cursor", cursors[drag.cursor] ?? "\(drag.cursor)")]
        guard let target = drag.target, let id = target.field.element?.style.id else { return values }
        values.append(("drag.over", isAtEdge ? id : "\(id) \(target.spot.offset)"))
        let moved = target.field.scroll + target.field.shift
        if moved != 0 { values.append(("drag.scroll", EventRecording.number(moved))) }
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
