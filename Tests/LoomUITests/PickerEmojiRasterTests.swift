import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class PickerEmojiRasterTests: XCTestCase {
    private func matchesFullImage(_ raster: CGImage, _ full: CGImage) -> Bool {
        let dx = full.width - raster.width, dy = full.height - raster.height
        guard dx >= 0, dy >= 0, dx.isMultiple(of: 2), dy.isMultiple(of: 2),
              full.bitsPerPixel == 32, raster.bitsPerPixel == 32,
              let original = full.dataProvider?.data, let cropped = raster.dataProvider?.data,
              let src = CFDataGetBytePtr(cropped), let reference = CFDataGetBytePtr(original) else { return false }
        let stride = full.width * 4
        var restored = Data(count: stride * full.height)
        return restored.withUnsafeMutableBytes { buffer in
            guard let bytes = buffer.baseAddress else { return false }
            for row in 0 ..< raster.height {
                memcpy(bytes + (row + dy / 2) * stride + dx / 2 * 4, src + row * raster.bytesPerRow, raster.width * 4)
            }
            return (0 ..< full.height).allSatisfy { row in
                memcmp(reference + row * full.bytesPerRow, bytes + row * stride, stride) == 0
            }
        }
    }

    func testPickerCellCentersTheRaster() throws {
        let source = #"ZStack { Text("😀").id("glyph").font(size: 26) }.frame(width: 41, height: 34).pixelCenter()"#
        let view = try loomView(source, width: 41, height: 34, encoded: true)
        let window = makeWindow(view, style: [.titled])
        defer { window.close() }
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "glyph"))
        let box = try XCTUnwrap(view.textBox(element))
        let layer = try XCTUnwrap(view.attachmentLayers(id: "glyph").first { $0.contents != nil })
        let image = try XCTUnwrap(layer.contents.map { $0 as! CGImage })
        let full = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: element.frame.size, scale: layer.contentsScale, inset: element.style.padding, align: element.style.textAlign, space: LoomRasterSpace.of(window)))
        XCTAssertEqual(layer.contentsGravity, .center)
        XCTAssertTrue(matchesFullImage(image, full))
        if verifiedRevision { XCTAssertLessThan(image.height, full.height) }
    }

    private var verifiedRevision: Bool {
        let font = CTFontCreateForString(NSFont.systemFont(ofSize: 26), "😀" as CFString, CFRange(location: 0, length: 2))
        return CTFontCopyPostScriptName(font) as String == ".AppleColorEmojiUI" && CTFontCopyName(font, kCTFontVersionNameKey) as String? == "22.0d3e2"
    }

    func testColoredGlyphWithInsetsAndDecoration() throws {
        let system = TextSystem(theme: .light)
        let color = CGColor(srgbRed: 0.9, green: 0.2, blue: 0.5, alpha: 0.35)
        var font = FontSpec()
        font.size = 26
        for underline in [false, true] {
            let key = TextKey(text: "😀", font: font, lineLimit: 0, align: .center, strike: false, underline: underline)
            let box = system.box(for: key)
            for inset in [Insets(), Insets(top: 1, leading: 2, bottom: 1, trailing: 2)] {
                for scale: CGFloat in [1, 2] {
                    let full = try XCTUnwrap(TextRasterizer.draw(box, color: color, size: box.size, scale: scale, inset: inset, align: .center, space: LoomRasterSpace.sRGB))
                    let raster = try XCTUnwrap(TextRasterizer.raster(box, color: color, size: box.size, scale: scale, inset: inset, align: .center, space: LoomRasterSpace.sRGB))
                    XCTAssertTrue(matchesFullImage(raster, full))
                    if underline || inset != Insets() { XCTAssertEqual(raster.width, full.width) }
                }
            }
        }
    }

    func testCorpusAtBothScalesAndEnlargedType() throws {
        let fixture = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/emoji264.txt")
        let tokens = Set(try String(contentsOf: fixture, encoding: .utf8).split(whereSeparator: { $0.isWhitespace }).map(String.init))
        XCTAssertGreaterThan(tokens.count, 1800)
        let system = TextSystem(theme: .light)
        let color = CGColor(gray: 0, alpha: 1)
        var croppedAt1x = 0, croppedAt2x = 0
        for size: CGFloat in [26, 34] {
            var font = FontSpec()
            font.size = size
            for token in tokens {
                try autoreleasepool {
                    let key = TextKey(text: token, font: font, lineLimit: 0, align: .start, strike: false, underline: false)
                    let box = system.box(for: key)
                    for scale: CGFloat in [1, 2] {
                        let full = try XCTUnwrap(TextRasterizer.draw(box, color: color, size: box.size, scale: scale, inset: Insets(), align: .start, space: LoomRasterSpace.sRGB))
                        let raster = try XCTUnwrap(TextRasterizer.raster(box, color: color, size: box.size, scale: scale, inset: Insets(), align: .start, space: LoomRasterSpace.sRGB))
                        XCTAssertTrue(matchesFullImage(raster, full), "\(token) at \(size) pt, \(scale)×")
                        if box.ink() == nil, raster.width != full.width {
                            XCTAssertEqual(size, 26)
                            if scale == 2 {
                                XCTAssertEqual(full.bytesPerRow * full.height - raster.bytesPerRow * raster.height, 7552)
                                croppedAt2x += 1
                            } else {
                                XCTAssertEqual(full.bytesPerRow * full.height - raster.bytesPerRow * raster.height, 3008)
                                croppedAt1x += 1
                            }
                        }
                    }
                }
            }
        }
        if verifiedRevision {
            XCTAssertEqual(croppedAt1x, 1810)
            XCTAssertEqual(croppedAt2x, 1810)
        }
    }
}
