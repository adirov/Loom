@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class PageCompositionTests: XCTestCase {
    func testAnInputMethodSeesTheFieldOfAPage() throws {
        let document = try LoomCompiler.compile("""
        state note = ""
        state draft = ""
        VStack(spacing: 10) {
            TextField("Note", text: $note).fillWidth().id("note")
            TextField("Draft", text: $draft).lineLimit(4).fillWidth().id("draft")
        }
        """)
        let size = CGSize(width: 300, height: 160), window = TestRenderWindow()
        let screen = try Screen(document: document, title: "", size: size, state: [:])
        window.screen = screen
        func text(_ name: String) -> String? { screen.runtime.value(of: name)?.text }
        func click(_ id: String) throws {
            let field = try XCTUnwrap(find(screen, id))
            screen.click(screen.window(field).apply(CGPoint(x: field.frame.width / 2, y: 8)))
        }
        func compose(_ text: String, _ selected: Range<Int>, over range: Range<Int>? = nil) throws {
            screen.edit(1, session: try XCTUnwrap(window.field).session, range: range, text: text, selected: selected)
        }
        func check(_ expected: String, _ marked: Range<UInt32>?, caret: UInt32, in id: String, line: UInt = #line) throws {
            #if os(Linux) || os(Windows)
            screen.wakeHostedPage()
            #endif
            let field = try XCTUnwrap(find(screen, id)), shown = try XCTUnwrap(window.field)
            let place = screen.window(field).bounds(FieldLayout(field, screen.type, field: nil, texts: screen.painter.texts).caret(Int(caret)))
            XCTAssertEqual(shown.text, expected, line: line)
            XCTAssertEqual(text(id), expected, line: line)
            XCTAssertEqual(shown.marked, marked, line: line)
            XCTAssertEqual([shown.anchor, shown.caret], [caret, caret], line: line)
            XCTAssertEqual(screen.isComposingText, marked != nil, line: line)
            for (a, b) in [(shown.frame.minX, place.minX), (shown.frame.minY, place.minY), (shown.frame.height, place.height)] {
                XCTAssertEqual(a, b, accuracy: 1, line: line)
            }
            XCTAssertEqual(screen.index(shown.session, CGPoint(x: shown.frame.minX, y: shown.frame.midY)), Int(caret), line: line)
        }
        var old: UInt32 = 0
        let steps: [() throws -> Void] = [
            { screen.click(CGPoint(x: 150, y: 80)) },
            { try click("note") },
            {
                screen.edit(0, session: 0, range: nil, text: "ab", selected: nil)
                screen.key("left", modifiers: 0)
                try compose("にほん", 1..<1)
            },
            {
                try check("aにほんb", 1..<4, caret: 2, in: "note")
                try compose("日", 1..<1, over: 1..<3)
            },
            {
                try check("a日んb", 1..<2, caret: 2, in: "note")
                screen.key("left", modifiers: 0) { XCTFail("the window heard a key of the composition"); return true }
                screen.edit(3, session: try XCTUnwrap(window.field).session, range: 3..<3, text: "", selected: nil)
                try compose("か", 1..<1)
            },
            {
                try check("a日んかb", 3..<4, caret: 4, in: "note")
                old = try XCTUnwrap(window.field).session
                try click("draft")
            },
            {
                XCTAssertNotEqual(window.field?.session, old)
                screen.edit(0, session: old, range: nil, text: "late", selected: nil)
                screen.edit(0, session: 0, range: nil, text: "one\ntwo", selected: nil)
            },
            {
                try check("one\ntwo", nil, caret: 7, in: "draft")
                screen.key("escape", modifiers: 0)
            },
            {
                XCTAssertEqual(window.field?.session, 0)
                XCTAssertEqual(text("note"), "a日んかb")
            },
        ]
        _ = try captureData(size, frame: { scale in window.perform { screen.frame(size, scale: scale, time: 0) } }, step: { step in
            #if os(Linux) || os(Windows)
            if step > 0 { XCTAssertEqual(screen.drawsRustPage, RustHostedPage.isOn && Screen.rustKeys) }
            #endif
            do { try window.perform(steps[step]) } catch { XCTFail("step \(step): \(error)") }
            return step + 1 < steps.count
        })
    }
}
