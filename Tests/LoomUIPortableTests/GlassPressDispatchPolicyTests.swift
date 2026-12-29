import XCTest
@testable import LoomUI

final class GlassPressDispatchPolicyTests: XCTestCase {
    private typealias Press = GlassPressDispatchPolicy
    private typealias Scan = LoomGlassPlacementScanPolicy

    func testSpringPlaybackAndDirection() {
        XCTAssertEqual(Press.spring.mass, 5)
        XCTAssertEqual(Press.spring.stiffness, 900)
        XCTAssertEqual(Press.spring.damping, 88)
        for pressed in [false, true] {
            let playback = Press.playback(settlingDuration: 0.6, pressed: pressed)
            XCTAssertEqual(playback.speed, 2)
            XCTAssertEqual(playback.remove, !pressed)
            let values = Press.endpoints(pressed: pressed, identity: 0, target: 7)
            XCTAssertEqual(values.from, pressed ? 0 : 7)
            XCTAssertEqual(values.to, pressed ? 7 : 0)
        }
    }

    func testPlacementUnwrapsOneChildAndRequiresGeometry() {
        func geometry(_ path: String, _ children: [String]? = nil) -> String? {
            Scan.geometry(path, children: children, basic: { $0 == "group" ? nil : $0 }, path: { $0 })
        }
        XCTAssertEqual(geometry("position"), "position")
        XCTAssertEqual(geometry("group", ["bounds.size"]), "bounds.size")
        XCTAssertNil(geometry("group"))
        XCTAssertNil(geometry("group", []))
        XCTAssertNil(geometry("group", ["position", "bounds"]))
        XCTAssertNil(geometry("group", ["opacity"]))
        var timingCalls = 0
        XCTAssertEqual(Scan.remainingTiming(1, progress: 0, adjusted: { timingCalls += 1; return 2 }()), 1)
        XCTAssertEqual(timingCalls, 0)
        XCTAssertEqual(Scan.remainingTiming(1, progress: 0.4, adjusted: 2), 2)
    }
}
