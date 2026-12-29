import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class ShimmerLayoutTests: XCTestCase {
    func testNineSliceGeometryAndBounds() throws {
        let slice = try XCTUnwrap(LoomShimmerLayout.nineSlice(radius: 4.5, scale: 2))
        XCTAssertEqual(slice.radius, 9)
        XCTAssertEqual(slice.inset, 9)
        XCTAssertEqual(slice.side, 19)
        XCTAssertEqual(slice.bounds, CGRect(x: 0, y: 0, width: 19, height: 19))
        XCTAssertEqual(LoomShimmerLayout.contentsCenter(pixelWidth: slice.side), CGRect(x: 9.0 / 19.0, y: 9.0 / 19.0, width: 1.0 / 19.0, height: 1.0 / 19.0))

        let fractional = try XCTUnwrap(LoomShimmerLayout.nineSlice(radius: 2.1, scale: 2))
        XCTAssertEqual(fractional.inset, 5)
        XCTAssertEqual(fractional.side, 11)

        XCTAssertNil(LoomShimmerLayout.nineSlice(radius: 0, scale: 2))
        XCTAssertNil(LoomShimmerLayout.nineSlice(radius: -3, scale: 2))
        XCTAssertNotNil(LoomShimmerLayout.nineSlice(radius: 256, scale: 2))
        XCTAssertNil(LoomShimmerLayout.nineSlice(radius: 256.5, scale: 2))
        for value: CGFloat in [.nan, .infinity, .greatestFiniteMagnitude] {
            XCTAssertNil(LoomShimmerLayout.nineSlice(radius: value, scale: 1))
            XCTAssertNil(LoomShimmerLayout.nineSlice(radius: 2, scale: value))
        }
    }

    func testBandBitmapDimensionsAndDirection() throws {
        let horizontal = try XCTUnwrap(LoomShimmerLayout.bandBitmap(band: 40.2, vertical: false))
        XCTAssertEqual(horizontal.size, CGSize(width: 40.2, height: 16))
        XCTAssertEqual(horizontal.width, 41)
        XCTAssertEqual(horizontal.height, 16)
        XCTAssertEqual(horizontal.end, CGPoint(x: 40.2, y: 0))

        let vertical = try XCTUnwrap(LoomShimmerLayout.bandBitmap(band: 31.1, vertical: true))
        XCTAssertEqual(vertical.size, CGSize(width: 16, height: 31.1))
        XCTAssertEqual(vertical.width, 16)
        XCTAssertEqual(vertical.height, 32)
        XCTAssertEqual(vertical.end, CGPoint(x: 0, y: 31.1))

        XCTAssertNil(LoomShimmerLayout.bandBitmap(band: 0, vertical: false))
        XCTAssertNil(LoomShimmerLayout.bandBitmap(band: -10, vertical: true))
        XCTAssertEqual(LoomShimmerLayout.gradientLocations, [0, 0.5, 1])
    }

    func testBandBitmapChecksThePixelBudgetBeforeRoundingToIntegers() {
        let limit = CGFloat(LoomRuntimeLimits.bitmapPixels) / LoomShimmerLayout.bandThickness
        for vertical in [false, true] {
            XCTAssertNotNil(LoomShimmerLayout.bandBitmap(band: limit, vertical: vertical))
            for value: CGFloat in [limit.nextUp, .nan, .infinity, .greatestFiniteMagnitude] {
                XCTAssertNil(LoomShimmerLayout.bandBitmap(band: value, vertical: vertical))
            }
        }
    }

    func testFiniteBandFromDocumentStateCanExceedTheIntegerRange() throws {
        let document = try LoomCompiler.compile("""
        state stripe = 40
        Rect().gradient(type: "shimmer", colors: ["black", "white"], band: stripe, vertical: true)
        """)
        let runtime = LoomTestPage(document: document, initialState: ["stripe": .double(1e20)])
        guard case let .record(fields) = runtime.root.style.gradient else { return XCTFail("Missing gradient") }
        let sweep = LoomShimmerSweep(fields, size: CGSize(width: 80, height: 12))
        XCTAssertEqual(sweep.band, 1e20)
        XCTAssertTrue(sweep.vertical)
        XCTAssertNil(Int(exactly: sweep.band.rounded(.up)))
        XCTAssertNil(LoomShimmerLayout.bandBitmap(band: sweep.band, vertical: sweep.vertical))
    }

    func testScaleAndStaticPeriodFloors() {
        XCTAssertEqual(LoomShimmerLayout.effectiveScale(0), 1)
        XCTAssertEqual(LoomShimmerLayout.effectiveScale(-2), 1)
        XCTAssertEqual(LoomShimmerLayout.effectiveScale(2.5), 2.5)
        XCTAssertEqual(LoomShimmerLayout.staticGroupDuration(0.5), 2)
        XCTAssertEqual(LoomShimmerLayout.staticGroupDuration(2), 2)
        XCTAssertEqual(LoomShimmerLayout.staticGroupDuration(3.4), 3.4)
    }

    func testEvictFIFOPreservesInsertionOrder() {
        var cache: [Int: String] = [:]
        var order: [Int] = []
        for i in 0..<16 {
            LoomShimmerLayout.evictFIFO(cache: &cache, order: &order, inserting: i, value: "v\(i)")
        }
        XCTAssertEqual(cache.count, 16)
        XCTAssertEqual(order.first, 0)
        XCTAssertEqual(order.last, 15)

        LoomShimmerLayout.evictFIFO(cache: &cache, order: &order, inserting: 0, value: "updated")
        XCTAssertEqual(cache.count, 16)
        XCTAssertEqual(cache[0], "updated")
        XCTAssertEqual(order.first, 0)

        LoomShimmerLayout.evictFIFO(cache: &cache, order: &order, inserting: 16, value: "v16")
        XCTAssertEqual(cache.count, 16)
        XCTAssertNil(cache[0])
        XCTAssertEqual(cache[16], "v16")
        XCTAssertEqual(order.first, 1)
        XCTAssertEqual(order.last, 16)
    }
}
