import Foundation
import LoomGeometry
import XCTest
@testable import LoomCore
@testable import LoomUI

final class PortableNumericBoundsTests: XCTestCase {
    func testScreenFramesRateRejectsInvalidInputsAndDoesNotHangOnLargeIntervals() {
        XCTAssertEqual(LoomScreenFrames.rate(for: [1.0 / 60, 86_400], screenRate: 120), 60)
        XCTAssertEqual(LoomScreenFrames.rate(for: [1.0 / 25], screenRate: 120), 24)
        XCTAssertEqual(LoomScreenFrames.rate(for: [.infinity], screenRate: 120), 120)
        XCTAssertEqual(LoomScreenFrames.rate(for: [.nan], screenRate: 120), 120)
        XCTAssertEqual(LoomScreenFrames.rate(for: [-1], screenRate: 120), 120)
        XCTAssertEqual(LoomScreenFrames.rate(for: [1.0 / 30], screenRate: .nan), 60)
        XCTAssertEqual(LoomScreenFrames.rate(for: [1.0 / 30], screenRate: 0), 60)
        let slowRate = LoomScreenFrames.rate(for: [1e20], screenRate: 120)
        XCTAssertTrue(slowRate.isFinite && slowRate > 0 && slowRate <= 120)
    }

    func testPixelStepTrackRejectsExtremeAndNonFiniteRangesWithoutTrapping() {
        XCTAssertNil(LoomPixelStepTrack(from: 0, to: 1e20, scale: 2, controls: (0, 0, 1, 1)))
        XCTAssertNil(LoomPixelStepTrack(from: -1e20, to: 1e20, scale: 1, controls: (0, 0, 1, 1)))
        XCTAssertNil(LoomPixelStepTrack(from: .nan, to: 10, scale: 2, controls: (0, 0, 1, 1)))
        XCTAssertNil(LoomPixelStepTrack(from: 0, to: .infinity, scale: 2, controls: (0, 0, 1, 1)))
        XCTAssertNil(LoomPixelStepTrack(from: 0, to: 10, scale: .infinity, controls: (0, 0, 1, 1)))
        XCTAssertNotNil(LoomPixelStepTrack(from: 0, to: 4, scale: 2, controls: (0, 0, 1, 1)))
    }

    func testBlurKernelsAndSoftwareExtendHandleExtremeAndNonFiniteInputs() {
        XCTAssertEqual(LoomBlurKernel.taps(sigma: .infinity), [0, 1])
        XCTAssertEqual(LoomBlurKernel.taps(sigma: .nan), [0, 1])
        let maxTaps = LoomBlurKernel.taps(sigma: 1e20)
        XCTAssertGreaterThanOrEqual(maxTaps.count, 2)

        XCTAssertEqual(LoomSoftwarePasses.kernel(sigma: .infinity), [1])
        XCTAssertEqual(LoomSoftwarePasses.kernel(sigma: .nan), [1])
        let cappedKernel = LoomSoftwarePasses.kernel(sigma: 1e20)
        XCTAssertEqual(cappedKernel.count, 4096 * 2 + 1)

        var bitmap = LoomSoftwarePasses.Bitmap(width: 4, height: 4, pixels: [Float](repeating: 0.5, count: 64))
        LoomSoftwarePasses.extend(&bitmap, within: SIMD4<Float>(-1e20, .nan, 1e20, .infinity))
        XCTAssertEqual(bitmap.pixels.count, 64)
    }

    func testShaderTrailClampsExtremeMotionWithoutTrapping() {
        var trail = LoomShaderTrail(.record([:]))!
        trail.moveX = 1e20
        trail.limit = 1e20
        trail.width = 100
        var copies = 0
        trail.forEachCopy(x: 0, y: 0, scale: 1, opacity: 1) { _, _, _, _ in copies += 1 }
        XCTAssertGreaterThan(copies, 0)
        XCTAssertLessThanOrEqual(copies, LoomShaderTrail.maxCopies)
    }

    func testTextPathLayoutAndFieldLinesAndRollSampleCountClampBeforeIntConversion() {
        XCTAssertEqual(LoomTextPathLayout.animationSteps(pathLength: 1e20), 4096)
        XCTAssertEqual(LoomTextPathLayout.animationSteps(pathLength: .infinity), 4096)
        XCTAssertEqual(LoomTextPathLayout.animationSteps(pathLength: .nan), 8)

        XCTAssertEqual(LoomFieldLines.count(filling: .greatestFiniteMagnitude, lineHeight: 16, limit: 5), 5)
        XCTAssertEqual(LoomFieldLines.count(filling: .infinity, lineHeight: 16, limit: 5), 5)
        XCTAssertEqual(LoomFieldLines.count(filling: .nan, lineHeight: 16, limit: 5), 1)

        XCTAssertEqual(TextRollModel.sampleCount(duration: 1e20), 1200)
        XCTAssertEqual(TextRollModel.sampleCount(duration: .infinity), 2)
        XCTAssertEqual(TextRollModel.sampleCount(duration: .nan), 2)
    }

    func testScrollFlightAndTabGroupAndMorphAndVariableBlurClampExtremeValues() {
        let track = LoomScrollFlightTiming.pinTrack(from: 10, begin: 0, end: 1e20) { _ in 0.5 }
        XCTAssertEqual(track.times.count, 12_001)
        let nanTrack = LoomScrollFlightTiming.pinTrack(from: 10, begin: 0, end: .infinity) { _ in 0.5 }
        XCTAssertEqual(nanTrack.times.count, 2)

        let raster = TextMorphRaster(width: 100, height: 50, scale: 2, outset: .zero)
        XCTAssertEqual(raster.pixel(x: 1e20), 100)
        XCTAssertEqual(raster.pixel(x: -1e20), 0)
        XCTAssertEqual(raster.pixel(x: .infinity), 100)
        XCTAssertEqual(raster.pixel(y: .nan), 0)

        let dims = LoomVariableBlurPlan.pixelDimensions(maskHeight: 1e20, scale: 2)
        XCTAssertEqual(dims.width, 2)
        XCTAssertEqual(dims.height, 16384)
        let infDims = LoomVariableBlurPlan.pixelDimensions(maskHeight: .infinity, scale: .nan)
        XCTAssertEqual(infDims.width, 1)
        XCTAssertEqual(infDims.height, 1)

        let gesture = LoomTabGroupGesture(start: .zero, center: 0, sourceIndex: 0, pressedAt: 0, heldPosition: nil)
        XCTAssertEqual(gesture.nearestIndex(count: 0), 0)
        XCTAssertEqual(gesture.nearestIndex(count: 3), 0)
    }
}
