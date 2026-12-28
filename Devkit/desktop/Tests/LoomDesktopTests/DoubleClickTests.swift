@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class DoubleClickTests: XCTestCase {
    private func selectBothHalves(of offsets: [Int], in screen: Screen) {
        guard let field = find(screen, "note") else { return XCTFail("Missing field") }
        let layout = FieldLayout(field, screen.type, field: nil, texts: screen.painter.texts)
        for offset in offsets {
            let start = layout.caret(offset), end = layout.caret(offset + 1)
            for part in [0.25, 0.75] {
                let point = CGPoint(x: start.minX + (end.minX - start.minX) * part, y: start.midY)
                screen.click(screen.window(field).apply(point), clicks: 2)
                screen.key("c", modifiers: 16)
            }
        }
    }

    func testBothHalvesOfALetterSelectItsWord() throws {
        let document = try LoomCompiler.compile("""
        state note = "one two, three"
        VStack { TextField("Note", text: $note).fillWidth().id("note") }
        """)
        let size = CGSize(width: 300, height: 100), copy = Screen.copy
        let screen = try Screen(document: document, title: "", size: size, state: [:])
        var copied: [String] = []
        Screen.copy = { copied.append($0); return true }
        defer { Screen.copy = copy }
        _ = try captureData(size, frame: { screen.frame(size, scale: $0, time: 0) }, step: { step in
            if step == 0 {
                screen.click(CGPoint(x: 100, y: 50))
                return true
            }
            #if os(Linux) || os(Windows)
            XCTAssertEqual(screen.drawsRustPage, RustHostedPage.isOn && Screen.rustKeys)
            #endif
            self.selectBothHalves(of: [0, 2, 3, 4, 6, 9], in: screen)
            return false
        })
        XCTAssertEqual(copied, ["one", "one", "one", "one", " ", " ", "two", "two", "two", "two", "three", "three"])
    }
}
