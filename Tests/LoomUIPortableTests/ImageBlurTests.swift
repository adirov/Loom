import XCTest
@testable import LoomUI

final class ImageBlurTests: XCTestCase {
    func testKernelSizeMatchesFormulaAndRejectsNonFinite() {
        XCTAssertEqual(LoomImageBlur.kernelSize(radius: -5), 3)
        XCTAssertEqual(LoomImageBlur.kernelSize(radius: 0), 3)
        XCTAssertEqual(LoomImageBlur.kernelSize(radius: 1), 3)
        XCTAssertEqual(LoomImageBlur.kernelSize(radius: 2), 5)
        XCTAssertEqual(LoomImageBlur.kernelSize(radius: 4), 9)
        XCTAssertEqual(LoomImageBlur.kernelSize(radius: 10), 19)
        XCTAssertNil(LoomImageBlur.kernelSize(radius: .nan))
        XCTAssertNil(LoomImageBlur.kernelSize(radius: .infinity))
        XCTAssertNil(LoomImageBlur.kernelSize(radius: -.infinity))
    }

    func testConstantBufferRemainsInvariantAcrossPassesAndLargeKernels() {
        let width = 3
        let height = 2
        let bytesPerRow = 14
        var pixels: [UInt8] = [
            12, 34, 56, 78, 12, 34, 56, 78, 12, 34, 56, 78, 0xaa, 0xbb,
            12, 34, 56, 78, 12, 34, 56, 78, 12, 34, 56, 78, 0xcc, 0xdd,
        ]
        let expected = pixels
        LoomImageBlur.boxBlurARGB8888(&pixels, width: width, height: height, bytesPerRow: bytesPerRow, kernel: 9, passes: 3)
        XCTAssertEqual(pixels, expected)
    }

    func testImpulseSymmetryChannelsAndPaddingPreserved() {
        let width = 5
        let height = 5
        let bytesPerRow = 22
        var pixels = [UInt8](repeating: 0, count: height * bytesPerRow)
        for y in 0 ..< height {
            pixels[y * bytesPerRow + 20] = UInt8(0x80 + y)
            pixels[y * bytesPerRow + 21] = UInt8(0xf0 - y)
        }
        let center = 2 * bytesPerRow + 2 * 4
        pixels[center] = 255
        pixels[center + 1] = 128
        pixels[center + 2] = 64
        pixels[center + 3] = 255

        LoomImageBlur.boxBlurARGB8888(&pixels, width: width, height: height, bytesPerRow: bytesPerRow, kernel: 3, passes: 1)

        XCTAssertEqual(pixels[center], 28)
        XCTAssertEqual(pixels[center + 1], 14)
        XCTAssertEqual(pixels[center + 2], 7)
        XCTAssertEqual(pixels[center + 3], 255 / 9)
        XCTAssertEqual(pixels[1 * bytesPerRow + 2 * 4], pixels[3 * bytesPerRow + 2 * 4])
        XCTAssertEqual(pixels[2 * bytesPerRow + 1 * 4], pixels[2 * bytesPerRow + 3 * 4])
        XCTAssertEqual(pixels[1 * bytesPerRow + 1 * 4], pixels[3 * bytesPerRow + 3 * 4])
        for y in 0 ..< height {
            XCTAssertEqual(pixels[y * bytesPerRow + 20], UInt8(0x80 + y))
            XCTAssertEqual(pixels[y * bytesPerRow + 21], UInt8(0xf0 - y))
        }
    }

    func testEdgeExtendSinglePassMatchesClampedCornerAverage() {
        let width = 2
        let height = 2
        let bytesPerRow = 8
        var pixels: [UInt8] = [
            90, 0, 0, 0,   0, 0, 0, 0,
            0, 0, 0, 0,    0, 0, 0, 0,
        ]
        LoomImageBlur.boxBlurARGB8888(&pixels, width: width, height: height, bytesPerRow: bytesPerRow, kernel: 3, passes: 1)
        XCTAssertEqual(pixels[0], 40)
        XCTAssertEqual(pixels[4], 20)
        XCTAssertEqual(pixels[8], 20)
        XCTAssertEqual(pixels[12], 10)
    }

    func testRectangularRowMajorVerticalPassMatchesReferenceAndPreservesPadding() {
        let width = 7
        let height = 3
        let pad = 4
        let bytesPerRow = width * 4 + pad
        var pixels = [UInt8](repeating: 0, count: height * bytesPerRow)
        for y in 0 ..< height {
            for x in 0 ..< width {
                let base = y * bytesPerRow + x * 4
                pixels[base] = UInt8((x * 37 + y * 91) % 256)
                pixels[base + 1] = UInt8((x * 13 + y * 53) % 256)
                pixels[base + 2] = UInt8((x * 61 + y * 19) % 256)
                pixels[base + 3] = UInt8((x * 7 + y * 113) % 256)
            }
            for p in 0 ..< pad {
                pixels[y * bytesPerRow + width * 4 + p] = UInt8(0xa0 + y * 16 + p)
            }
        }
        var expected = pixels
        let kernel = 5
        let half = kernel / 2
        for _ in 0 ..< 3 {
            var temp = expected
            for y in 0 ..< height {
                for x in 0 ..< width {
                    for c in 0 ..< 4 {
                        var sum = 0
                        for dx in -half ... half {
                            let sx = max(0, min(width - 1, x + dx))
                            sum += Int(expected[y * bytesPerRow + sx * 4 + c])
                        }
                        temp[y * bytesPerRow + x * 4 + c] = UInt8((sum + half) / kernel)
                    }
                }
            }
            for y in 0 ..< height {
                for x in 0 ..< width {
                    for c in 0 ..< 4 {
                        var sum = 0
                        for dy in -half ... half {
                            let sy = max(0, min(height - 1, y + dy))
                            sum += Int(temp[sy * bytesPerRow + x * 4 + c])
                        }
                        expected[y * bytesPerRow + x * 4 + c] = UInt8((sum + half) / kernel)
                    }
                }
            }
        }
        LoomImageBlur.boxBlurARGB8888(&pixels, width: width, height: height, bytesPerRow: bytesPerRow, kernel: kernel, passes: 3)
        XCTAssertEqual(pixels, expected)
    }

    func testTheLargestKernelsKeepASingleColor() {
        let white = [UInt8](repeating: 255, count: 70 * 70 * 4)
        for kernel in [8191, Int(UInt32.max)] {
            var pixels = white
            LoomImageBlur.boxBlurARGB8888(&pixels, width: 70, height: 70, bytesPerRow: 280, kernel: kernel)
            XCTAssertEqual(pixels, white)
        }
    }

    func testInvalidInputLeavesPixelsUnchanged() {
        let original = (0 ..< 4 * 3 * 4).map { UInt8($0) }
        let invalid: [(width: Int, height: Int, bytesPerRow: Int, kernel: Int, passes: Int)] = [
            (0, 3, 16, 5, 3), (-1, 3, 16, 5, 3), (4, 0, 16, 5, 3), (4, -1, 16, 5, 3), (4, 3, 15, 5, 3), (4, 3, 16, 2, 3), (4, 3, 16, -7, 3), (4, 3, 16, 5, 0), (4, 3, 16, 5, -1), (4, 4, 16, 5, 3), (3, 3, 17, 5, 3),
        ]
        for input in invalid {
            var pixels = original
            LoomImageBlur.boxBlurARGB8888(&pixels, width: input.width, height: input.height, bytesPerRow: input.bytesPerRow, kernel: input.kernel, passes: input.passes)
            XCTAssertEqual(pixels, original, "\(input)")
        }
        var empty: [UInt8] = []
        LoomImageBlur.boxBlurARGB8888(&empty, width: 1, height: 1, bytesPerRow: 4, kernel: 3)
        XCTAssertEqual(empty, [])
    }
}
