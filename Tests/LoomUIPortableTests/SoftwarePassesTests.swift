import Foundation
import XCTest
@testable import LoomUI

final class SoftwarePassesTests: XCTestCase {
    func testRGBAConversionIgnoresPaddingAndRejectsTruncatedRows() throws {
        let bytes: [UInt8] = [64, 32, 16, 128, 255, 255, 255, 255, 0, 8, 4, 32]
        let bitmap = try XCTUnwrap(LoomSoftwarePasses.bitmap(bytes: bytes, width: 1, height: 2, stride: 8))

        XCTAssertEqual(LoomSoftwarePasses.rgbaBytes(bitmap), [64, 32, 16, 128, 0, 8, 4, 32])
        XCTAssertNil(LoomSoftwarePasses.bitmap(bytes: Array(bytes.dropLast()), width: 1, height: 2, stride: 8))
    }

    func testBitmapRejectsInvalidDimensionsAndRowStrides() {
        let bytes = [UInt8](repeating: 0, count: 8)
        XCTAssertNil(LoomSoftwarePasses.bitmap(bytes: bytes, width: 0, height: 1, stride: 0))
        XCTAssertNil(LoomSoftwarePasses.bitmap(bytes: bytes, width: Int.max, height: 2, stride: 4))
        XCTAssertNil(LoomSoftwarePasses.bitmap(bytes: bytes, width: 1, height: 2, stride: 3))
        XCTAssertNil(LoomSoftwarePasses.bitmap(bytes: bytes, width: 1, height: 2, stride: Int.max))
    }

    func testDownscaleFactorStopsAtSigmaLimitOrSmallestDimension() {
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 16, width: 64, height: 16, scale: 1), 1)
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 16, width: 64, height: 16, scale: 2), 2)
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 100, width: 64, height: 16, scale: 1), 8)
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 100, width: 64, height: 3, scale: 1), 1)
    }

    func testWithinExtendsPixelsEvenWithoutBlur() {
        var bitmap = LoomSoftwarePasses.Bitmap(width: 3, height: 1, pixels: [0, 0, 0, 0, 0.5, 0.25, 0, 0.5, 1, 1, 1, 1])

        LoomSoftwarePasses.blur(&bitmap, radius: 0, radiusY: 0, within: SIMD4(1.0 / 3, 0, 2.0 / 3, 1),
                               extendsEdges: true, linearLight: false, size: CGSize(width: 3, height: 1), scale: 1)

        XCTAssertEqual(bitmap.pixels, [0.5, 0.25, 0, 0.5, 0.5, 0.25, 0, 0.5, 0.5, 0.25, 0, 0.5])
    }

    func testLinearLightBlursPremultipliedColorWithoutChangingAlpha() {
        let source = LoomSoftwarePasses.Bitmap(width: 2, height: 1, pixels: [0.5, 0.5, 0.5, 0.5, 0, 0, 0, 0.5])
        var gamma = source
        var linear = source
        let size = CGSize(width: 2, height: 1)

        LoomSoftwarePasses.blur(&gamma, radius: 1, radiusY: 0, within: nil, extendsEdges: true, linearLight: false, size: size, scale: 1)
        LoomSoftwarePasses.blur(&linear, radius: 1, radiusY: 0, within: nil, extendsEdges: true, linearLight: true, size: size, scale: 1)

        XCTAssertGreaterThan(linear.pixels[4], gamma.pixels[4])
        XCTAssertEqual(linear.pixels[3], gamma.pixels[3], accuracy: 0.000001)
        XCTAssertEqual(linear.pixels[7], gamma.pixels[7], accuracy: 0.000001)
    }
}
