#if os(Linux) || os(Windows)
@testable import LoomDesktop
import LoomCore
import LoomUI
import XCTest

final class GlyphMaskTests: XCTestCase {
    override func setUp() {
        super.setUp()
        prepareDesktopText()
        DesktopStage.install()
    }

    private func font(_ size: Int, features: [String] = []) -> LoomFont {
        LoomTextMeasure.font(.record(["size": .int(size), "weight": .string("bold"), "design": .string("rounded"), "features": .list(features.map(Value.string))]))
    }

    func testEachDigitHasItsOwnMaskOnTheBaselineAroundTheMiddle() throws {
        var seen: [[UInt8]] = []
        for digit in (0...9).map(String.init) {
            let mask = try XCTUnwrap(LoomGlyphMask.make(digit, font: font(34), scale: 2), digit)
            XCTAssertEqual(mask.bytes.count, mask.width * mask.height)
            XCTAssertGreaterThan(mask.bytes.max() ?? 0, 250, digit)
            XCTAssertEqual(mask.rect.midX, 0, accuracy: 5, digit)
            XCTAssertEqual(mask.rect.maxY, 1.5, accuracy: 1.5, digit)
            XCTAssertEqual(mask.rect.height, 27, accuracy: 4, digit)
            XCTAssertEqual(CGFloat(mask.width), mask.rect.width * 2, accuracy: 0.001)
            let last = (mask.height - 1) * mask.width
            for x in 0..<mask.width {
                XCTAssertEqual(mask.bytes[x], 0, digit)
                XCTAssertEqual(mask.bytes[last + x], 0, digit)
            }
            for y in 0..<mask.height {
                XCTAssertEqual(mask.bytes[y * mask.width], 0, digit)
                XCTAssertEqual(mask.bytes[(y + 1) * mask.width - 1], 0, digit)
            }
            XCTAssertFalse(seen.contains(mask.bytes), digit)
            seen.append(mask.bytes)
        }
    }

    func testAMaskGrowsWithTheScaleAndKeepsItsPlace() throws {
        let one = try XCTUnwrap(LoomGlyphMask.make("8", font: font(34), scale: 1)), three = try XCTUnwrap(LoomGlyphMask.make("8", font: font(34), scale: 3))
        XCTAssertEqual(CGFloat(three.height - 5), CGFloat(one.height - 5) * 3, accuracy: 4)
        XCTAssertEqual(three.rect.midX, one.rect.midX, accuracy: 1.5)
        XCTAssertEqual(three.rect.midY, one.rect.midY, accuracy: 1.5)
    }

    #if os(Linux)
    func testAFeatureOfTheFontChangesTheMask() throws {
        let plain = try XCTUnwrap(LoomTextShapers.current.mask(of: "a", font: font(34), scale: 2, x: 0)), other = try XCTUnwrap(LoomTextShapers.current.mask(of: "a", font: font(34, features: ["ss01"]), scale: 2, x: 0))
        XCTAssertNotEqual(plain.bytes, other.bytes)
    }
    #endif

    func testABlankTextAndAScaleOutOfReachHaveNoMask() {
        XCTAssertNil(LoomGlyphMask.make(" ", font: font(34), scale: 2))
        XCTAssertNil(LoomGlyphMask.make("8", font: font(34), scale: 9))
    }
}
#endif
