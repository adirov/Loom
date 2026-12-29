import LoomSIMD
import XCTest
@testable import Loom3DPhysics

final class ThinHullSweepTests: XCTestCase {
    private static let half = V3(0.4, 0.01, 0.4), tilt = Quat(angle: .pi / 4, axis: V3(0, 0, 1))
    private static let corners = (0..<8).map { half * V3($0 & 1 == 0 ? 1 : -1, $0 & 2 == 0 ? 1 : -1, $0 & 4 == 0 ? 1 : -1) }
    private static let tilted = P3Geometry.hull(points: corners.map { rotate(tilt, $0) })

    private func world(_ geometry: P3Geometry, _ rotation: Quat = p3Identity) -> (P3World, Int32) {
        let world = P3World(P3WorldDef(gravity: .zero))
        let floor = world.createBody(P3BodyDef(type: .static))
        world.addShape(floor, .mesh(vertices: [V3(-9, 0, -9), V3(-9, 0, 9), V3(9, 0, 0)], indices: [0, 1, 2]))
        let body = world.createBody(P3BodyDef(position: V3(0, 0.07, 0), rotation: rotation))
        XCTAssertGreaterThanOrEqual(world.addShape(body, geometry), 0)
        return (world, body)
    }

    private func heightAfterOneStep(_ plank: P3Geometry, _ rotation: Quat = p3Identity) -> Float {
        let (world, body) = world(plank, rotation)
        world.setLinearVelocity(body, V3(0, -8, 0))
        world.step(1 / 60)
        return world.position(body).y
    }

    func testPlankModelledAtAnAngleStopsAtTheFloorLikeAStraightOne() {
        XCTAssertGreaterThan(heightAfterOneStep(.box(halfExtents: Self.half)), 0)
        XCTAssertGreaterThan(heightAfterOneStep(.hull(points: Self.corners)), 0)
        XCTAssertGreaterThan(heightAfterOneStep(Self.tilted, Self.tilt.conjugate), 0)
    }
}
