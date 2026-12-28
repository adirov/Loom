#if !canImport(CoreGraphics)
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class PortablePictureTests: XCTestCase {
    private let red = LoomColor(red: 1, green: 0, blue: 0)
    private let blue = LoomColor(red: 0, green: 0, blue: 1)

    private func pixel(_ image: LoomPixelImage?, _ x: Int, _ y: Int) throws -> [UInt8] {
        let image = try XCTUnwrap(image), start = y * image.bytesPerRow + x * 4
        return Array(image.pixels[start ..< start + 4])
    }

    private func dot() throws -> LoomPixelImage {
        var drawing = LoomPictureDrawing(size: CGSize(width: 10, height: 10))
        drawing.fillEllipse(drawing.bounds, red)
        return try XCTUnwrap(drawing.image())
    }

    func testPicturesAreDrawnFromTheBottomLeftAndReadFromTheTop() throws {
        var drawing = LoomPictureDrawing(size: CGSize(width: 10, height: 10), scale: 2)
        drawing.fill(drawing.bounds, red)
        drawing.fill(CGRect(x: 0, y: 0, width: 10, height: 5), blue)
        let picture = try XCTUnwrap(drawing.render()), image = picture.makeImage()
        XCTAssertEqual(image?.width, 20)
        XCTAssertEqual(try pixel(image, 3, 3), [0, 0, 255, 255])
        XCTAssertEqual(try pixel(image, 3, 16), [255, 0, 0, 255])
        XCTAssertEqual(picture.colorAt(CGPoint(x: 2, y: 2)), red)
        XCTAssertEqual(picture.colorAt(CGPoint(x: 2, y: 9)), blue)
        XCTAssertEqual(picture.colorAt(CGPoint(x: 20, y: 9)), .clear)
    }

    func testAdjustsPremultipliedBGRAInPaddedRows() throws {
        var drawing = LoomPictureDrawing(size: CGSize(width: 2, height: 2))
        drawing.fill(CGRect(x: 0, y: 1, width: 1, height: 1), LoomColor(red: 1, green: 0.5, blue: 0.25, alpha: 0.5))
        var calls = 0
        let image = try XCTUnwrap(drawing.image { bytes, width, height, row in
            calls += 1
            XCTAssertEqual(width, 2)
            XCTAssertEqual(height, 2)
            XCTAssertEqual(row, LoomBitmapPlan.rowBytes(width))
            XCTAssertEqual(bytes.count, row * height)
            XCTAssertEqual(Array(bytes.prefix(8)), [32, 64, 128, 128, 0, 0, 0, 0])
            bytes[row + 4 ..< row + 8] = [255, 0, 0, 255]
        })
        XCTAssertEqual(calls, 1)
        XCTAssertEqual(try pixel(image, 0, 0), [32, 64, 128, 128])
        XCTAssertEqual(try pixel(image, 1, 0), [0, 0, 0, 0])
        XCTAssertEqual(try pixel(image, 1, 1), [255, 0, 0, 255])
        XCTAssertEqual(try pixel(drawing.image(), 1, 1), [0, 0, 0, 0])
    }

    func testPackedAdjustmentAndPaddedImageUseTheSameRowOrder() throws {
        let bytes: [UInt8] = [0, 0, 255, 255, 11, 12, 13, 14, 255, 0, 0, 255, 21, 22, 23, 24]
        let source = try XCTUnwrap(LoomPixelImage(width: 1, height: 2, bytesPerRow: 8, pixels: bytes))
        let grid = try XCTUnwrap(LoomPixelGrid(source))
        XCTAssertEqual(grid.image?.pixels, bytes)
        var drawing = LoomPictureDrawing(size: CGSize(width: 1, height: 2))
        drawing.draw(source, in: drawing.bounds)
        let picture = try XCTUnwrap(LoomSoftwarePicture(drawing, packedRows: true, grid: { LoomPixelGrid($0) }))
        let output = picture.adjusted { pixels, _, _, row in
            XCTAssertEqual(row, 4)
            XCTAssertEqual(pixels, [0, 0, 255, 255, 255, 0, 0, 255])
            pixels[row] = 128
        }
        XCTAssertEqual(try pixel(output.image, 0, 1), [128, 0, 0, 255])
        XCTAssertEqual(source.pixels, bytes)
    }

    func testInvalidBuffersAreRejectedWithoutOverflow() {
        let drawing = LoomPictureDrawing(size: CGSize(width: 2, height: 2))
        XCTAssertNil(drawing.image { bytes, _, _, _ in bytes.removeLast() })
        for (width, height, row) in [(0, 1, 4), (1, 0, 4), (1, 1, 0), (2, 1, 4), (1, 2, 4), (Int.max, 1, 4), (1, Int.max, 4), (1, 2, Int.max)] {
            let bytes: [UInt8] = [0, 0, 0, 0]
            XCTAssertNil(LoomPixelGrid(width: width, height: height, bytesPerRow: row, pixels: bytes).image)
            XCTAssertNil(LoomPixelImage(width: width, height: height, bytesPerRow: row, pixels: bytes))
        }
    }

    func testTintsKeepTheShape() throws {
        let tinted = LoomImageTransform.tinted(try dot(), color: blue, space: deviceColorSpace)
        XCTAssertEqual(try pixel(tinted, 5, 5), [255, 0, 0, 255])
        XCTAssertEqual(try pixel(tinted, 0, 0)[3], try pixel(try dot(), 0, 0)[3])
        let icon = LoomImage(try dot(), size: CGSize(width: 5, height: 5)).precomposed(blue, scale: 2)
        XCTAssertEqual([icon.width, icon.height], [10, 10])
        XCTAssertEqual(try pixel(icon, 5, 5), [255, 0, 0, 255])
        XCTAssertEqual(LoomImage(size: CGSize(width: 3, height: 2)).precomposed(scale: 1).pixels.max(), 0)
    }

    func testBackgroundsFollowTheWallpaper() throws {
        func image(_ mode: TableBackgroundMode, isDark: Bool = false) -> LoomPixelImage? {
            var drawing = LoomPictureDrawing(size: CGSize(width: 20, height: 30))
            drawing.drawBackground(mode, isDark: isDark, bubbled: true)
            return drawing.image()
        }
        XCTAssertEqual(try pixel(image(.color(color: red)), 4, 4), [0, 0, 255, 255])
        XCTAssertEqual(try pixel(image(.plain), 4, 4), [0, 0, 0, 0])
        let ramp = image(.gradient(colors: [red, blue], rotation: nil))
        XCTAssertGreaterThan(try pixel(ramp, 4, 1)[2], 200)
        XCTAssertGreaterThan(try pixel(ramp, 4, 28)[0], 200)
        XCTAssertEqual(try pixel(image(.gradient(colors: [red, blue, red, blue], rotation: nil)), 9, 9)[3], 255)
        let pattern = LoomImage(try dot(), size: CGSize(width: 10, height: 10))
        XCTAssertEqual(try pixel(image(.background(image: pattern, intensity: 50, colors: [red], rotation: nil), isDark: true), 10, 15), [0, 0, 255, 255])
    }
}
#endif
