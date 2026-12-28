@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class DoubleClickTests: XCTestCase {
    private func words(of note: String, _ options: String = "", at points: @escaping (FieldLayout) -> [CGPoint]) throws -> [String] {
        let document = try LoomCompiler.compile("""
        state note = "\(note)"
        VStack { TextField("Note", text: $note)\(options).id("note") }
        """)
        let size = CGSize(width: 300, height: 100), screen = try Screen(document: document, title: "", size: size, state: [:])
        var copied: [String] = []
        hold(Screen.copy, { copied.append($0); return true }) { Screen.copy = $0 }
        _ = try captureData(size, frame: { screen.frame(size, scale: $0, time: 0) }, step: { step in
            guard step > 0, let field = find(screen, "note") else {
                screen.click(CGPoint(x: 1, y: 1))
                return step == 0
            }
            #if os(Linux) || os(Windows)
            XCTAssertEqual(screen.drawsRustPage, RustHostedPage.isOn && Screen.rustKeys)
            #endif
            for point in points(FieldLayout(field, screen.type, field: nil, texts: screen.painter.texts)) {
                screen.click(screen.window(field).apply(point), clicks: 2)
                screen.key("c", modifiers: 16)
            }
            return false
        })
        return copied
    }

    func testAnyPartOfALetterSelectsItsWordInBothDirections() throws {
        for words in [["one", " ", "two", ",", " ", "three"], ["שלום", " ", "עולם"], ["שלום", " ", "abc", " ", "עולם"], ["one", " ", "שלום", " ", "two"]] {
            let letters = words.flatMap { word in word.map { _ in word } }
            let copied = try self.words(of: words.joined(), ".fillWidth()") { layout in
                letters.indices.flatMap { letter -> [CGPoint] in
                    let rect = layout.rects(letter..<letter + 1)[0]
                    return [0.1, 0.4, 0.6, 0.9].flatMap { part in [3, rect.midY, layout.area.maxY - 3].map { CGPoint(x: rect.minX + rect.width * part, y: $0) } }
                }
            }
            XCTAssertEqual(copied, letters.flatMap { Array(repeating: $0, count: 12) })
        }
    }

    func testTheRoomAfterAWrappedLineSelectsItsLastSpace() throws {
        let copied = try words(of: "hello wonderful world of things", ".lineLimit(4).frame(width: 170)") { layout in [0, 1].map { CGPoint(x: layout.area.maxX - 1, y: layout.rects(0..<1)[0].midY + layout.block.height * $0) } }
        XCTAssertEqual(copied, [" ", "things"])
    }
}
