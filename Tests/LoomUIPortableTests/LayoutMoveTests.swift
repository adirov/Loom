import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class LayoutMoveTests: XCTestCase {
    func testMoveTemplatesReplaceTheOriginAndForgetNonBasicAnimations() {
        class Animation {}
        final class Basic: Animation {
            var origin: Int?
        }
        let linear = LoomCurve(kind: .timing("linear"), duration: 0.2, delay: 0)
        let spring = LoomCurve.spring(response: 0.3, bounce: 0)
        var keys: [String] = []
        func make(_ key: String, from: Int?, curve: LoomCurve) -> Animation {
            keys.append(key)
            if curve.delay > 0 { return Animation() }
            let basic = Basic()
            basic.origin = from
            return basic
        }
        func reuse(_ basic: Basic, from: Int?) -> Animation {
            basic.origin = from
            return basic
        }
        var position = LoomMoveTemplate("position", make: make, reuse: reuse)
        var bounds = LoomMoveTemplate("bounds", make: make, reuse: reuse)
        let first = position.animation(from: 1, curve: linear)
        let size = bounds.animation(from: 2, curve: linear)
        XCTAssertTrue(position.animation(from: 3, curve: linear) === first)
        XCTAssertEqual((first as? Basic)?.origin, 3)
        XCTAssertEqual((size as? Basic)?.origin, 2)
        XCTAssertTrue(position.animation(from: nil, curve: linear) === first)
        XCTAssertNil((first as? Basic)?.origin)
        XCTAssertFalse(position.animation(from: 4, curve: spring) === first)
        var delayed = spring
        delayed.delay = 0.1
        let group = position.animation(from: 5, curve: delayed)
        XCTAssertFalse(position.animation(from: 6, curve: delayed) === group)
        XCTAssertTrue(bounds.animation(from: 7, curve: linear) === size)
        XCTAssertEqual(keys, ["position", "bounds", "position", "position", "position"])
    }
}
