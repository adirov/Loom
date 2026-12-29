import XCTest
import LoomSIMD
@testable import Loom3DPhysics

final class HullBuildTests: XCTestCase {
    private var random = P3Scenes.Random(0xB01D)

    private func grid(_ x: Int, _ y: Int, _ z: Int) -> [V3] {
        (0..<x * y * z).map { V3(Float($0 % x), Float($0 / x % y), Float($0 / x / y)) }
    }

    func testABoxRestsOnEveryQuarterOfABlockWithARaisedCorner() {
        for raised: Float in [0, 0.0005, 0.001, 0.002, 0.004] {
            for (x, z) in [(0.25, 0.25), (-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25)] as [(Float, Float)] {
                let world = P3World()
                var block = grid(2, 2, 2).map { $0 - V3(repeating: 0.5) }
                block[7].y += raised
                world.addShape(world.createBody(P3BodyDef(type: .static)), .hull(points: block))
                let box = world.createBody(P3BodyDef(type: .dynamic, position: V3(x, 0.8, z)))
                world.addShape(box, .box(halfExtents: V3(repeating: 0.05)))
                for _ in 0..<120 { world.step(1 / 60) }
                XCTAssertEqual(world.position(box).y, 0.55, accuracy: 0.005, "corner higher by \(raised), box at \(x), \(z)")
            }
        }
    }
}
