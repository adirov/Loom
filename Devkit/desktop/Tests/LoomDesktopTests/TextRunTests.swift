import LoomCore
import XCTest
@testable import LoomRenderer

final class TextRunTests: XCTestCase {
    func testARunHoldsTheLettersBetweenItsOffsets() throws {
        prepareDesktopText()
        let type = try Typesetter(palette: Palette(file: nil, name: "light"), images: Images(icons: nil, media: nil))
        var random = SystemRandomNumberGenerator()
        let letters = ["a", "Z", " ", "é", "ж", "中", "😀", "e\u{301}", "\r\n", "👩‍👧"]
        for round in 0..<400 {
            let known = letters.prefix(round.isMultiple(of: 4) ? 3 : letters.count)
            let text = (0..<Int.random(in: 1...120, using: &random)).map { _ in known.randomElement(using: &random)! }.joined()
            let units = Array(text.utf16)
            let runs = (0..<4).map { _ in
                let start = Int.random(in: 0...units.count, using: &random)
                return LoomRun(location: start, length: .random(in: 0...units.count - start, using: &random))
            }
            let spans = type.content(LoomRichText(string: text, runs: runs), FontSpec(), Ink(0, 0, 0), 0, kern: 0, link: nil, shown: 1).spans
            let expected = runs.map { String(decoding: units[$0.location..<$0.location + $0.length], as: UTF16.self) }
            XCTAssertEqual(spans.map { Array($0.text.utf8) }, expected.map { Array($0.utf8) }, text)
        }
    }
}
