import Foundation
import LoomGeometry
import XCTest
@testable import LoomUI

final class SoftwarePictureRowTests: XCTestCase {
    func testLevelsRoundLikeTheStandardLibrary() {
        for step in -40...8240 {
            let value = Double(step) / 32
            let near = Float(value)
            XCTAssertEqual(LoomPixelGrid.levels(SIMD4<Float>(repeating: near)), SIMD4(repeating: UInt8(max(0, min(255, near.rounded())))))
        }
        XCTAssertEqual(LoomPixelGrid.levels(SIMD4<Float>(.infinity, -.infinity, .nan, 1e9)), SIMD4(255, 0, 255, 255))
    }

    private func noise(_ width: Int, _ height: Int, padding: Int = 0, seed: UInt32) -> LoomPixelGrid {
        var state = seed, pixels: [UInt8] = []
        for y in 0 ..< height {
            for x in 0 ..< width {
                state = state &* 1_664_525 &+ 1_013_904_223
                let alpha = y % 3 == 0 || x % 5 == 0 ? 255 : Int(state >> 24)
                pixels += [0, 8, 16].map { UInt8(Int(UInt8(truncatingIfNeeded: state >> $0)) * alpha / 255) } + [UInt8(alpha)]
            }
            pixels += [UInt8](repeating: 77, count: padding)
        }
        return LoomPixelGrid(width: width, height: height, bytesPerRow: width * 4 + padding, pixels: pixels)
    }

    #if LOOM_PORTABLE
    func testEveryPixelIsMixedByItsBlend() throws {
        let under = noise(16, 9, seed: 3), over = noise(16, 9, padding: 4, seed: 5), below = try XCTUnwrap(under.image), above = try XCTUnwrap(over.image)
        let blends: [LoomPictureDrawing.Blend] = [.normal, .copy, .sourceIn, .destinationIn]
        for (blend, opacity, isOpaque) in blends.flatMap({ blend in [(blend, 1, false), (blend, 1, true), (blend, 0.5, false)] as [(LoomPictureDrawing.Blend, Float, Bool)] }) {
            var drawing = LoomPictureDrawing(size: CGSize(width: 16, height: 9), isOpaque: isOpaque)
            drawing.draw(below, in: drawing.bounds, blend: .copy)
            drawing.draw(above, in: drawing.bounds, blend: blend, opacity: CGFloat(opacity))
            let picture = try XCTUnwrap(LoomSoftwarePicture(drawing, grid: { LoomPixelGrid($0) }))
            for y in 0 ..< 9 {
                for x in 0 ..< 16 {
                    var bottom = under.pixel(x, y)
                    let top = over.pixel(x, y) * opacity
                    if isOpaque { bottom.w = 1 }
                    for channel in 0 ..< 4 {
                        let mixed: Float
                        switch blend {
                        case .normal: mixed = top[channel] + bottom[channel] * (1 - top.w)
                        case .sourceIn: mixed = top[channel] * bottom.w
                        case .destinationIn: mixed = bottom[channel] * top.w
                        default: mixed = top[channel]
                        }
                        let expected = isOpaque && channel == 3 ? 255 : UInt8(max(0, min(255, (mixed * 255).rounded())))
                        XCTAssertEqual(picture.pixels[y * picture.bytesPerRow + x * 4 + channel], expected, "\(blend) \(opacity) \(isOpaque) \(x) \(y) \(channel)")
                    }
                }
            }
        }
    }
    #endif
}
