#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomTools
import LoomUI
import XCTest

final class CodeEditorChangeTests: XCTestCase {
    private struct Dice: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
    }

    private static let loom = """
    import ui
    state total = 1
    state name = "a"

    component Card(title, note) {
        VStack(spacing: 5%) {
            Text("\\(title) of \\(total + 1)").color("#FF8800").padding(4.5)
            ui.card(total, $name).padding(true) // total and name
            /* note
               over lines */
            Text("漢字 \\"quoted\\" 👩‍👩‍👧 e\u{301}").font(.body)
        }
    }
    let שלום = [total, 1_000, .left]

    """
    private static let json = "{\n  \"key\": \"a\\\"b\", \"n\": -1.5e+3,\n  \"漢\": [true, null, \"👩‍👩‍👧\"]\n}\n"
    private static let loomParts = ["a", "total", "name", " ", "\t", "\"", "\"\"\"", "/*", "*/", "//", "\\", "\\(", "(", ")", "{", "}", ".", "$", "5%", "#", "\n", "\r\n", "\r", "state ", "state\n", "state a", "ui.", ";",
                                    "漢", "👩‍👩‍👧", "\u{301}", "e\u{301}", "שלום", "السلام", "1.5", "\u{2028}", "\n\nstate total\n\n", "Text(\"x\")\nstate b = 2\n// c\n"]
    private static let jsonParts = ["a", "\"", "\\", ":", ",", "1", "-", "true", "null", "\n", "\\\n", "\r\n", " ", "漢", "👩‍👩‍👧", "\u{301}", "שלום", "{\"a\": 1,\n\"b\": [2]}\n"]

    private var hasFailed: Bool { testRun?.totalFailureCount ?? 0 > 0 }

    private func change(_ code: inout CodeBuffer, _ parts: [String], _ dice: inout Dice) {
        let at = Int.random(in: 0...code.length, using: &dice), length = Bool.random(using: &dice) ? 0 : Int.random(in: 0...min(Int.random(in: 0..<20, using: &dice) == 0 ? 700 : 12, code.length - at), using: &dice)
        switch Int.random(in: 0..<16, using: &dice) {
        case 0: code.undo()
        case 1: code.redo()
        case 2, 3:
            code.select(NSRange(location: at, length: 0))
            code.newline()
        case 4, 5:
            code.select(NSRange(location: at, length: length))
            code.delete(Bool.random(using: &dice) ? .left : .right)
        case 6:
            code.select(NSRange(location: at, length: length))
            code.toggleComment()
        case 7, 8, 9:
            code.select(NSRange(location: at, length: 0))
            for _ in 0..<3 { code.type(parts.randomElement(using: &dice)!) }
        default: code.insert(parts.randomElement(using: &dice)!, replacing: NSRange(location: at, length: length))
        }
    }

    private func checkChanges(_ source: String, _ syntax: CodeTyping.Syntax, _ parts: [String], seed: UInt64, count: Int) {
        var dice = Dice(state: seed), code = CodeBuffer(String(repeating: source, count: 6), syntax: syntax)
        var tokens = CodeTokenPages(code.text, syntax: syntax, libraries: ["ui"]), layout = CodeLayout(code, width: 300, advance: 7.5)
        for step in 0..<count {
            let before = code.text
            change(&code, parts, &dice)
            if code.length > 9000 { code.insert("", replacing: NSRange(location: 2000, length: 6000)) }
            if code.length < 1500 { code.insert(String(repeating: source, count: 2000 / source.utf16.count), replacing: NSRange(location: code.length / 2, length: 0)) }
            if let change = code.takeChange() {
                tokens.replace(NSRange(location: change.location, length: change.removed), with: change.inserted, in: code.text)
                layout.replace(change, in: code)
            } else {
                XCTAssertTrue(before.utf16.elementsEqual(code.text.utf16))
            }
            var lines = LineOffsetIndex()
            lines.rebuild(code.text)
            XCTAssertEqual(code.lines.starts, lines.starts)
            XCTAssertEqual(code.length, lines.totalLength)
            let whole = CodeLayout(code, width: 300, advance: 7.5)
            XCTAssertEqual(layout.rows, whole.rows)
            XCTAssertEqual(layout.string(0..<code.length).utf16.count, code.length)
            for line in [1, lines.lineCount / 2 + 1, lines.lineCount] { XCTAssertEqual(layout.caret(at: lines.offset(forLine: line), line: line), whole.caret(at: lines.offset(forLine: line), line: line)) }
            XCTAssertEqual(tokens.tokens(), LoomCodeToken.classify(code.text, syntax: syntax, libraries: ["ui"]))
            if hasFailed { return XCTFail("seed \(seed), step \(step)") }
        }
    }

    func testChangesColourAndPlaceLoomLikeAWholePass() {
        for seed in 1...6 { checkChanges(Self.loom, .loom, Self.loomParts, seed: UInt64(seed), count: 250) }
    }

    func testChangesColourAndPlaceJSONLikeAWholePass() {
        for seed in 1...3 { checkChanges(Self.json, .json, Self.jsonParts, seed: UInt64(seed), count: 400) }
    }

    func testChangesKeepTheMatchesOfAWholeSearch() {
        for (seed, query) in ["total", "T", "e", "\"", "漢", "\n", "5%"].enumerated() {
            var dice = Dice(state: UInt64(seed)), code = CodeBuffer(String(repeating: Self.loom, count: 4)), matches = CodeMatches(query, in: code)
            for step in 0..<150 {
                change(&code, Self.loomParts, &dice)
                if let change = code.takeChange() { matches.replace(change, in: code) }
                XCTAssertEqual(matches.ranges, CodeMatches(query, in: code).ranges)
                if hasFailed { return XCTFail("\(query), step \(step)") }
            }
        }
        var code = CodeBuffer(String(repeating: "a", count: 5002)), matches = CodeMatches("a", in: code)
        XCTAssertEqual(matches.ranges.count, 5000)
        code.insert("", replacing: NSRange(location: 0, length: 3))
        if let change = code.takeChange() { matches.replace(change, in: code) }
        XCTAssertEqual(matches.ranges.count, 4999)
        for (range, text) in [(NSRange(location: 0, length: 0), "aaa"), (NSRange(location: 3, length: 1), ""), (NSRange(location: 9, length: 7), "b")] {
            code.insert(text, replacing: range)
            if let change = code.takeChange() { matches.replace(change, in: code) }
            XCTAssertEqual(matches.ranges, CodeMatches("a", in: code).ranges)
        }
    }

    func testAWholePassFollowsTheTokensOfTheLanguage() {
        var dice = Dice(state: 7), code = CodeBuffer(String(repeating: Self.loom, count: 4))
        for _ in 0..<300 {
            change(&code, Self.loomParts, &dice)
            let expected = LoomSyntax.tokens(code.text).filter { $0.kind != .identifier }.map(\.range)
            let names = Set(LoomSyntax.tokens(code.text).filter { $0.kind == .identifier }.map(\.range))
            XCTAssertEqual(LoomCodeToken.classify(code.text, syntax: .loom, libraries: []).map(\.range).filter { !names.contains($0) }, expected)
        }
    }

    func testOnlyTheChangedLinesAreColouredAgain() {
        let source = String(repeating: Self.loom, count: 40) as NSString
        var tokens = CodeTokenPages(source as String, syntax: .loom, libraries: [])
        let at = source.range(of: "Card", options: [], range: NSRange(location: source.length / 2, length: 2000)).location
        var change = tokens.replace(NSRange(location: at, length: 0), with: 1, in: source.replacingCharacters(in: NSRange(location: at, length: 0), with: "x"))
        XCTAssertLessThan(change.range.length, 4 * CodeTokenPages.pageLength)
        XCTAssertTrue(NSLocationInRange(at, change.range))
        change = tokens.replace(NSRange(location: at, length: 1), with: 2, in: source.replacingCharacters(in: NSRange(location: at, length: 0), with: "/*"))
        XCTAssertLessThan(change.range.length, 4 * CodeTokenPages.pageLength)
    }

    func testANewStateColoursItsNameEverywhere() {
        let filler = String(repeating: "Text(\"line of code\").padding(4)\n", count: 40), source = "state tota\n" + filler + "Text(total)"
        var tokens = CodeTokenPages(source, syntax: .loom, libraries: [])
        XCTAssertFalse(tokens.tokens().contains { $0.kind == .state && $0.range.location > 20 })
        tokens.replace(NSRange(location: 10, length: 0), with: 1, in: "state total\n" + filler + "Text(total)")
        XCTAssertEqual(tokens.tokens().last { $0.kind == .state }?.range.location, 12 + filler.utf16.count + 5)
        tokens.replace(NSRange(location: 10, length: 1), with: 0, in: source)
        XCTAssertFalse(tokens.tokens().contains { $0.kind == .state && $0.range.location > 20 })
    }

    func testAnEditedEditorShowsWhatAFreshOneShows() {
        let windows = (0..<2).map { _ in LoomViewWindow(size: CGSize(width: 420, height: 300)) }
        let editors = windows.map { window -> LoomCodeEditorView in
            let editor = LoomCodeEditorView(frame: CGRect(x: 0, y: 0, width: 420, height: 300))
            window.root.addSubview(editor)
            return editor
        }
        func send(_ editor: LoomCodeEditorView, _ record: Value) { editor.view.onEmit?("edit", [record]) }
        let edited = editors[0], fresh = editors[1], names = ["rows", "numbers", "fills", "boxes", "swatches", "contentHeight", "text", "selection", "caret"]
        for editor in editors { send(editor, LoomKeyEntry.focus(true)) }
        edited.setText(String(repeating: Self.loom, count: 5), language: .loom)
        var dice = Dice(state: 3)
        for step in 0..<120 {
            let count = edited.text.count, at = Int.random(in: 0...count, using: &dice)
            send(edited, LoomKeyEntry.select(at..<min(count, at + (Int.random(in: 0..<3, using: &dice) == 0 ? Int.random(in: 0..<60, using: &dice) : 0))))
            switch Int.random(in: 0..<8, using: &dice) {
            case 0: edited.view.handle("fieldKey", ["return", "code", .bool(false), []])
            case 1: send(edited, LoomKeyEntry.command("deleteBackward"))
            case 2: send(edited, LoomKeyEntry.text("paste", Self.loomParts.randomElement(using: &dice)! + "\n" + Self.loomParts.randomElement(using: &dice)!))
            default: for _ in 0..<2 { send(edited, LoomKeyEntry.text("insert", Self.loomParts.randomElement(using: &dice)!)) }
            }
            fresh.setText("", language: .plain)
            fresh.setText(edited.text, language: .loom)
            let selection = edited.buffer.selection
            let range = LoomKeyEntry(text: edited.text).characterRange(selection)
            send(fresh, LoomKeyEntry.select(range))
            edited.view.scroll(id: "scroll", toOffset: 0, animated: false)
            fresh.view.scroll(id: "scroll", toOffset: 0, animated: false)
            for editor in editors { send(editor, LoomKeyEntry.focus(true)) }
            XCTAssertEqual(fresh.buffer.selection, selection)
            for name in names { XCTAssertEqual(edited.view.runtime.value(of: name), fresh.view.runtime.value(of: name), "\(name), step \(step)") }
            if hasFailed { return }
        }
    }
}
#endif
