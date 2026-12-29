@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import LoomGeometry
import LoomUI
import XCTest

final class GlyphMaskTests: DesktopStageTextTestCase {
    private func font(_ size: Int, features: [String] = []) -> LoomFont {
        LoomTextMeasure.font(.record(["size": .int(size), "weight": .string("bold"), "design": .string("rounded"), "features": .list(features.map(Value.string))]))
    }

    private func digitMask(_ text: String, scale: CGFloat) throws -> (LoomTextMask, LoomRect) {
        let face = font(34)
        let advance = LoomCoreTextBackend.Label(text, font: face).line.flowWidth
        let mask = try XCTUnwrap(LoomTextShapers.current.mask(of: text, font: face, scale: scale, x: -advance / 2), text)
        let ink = LoomRect(x: CGFloat(mask.x) / scale, y: CGFloat(mask.y) / scale, width: CGFloat(mask.width) / scale, height: CGFloat(mask.height) / scale)
        return (mask, LoomTextMeasure.outlineRect(ink, scale: scale))
    }

    func testEachDigitHasItsOwnMaskOnTheBaselineAroundTheMiddle() throws {
        var seen: [[UInt8]] = []
        for digit in (0...9).map(String.init) {
            let (mask, rect) = try digitMask(digit, scale: 2)
            XCTAssertEqual(mask.bytes.count, mask.width * mask.height)
            XCTAssertGreaterThan(mask.bytes.max() ?? 0, 250, digit)
            XCTAssertEqual(rect.midX, 0, accuracy: 5, digit)
            XCTAssertEqual(rect.maxY, 1.5, accuracy: 1.5, digit)
            XCTAssertEqual(rect.height, 27, accuracy: 4, digit)
            XCTAssertEqual(rect.minX * 2, CGFloat(mask.x - 2), digit)
            XCTAssertEqual(rect.minY * 2, CGFloat(mask.y - 2), digit)
            XCTAssertEqual(rect.maxX * 2, CGFloat(mask.x + mask.width + 3), digit)
            XCTAssertEqual(rect.maxY * 2, CGFloat(mask.y + mask.height + 3), digit)
            XCTAssertFalse(seen.contains(mask.bytes), digit)
            seen.append(mask.bytes)
        }
    }

    func testAMaskGrowsWithTheScaleAndKeepsItsPlace() throws {
        let (one, first) = try digitMask("8", scale: 1)
        let (three, last) = try digitMask("8", scale: 3)
        XCTAssertEqual(CGFloat(three.height), CGFloat(one.height) * 3, accuracy: 6)
        XCTAssertEqual(last.midX, first.midX, accuracy: 1.5)
        XCTAssertEqual(last.midY, first.midY, accuracy: 1.5)
    }

    #if os(Linux)
    func testAFeatureOfTheFontChangesTheMask() throws {
        let plain = try XCTUnwrap(LoomTextShapers.current.mask(of: "a", font: font(34), scale: 2, x: 0)), other = try XCTUnwrap(LoomTextShapers.current.mask(of: "a", font: font(34, features: ["ss01"]), scale: 2, x: 0))
        XCTAssertNotEqual(plain.bytes, other.bytes)
    }
    #endif

    func testLettersAreCentredByTheirInk() throws {
        let size = CGSize(width: 60, height: 40)
        for text in ["A", "g", "Ag", "-", "x."] {
            var drawing = LoomPictureDrawing(size: size, scale: 2)
            drawing.drawCentered(LoomCoreTextBackend.Label(text, font: font(20), color: .black), in: drawing.bounds)
            let image = try XCTUnwrap(drawing.image(), text), all = (0..<image.height).flatMap { y in (0..<image.width).map { (x: $0, y: y) } }
            let ink = all.filter { image.pixels[$0.y * image.bytesPerRow + $0.x * 4 + 3] > 20 }
            let xs = ink.map(\.x), ys = ink.map(\.y)
            XCTAssertEqual(Double(try XCTUnwrap(xs.min()) + (try XCTUnwrap(xs.max()))) / 2, 59.5, accuracy: 2, text)
            XCTAssertEqual(Double(try XCTUnwrap(ys.min()) + (try XCTUnwrap(ys.max()))) / 2, 39.5, accuracy: 2, text)
        }
    }

    func testLettersHaveTheSameInkOffTheMainThread() throws {
        for text in ["Й", "Д", "É", "Ç"] {
            let face = font(28)
            let expected = try XCTUnwrap(LoomTextShapers.current.mask(of: text, font: face, scale: 1, x: 0))
            let done = expectation(description: text)
            DispatchQueue.global().async {
                defer { done.fulfill() }
                let mask = LoomTextShapers.current.mask(of: text, font: face, scale: 1, x: 0)
                XCTAssertEqual(mask?.x, expected.x)
                XCTAssertEqual(mask?.y, expected.y)
                XCTAssertEqual(mask?.width, expected.width)
                XCTAssertEqual(mask?.height, expected.height)
            }
            wait(for: [done], timeout: 5)
        }
    }

    func testTextWithoutInkOrWithTooMuchHasNoMask() {
        let face = font(34)
        let shaper = LoomTextShapers.current
        XCTAssertNil(shaper.mask(of: "", font: face, scale: 2, x: 0))
        XCTAssertNil(shaper.mask(of: "8", font: face, scale: 0, x: 0))
        XCTAssertNil(shaper.mask(of: "8", font: face, scale: .infinity, x: 0))
        XCTAssertNil(shaper.mask(of: String(repeating: "W", count: 256), font: face, scale: 2, x: 0))
    }

    func testABlankTextAndAScaleOutOfReachHaveNoMask() {
        XCTAssertNil(LoomTextShapers.current.mask(of: " ", font: font(34), scale: 2, x: 0))
        XCTAssertNil(LoomTextShapers.current.mask(of: "8", font: font(34), scale: 9, x: 0))
    }
}
