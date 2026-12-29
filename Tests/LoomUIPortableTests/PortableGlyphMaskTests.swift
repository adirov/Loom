#if LOOM_PORTABLE
import LoomCore
import XCTest

final class PortableGlyphMaskTests: XCTestCase {
    func testAMaskPadsTheInkAndPlacesItAroundTheMiddleOfTheText() {
        let rect = LoomTextMeasure.outlineRect(.init(x: -3.5, y: -10, width: 1.5, height: 1), scale: 2)
        XCTAssertEqual(rect, .init(x: -4.5, y: -11, width: 4, height: 3.5))
        XCTAssertEqual([rect.width * 2, rect.height * 2], [8, 7])
    }
}
#endif
