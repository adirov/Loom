import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class ShimmerRasterTests: XCTestCase {
    func testOversizedBandClearsThePreviousImageAndRecoversOnTheNextUpdate() throws {
        let document = try LoomCompiler.compile("""
        state stripe = 40
        HStack { Rect().frame(width: 80, height: 12).gradient(type: "shimmer", colors: ["black", "white"], band: stripe).id("s") }
        """)
        let host = LoomLayerHost(document: document, size: CGSize(width: 100, height: 20))
        let layer = try XCTUnwrap(host.element(id: "s")?.renderObject as? LoomLayer)
        let band = try XCTUnwrap(layer.paintHost.sublayers?.compactMap { $0 as? LoomShimmerBandLayer }.first)
        XCTAssertEqual(band.sweep?.band, 40)
        XCTAssertNotNil(band.contents)
        let frame = band.frame
        XCTAssertNotNil(band.animation(forKey: LoomShimmer.animationKey))

        host.set("stripe", .double(1e20))
        host.updateNow()
        XCTAssertNil(band.sweep)
        XCTAssertEqual(band.frame, frame)
        XCTAssertNil(band.animation(forKey: LoomShimmer.animationKey))
        XCTAssertNil(band.contents)

        host.set("stripe", .int(24))
        host.updateNow()
        XCTAssertEqual(band.sweep?.band, 24)
        XCTAssertEqual(band.frame.width, 24)
        XCTAssertNotNil(band.contents)
        XCTAssertNotNil(band.animation(forKey: LoomShimmer.animationKey))
    }
}
