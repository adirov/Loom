#if LOOM_PORTABLE
import Foundation
@testable import LoomCore
@testable import LoomUI
import XCTest

final class PortableGlyphMaskTests: XCTestCase {
    private final class InkShaper: LoomTextShaper {
        var ink: LoomTextMask? = LoomTextMask(x: -7, y: -20, width: 3, height: 2, bytes: [1, 2, 3, 4, 5, 6])
        var asked: [(text: String, font: LoomFont, scale: CGFloat, x: CGFloat)] = []

        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            (0..<text.utf16.count).map { LoomGlyphCluster(range: NSRange(location: $0, length: 1), advance: 12) }
        }

        func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask? {
            asked.append((text, font, scale, x))
            return ink
        }
    }

    private let shaper = InkShaper()

    override func setUp() {
        super.setUp()
        let previous = LoomTextShapers.current
        LoomTextShapers.current = shaper
        addTeardownBlock { LoomTextShapers.current = previous }
    }

    func testAMaskPadsTheInkAndPlacesItAroundTheMiddleOfTheText() throws {
        let mask = try XCTUnwrap(LoomGlyphMask.make("pad", font: .int(31), scale: 2))
        XCTAssertEqual([mask.width, mask.height], [8, 7])
        XCTAssertEqual(mask.rect, CGRect(x: -4.5, y: -11, width: 4, height: 3.5))
        XCTAssertEqual(mask.scale, 2)
        XCTAssertEqual(mask.text, "pad")
        var expected = [UInt8](repeating: 0, count: 56)
        expected.replaceSubrange(18..<21, with: [1, 2, 3])
        expected.replaceSubrange(26..<29, with: [4, 5, 6])
        XCTAssertEqual(mask.bytes, expected)
        XCTAssertEqual(shaper.asked.map(\.text), ["pad"])
        XCTAssertEqual(shaper.asked.first?.x, -18)
        XCTAssertEqual(shaper.asked.first?.scale, 2)
        XCTAssertEqual(shaper.asked.first?.font.pointSize, 31)
    }

    func testAMaskIsDrawnOnceForEachFontAndScale() {
        let first = LoomGlyphMask.make("once", font: .int(32), scale: 2)
        shaper.ink = nil
        XCTAssertNotNil(first)
        XCTAssertEqual(LoomGlyphMask.make("once", font: .int(32), scale: 2), first)
        XCTAssertEqual(shaper.asked.count, 1)
        XCTAssertNil(LoomGlyphMask.make("once", font: .int(32), scale: 1))
        XCTAssertNil(LoomGlyphMask.make("once", font: .int(33), scale: 2))
        XCTAssertEqual(shaper.asked.count, 3)
        shaper.ink = LoomTextMask(x: 0, y: 0, width: 1, height: 1, bytes: [9])
        XCTAssertNotNil(LoomGlyphMask.make("once", font: .int(33), scale: 2))
    }

    func testTextWithoutInkOrWithTooMuchHasNoMask() {
        XCTAssertNil(LoomGlyphMask.make("", font: .int(20), scale: 2))
        XCTAssertNil(LoomGlyphMask.make("none", font: .int(20), scale: 0))
        XCTAssertNil(LoomGlyphMask.make("none", font: .int(20), scale: .infinity))
        XCTAssertTrue(shaper.asked.isEmpty)
        shaper.ink = nil
        XCTAssertNil(LoomGlyphMask.make("none", font: .int(20), scale: 2))
        shaper.ink = LoomTextMask(x: 0, y: 0, width: 4092, height: 1, bytes: [UInt8](repeating: 1, count: 4092))
        XCTAssertNil(LoomGlyphMask.make("none", font: .int(20), scale: 2))
    }
}
#endif
