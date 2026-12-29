import XCTest
@testable import Loom2D
import LoomGame

final class PlatformerWallContactTests: XCTestCase {
    private let half = V2(0.075, 0.075)
    private let gaps: [Float] = [-0.001, 0, 0.001, 0.004, 0.006, 0.01]

    private func wall() -> P2World {
        let world = P2World()
        let body = world.createBody(P2BodyDef(type: .static))
        world.addShape(body, .box(1, 1))
        return world
    }

    private func cast(_ world: P2World, gap: Float, by motion: V2, ignoring: Bool) -> LoomCastHit? {
        world.castBox(halfSize: half, from: V2(-0.575 - gap, 0), translation: motion, ignore: -1,
                      category: 1, mask: 1, oneWay: false, ignoringSeparatingInitialHits: ignoring)
    }

    func testTouchingWallStopsOnlyMotionIntoIt() throws {
        let world = wall()
        for motion in [V2(0, -0.1), V2(0, 0.1), V2(-0.1, 0), V2(-0.1, -0.1)] {
            for gap in gaps {
                XCTAssertNil(cast(world, gap: gap, by: motion, ignoring: true), "\(motion), gap \(gap)")
            }
            XCTAssertEqual(cast(world, gap: -0.001, by: motion, ignoring: false)?.fraction, 0, "\(motion)")
        }
        for gap: Float in [-0.001, 0, 0.004] {
            let blocked = try XCTUnwrap(cast(world, gap: gap, by: V2(0.1, -0.1), ignoring: true))
            XCTAssertEqual(blocked.fraction, 0, "gap \(gap)")
            XCTAssertEqual(blocked.normal.x, -1, accuracy: 1e-5, "gap \(gap)")
        }
    }

    func testOverlapStillBlocksEveryDirection() {
        let world = wall()
        for motion in [V2(0, -0.1), V2(0.1, 0), V2(-0.1, 0)] {
            XCTAssertEqual(cast(world, gap: -0.1, by: motion, ignoring: true)?.fraction, 0, "\(motion)")
        }
    }
}
