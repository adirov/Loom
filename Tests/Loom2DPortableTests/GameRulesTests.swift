import Foundation
import LoomCore
import LoomGame
import LoomSIMD
import XCTest
@testable import Loom2D

final class GameRulesTests: XCTestCase {
    private func record(_ pairs: (String, Value)...) -> Value { .record(LoomRecord(pairs: pairs)) }

    func testCameraReadsItsOptionsAndKeepsThemInRange() {
        var rig = LoomCameraRig()
        let camera = P2Camera(record(("case", .string("follow")), ("_0", .string("hero")), ("zoom", .double(100)), ("smoothing", .double(-1)),
                                     ("deadZone", .list([.double(-10), .double(4)])), ("lookAhead", .double(0.5)), ("shake", .double(900)),
                                     ("bounds", .list([.double(1), .double(2), .double(30), .double(40)]))), worldSize: nil, rig: &rig)
        XCTAssertEqual(camera.target, "hero")
        XCTAssertNil(camera.fixed)
        XCTAssertEqual(camera.zoom, 8)
        XCTAssertEqual(rig.smoothing, 0)
        XCTAssertEqual(rig.deadZone, SIMD3(10, 4, 0))
        XCTAssertEqual(rig.lookAhead, SIMD3(0.5, 0, 0))
        XCTAssertEqual(rig.shakeAmplitude, SIMD3(400, 400, 0))
        XCTAssertEqual(rig.boundsMin, SIMD3(1, 2, 0))
        XCTAssertEqual(rig.boundsMax, SIMD3(31, 42, 0))
    }

    func testCameraFallsBackToTheWorldAndToAFixedPoint() {
        var rig = LoomCameraRig()
        rig.boundsMin = .zero
        XCTAssertNil(P2Camera(.string("follow"), worldSize: nil, rig: &rig).boundsRect)
        XCTAssertNil(rig.boundsMin)
        let fixed = P2Camera(.string("fixed"), worldSize: CGSize(width: 300, height: 200), rig: &rig)
        XCTAssertEqual(fixed.fixed, .zero)
        XCTAssertEqual(fixed.boundsRect, SIMD4(0, 0, 300, 200))
        let bad = P2Camera(record(("case", .string("fixed")), ("at", .list([.double(5), .double(6)])), ("bounds", .list([.double(0), .double(0), .double(-1), .double(9)]))), worldSize: nil, rig: &rig)
        XCTAssertEqual(bad.fixed, V2(5, 6))
        XCTAssertNil(bad.boundsRect)
    }

    func testWorldSizeMustBePositiveAndIsBounded() {
        XCTAssertEqual(P2Spec.worldSize(.list([.double(5e9), .double(20)])), CGSize(width: 1_000_000, height: 20))
        for bad: Value in [.null, .list([.double(1)]), .list([.double(0), .double(1)]), .list([.double(.nan), .double(1)]), .list([.double(.infinity), .double(1)])] {
            XCTAssertNil(P2Spec.worldSize(bad))
        }
    }

    func testCameraViewMapsPointsBothWays() {
        let view = P2CameraView(center: CGPoint(x: 100, y: 50), size: CGSize(width: 200, height: 100), zoom: 2)
        XCTAssertEqual(view.visible, CGRect(x: 50, y: 25, width: 100, height: 50))
        XCTAssertEqual(view.contentOrigin, view.visible.origin)
        XCTAssertEqual(view.offset, .zero)
        XCTAssertEqual(view.content(.zero), CGPoint(x: 50, y: 25))
        XCTAssertEqual(view.content(CGPoint(x: 200, y: 100)), CGPoint(x: 150, y: 75))
        XCTAssertEqual(view.shown(V2(150, 75)), V2(200, 100))
    }

    func testCameraSnapsToDevicePixels() {
        var rig = LoomCameraRig()
        let camera = P2Camera(record(("zoom", .double(2))), worldSize: nil, rig: &rig)
        XCTAssertEqual(camera.snapped(CGPoint(x: 10.3, y: 10.1), scale: 2), CGPoint(x: 10.25, y: 10))
        XCTAssertEqual(camera.viewHalf(CGSize(width: 200, height: 100)), SIMD3(50, 25, 0))
    }

    func testAtlasRectMustLieInsideTheImage() {
        XCTAssertEqual(P2Atlas.unitRect((8, 0, 8, 8), width: 16, height: 8), CGRect(x: 0.5, y: 0, width: 0.5, height: 1))
        for r in [(9, 0, 8, 8), (0, 1, 8, 8), (-1, 0, 8, 8), (0, 0, 0, 8), (0, 0, 17, 8), (Int.max, 0, 8, 8)] {
            XCTAssertNil(P2Atlas.unitRect(r, width: 16, height: 8))
        }
    }

    func testControllerWalksOnTheGroundAndJumps() {
        let world = P2World(P2WorldDef(gravity: V2(0, 20)))
        let ground = world.createBody(P2BodyDef(type: .static, position: V2(0, 5)))
        world.addShape(ground, .box(halfWidth: 100, halfHeight: 0.5, center: .zero, angle: 0, radius: 0))
        let body = world.createBody(P2BodyDef(type: .kinematic, position: V2(0, 3.9)))
        world.addShape(body, .box(halfWidth: 0.5, halfHeight: 0.5, center: .zero, angle: 0, radius: 0))
        var hero = P2Controller(body: body, id: "hero", spec: LoomRecord(pairs: [("speed", .double(50)), ("jumpHeight", .double(20))]), size: CGSize(width: 10, height: 10), scale: 10,
                                position: world.position(body), category: 1, mask: .max)
        func run(_ keys: Set<String>, _ steps: Int) {
            for _ in 0 ..< steps {
                hero.step(1 / 120, held: P2Controller.input(held: keys), in: world)
                world.step(1 / 120)
            }
        }
        run([], 60)
        XCTAssertTrue(hero.state.grounded)
        run(["d"], 120)
        XCTAssertEqual(world.position(body).x, 5, accuracy: 0.5)
        XCTAssertEqual(hero.state.mode, .run)
        let floor = world.position(body).y
        run(["space"], 20)
        XCTAssertLessThan(world.position(body).y, floor - 0.5)
        hero.keys = false
        let x = world.position(body).x
        run([], 120)
        run(["d"], 60)
        XCTAssertEqual(world.position(body).x, x, accuracy: 0.6)
        guard case let .record(shown) = hero.record(in: world, scale: 10) else { return XCTFail() }
        XCTAssertEqual(shown["grounded"], .bool(true))
        XCTAssertEqual(shown["facing"], .int(1))
    }

    func testHeldKeysCancelOut() {
        XCTAssertEqual(P2Controller.input(held: ["left", "d"]), LoomPlatformerInput())
        XCTAssertEqual(P2Controller.input(held: ["a", "w", "s"]), LoomPlatformerInput(move: -1, jump: true, down: true))
    }
}
