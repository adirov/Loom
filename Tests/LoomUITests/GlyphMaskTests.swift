import AppKit
import CoreText
import XCTest
@testable import LoomCore

final class GlyphMaskTests: XCTestCase {
    static func referenceFont() -> LoomFont {
        let base = NSFont.systemFont(ofSize: 34, weight: .bold)
        guard let rounded = base.fontDescriptor.withDesign(.rounded) else { return base }
        return NSFont(descriptor: rounded, size: 34) ?? base
    }

    private typealias Mask = (bytes: [UInt8], width: Int, height: Int, rect: CGRect)

    private static func mask(_ text: String, font: LoomFont, scale: CGFloat) -> Mask? {
        LoomTextMeasure.outline(text, font: font, scale: scale).flatMap { filled($0.path, rect: $0.rect, scale: scale) }
    }

    private static func reference(_ text: String, font: LoomFont, scale: CGFloat) -> Mask? {
        let width = (text as NSString).size(withAttributes: [.font: font]).width
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font]))
        let path = CGMutablePath()
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            let count = CTRunGetGlyphCount(run)
            let runFont = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] as! CTFont
            var indices = [CGGlyph](repeating: 0, count: count)
            var positions = [CGPoint](repeating: .zero, count: count)
            CTRunGetGlyphs(run, CFRangeMake(0, count), &indices)
            CTRunGetPositions(run, CFRangeMake(0, count), &positions)
            for i in 0 ..< count {
                if let outline = CTFontCreatePathForGlyph(runFont, indices[i], nil) {
                    path.addPath(outline, transform: CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: positions[i].x - width / 2, ty: -positions[i].y))
                }
            }
        }
        guard !path.isEmpty else { return nil }
        let ink = path.boundingBoxOfPath.insetBy(dx: -2 / scale, dy: -2 / scale)
        let rect = CGRect(x: floor(ink.minX * scale) / scale, y: floor(ink.minY * scale) / scale, width: ceil(ink.width * scale + 1) / scale, height: ceil(ink.height * scale + 1) / scale)
        return filled(path, rect: rect, scale: scale)
    }

    private static func filled(_ path: CGPath, rect: CGRect, scale: CGFloat) -> Mask? {
        let pixelWidth = max(1, Int(round(rect.width * scale)))
        let pixelHeight = max(1, Int(round(rect.height * scale)))
        guard let context = CGContext(data: nil, width: pixelWidth, height: pixelHeight, bitsPerComponent: 8, bytesPerRow: pixelWidth, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return nil }
        context.translateBy(x: 0, y: CGFloat(pixelHeight))
        context.scaleBy(x: 1, y: -1)
        context.setFillColor(gray: 1, alpha: 1)
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: -rect.minX, y: -rect.minY)
        context.addPath(path)
        context.fillPath()
        guard let image = context.makeImage(), let data = image.dataProvider?.data as Data? else { return nil }
        return ([UInt8](data), pixelWidth, pixelHeight, rect)
    }

    func testDigitMasksAreByteEqualToTheCoreTextPathFillAtOneAndTwoX() throws {
        let record: Value = .record(["size": .int(34), "weight": .string("bold"), "design": .string("rounded")])
        XCTAssertEqual(LoomTextMeasure.font(record), Self.referenceFont())
        for scale in [CGFloat(1), 2] {
            for digit in (0...9).map(String.init) {
                let mask = try XCTUnwrap(Self.mask(digit, font: LoomTextMeasure.font(record), scale: scale))
                let expected = try XCTUnwrap(Self.reference(digit, font: Self.referenceFont(), scale: scale))
                XCTAssertEqual(mask.width, expected.width, digit)
                XCTAssertEqual(mask.height, expected.height, digit)
                XCTAssertEqual(mask.rect, expected.rect, digit)
                XCTAssertEqual(mask.bytes, expected.bytes, "\(digit) at \(scale)x")
                XCTAssertTrue(mask.bytes.contains(255))
            }
        }
    }

    func testMaskIsRepeatableAndEmptyTextHasNone() throws {
        let font = LoomTextMeasure.font(.int(20))
        XCTAssertNil(Self.mask("", font: font, scale: 2))
        XCTAssertNil(Self.mask(" ", font: font, scale: 2))
        let first = try XCTUnwrap(Self.mask("7", font: font, scale: 2))
        let second = try XCTUnwrap(Self.mask("7", font: font, scale: 2))
        XCTAssertEqual(first.rect, second.rect)
        XCTAssertEqual(first.bytes, second.bytes)
    }

    func testFontRecordFeaturesSelectTheAlternateDollarSign() throws {
        let plain = LoomTextMeasure.font(.record(["size": .int(24), "weight": .string("bold"), "design": .string("rounded")]))
        let alternate = LoomTextMeasure.font(.record(["size": .int(24), "weight": .string("bold"), "design": .string("rounded"), "features": .list([.string("cv09")])]))
        XCTAssertNotEqual(plain, alternate)
        XCTAssertNotEqual(try XCTUnwrap(Self.mask("$", font: plain, scale: 2)).bytes, try XCTUnwrap(Self.mask("$", font: alternate, scale: 2)).bytes)
    }
}
