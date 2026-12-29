import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomModelPayload
import LoomUI
import XCTest

final class SceneDriverModelControlTests: XCTestCase {
    private final class Models: LoomModelAssetSource {
        let modelAssetScope = UUID().uuidString
        let data = DemoCharacter3D.payload().encoded()

        func modelPayloadData(named name: String) -> Data? { name == "hero.glb" ? data : nil }
    }

    private final class Stage {
        let document: Document
        lazy var runtime = LoomTestPage(document: document, libraries: libraries, trust: .app)
        let models = Models()
        var drivers: [SceneDriver3D] = []
        var events: [[Value]] = []
        var redraws = 0
        lazy var libraries = SceneDriver3D.installingPhysics(in: .standard, for: document, scenes: { [weak self] in
            self?.drivers ?? []
        }, redraw: { [weak self] in self?.redraws += 1 })

        init(_ body: String) throws {
            document = try LoomCompiler.compile("""
            import g3d
            state frozen = false
            on inspect() {
                emit("model", g3d.clips("hero"), g3d.joints("hero"), g3d.jointPosition("hero", "rightHand"))
            }
            on jump() { g3d.play("hero", "jump", false, 0, 1) }
            on walk() { g3d.play("hero", "walk") }
            on locate() { emit("orb", g3d.position("orb")) }
            on freeze() { g3d.stop("hero") }
            on rate(value) { g3d.setSpeed("hero", value) }
            on seek(value) { g3d.setTime("hero", value) }
            \(body)
            """)
            sync()
        }

        func sync() {
            var nodes: [Element] = []
            runtime.sceneRoot.forEachInSubtree { if $0.kind == .scene3D { nodes.append($0) } }
            for (i, element) in nodes.enumerated() {
                if drivers.count == i {
                    drivers.append(SceneDriver3D(trust: .app, models: models, handlers: ["animationEvent"], animationEventParameters: 3) { [weak self] _, args in
                        self?.events.append(args)
                    })
                }
                element.frame = CGRect(x: 0, y: 0, width: 96, height: 96)
                drivers[i].sync(element, primary: i == 0)
            }
        }

        func joint(_ name: String, on id: String = "hero") -> Value {
            libraries.callPure("g3d.jointPosition", [.string(id), .string(name)])
        }
    }

    private func scene(_ model: String) -> String {
        """
        Scene3D(camera: .ortho(size: 4, position: [0, 1.5, 10], target: [0, 1.5, 0]), paused: frozen, shadows: false) {
            \(model)
        }.frame(width: 96, height: 96)
        """
    }

    func testJumpStartsAtRestPausesResumesAndFinishesWithBothMarkers() throws {
        let stage = try Stage(scene(#"Model("hero.glb").id("hero")"#))
        let driver = try XCTUnwrap(stage.drivers.first)
        func top() throws -> Int {
            XCTAssertTrue(driver.draw(width: 96, height: 96))
            let first = try XCTUnwrap(stride(from: 3, to: driver.pixels.count, by: 4).first { driver.pixels[$0] > 0 })
            return first / (96 * 4)
        }
        let standing = try top()
        XCTAssertFalse(driver.wantsClock)
        XCTAssertTrue(stage.runtime.handle("jump"))
        XCTAssertTrue(driver.wantsClock)
        for _ in 0..<2 { driver.advance(1 / 16) }
        XCTAssertEqual(stage.events, [["takeoff", "hero", "jump"]])
        stage.runtime.handle("rate", [.int(0)])
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: 96, height: 96))
        stage.runtime.handle("rate", [.int(2)])
        XCTAssertTrue(driver.wantsClock)
        for _ in 0..<2 { driver.advance(1 / 16) }
        XCTAssertEqual(stage.joint("hips"), .list([.double(0), .double(1.8), .double(0)]))
        XCTAssertLessThan(try top(), standing - 12)
        for _ in 0..<3 { driver.advance(1 / 16) }
        XCTAssertEqual(try top(), standing)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertEqual(stage.events, [["takeoff", "hero", "jump"], ["land", "hero", "jump"]])
    }

    func testSeekingWhilePausedMovesAnAttachmentWithoutReplayingSkippedMarkers() throws {
        let stage = try Stage(scene("""
        Model("hero.glb").events(["jump": [[0, "ready"]]]).id("hero")
        Mesh(.sphere).size(0.1).attach(to: "hero", joint: "rightHand").id("orb")
        """))
        let driver = try XCTUnwrap(stage.drivers.first)
        stage.runtime.set("frozen", .bool(true))
        stage.sync()
        stage.runtime.handle("jump")
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertFalse(driver.wantsClock)
        let standing = driver.pixels
        driver.advance(0.1)
        XCTAssertEqual(driver.scene.time, 0)
        stage.runtime.handle("freeze")
        stage.runtime.handle("seek", [.double(0.375)])
        let hand = stage.joint("rightHand")
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertFalse(driver.pixels == standing)
        let orb = try XCTUnwrap(driver.scene.node("orb")).worldPosition
        XCTAssertEqual(hand, .list([orb.x, orb.y, orb.z].map(Scene3DModel.rounded)))
        XCTAssertGreaterThan(orb.y, 2)
        stage.runtime.set("frozen", .bool(false))
        stage.sync()
        stage.runtime.handle("rate", [.int(1)])
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertFalse(driver.wantsClock)
        XCTAssertEqual(stage.events, [["ready", "hero", "jump"]])
    }

    func testAQueryAfterACommandInAPausedSceneSeesTheAttachedModelMove() throws {
        let stage = try Stage(scene("""
        Model("hero.glb").id("hero")
        Model("hero.glb").attach(to: "hero", joint: "rightHand").id("rider")
        Mesh(.sphere).size(0.1).attach(to: "hero", joint: "rightHand").id("orb")
        """))
        let driver = try XCTUnwrap(stage.drivers.first)
        stage.runtime.set("frozen", .bool(true))
        stage.sync()
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        func places() -> [Value] { [stage.joint("hips", on: "rider"), stage.libraries.callPure("g3d.position", [.string("orb")])] }
        let resting = places()
        XCTAssertTrue(stage.runtime.handle("jump"))
        stage.runtime.handle("seek", [.double(0.375)])
        let moved = places()
        for (before, after) in zip(resting, moved) { XCTAssertNotEqual(before, after) }
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertEqual(places(), moved)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: 96, height: 96))
    }

    func testInspectionAndPlaybackStayWithTheNamedInstance() throws {
        let stage = try Stage("""
        VStack {
            \(scene(#"Model("hero.glb").id("first")"#))
            \(scene(#"Model("hero.glb").position([2, 0.5, -1]).scale([2, 2, 2]).id("hero")"#))
        }
        """)
        let first = try XCTUnwrap(stage.drivers.first), second = try XCTUnwrap(stage.drivers.last)
        XCTAssertFalse(first === second)
        XCTAssertEqual(stage.libraries.callPure("g3d.clips", ["hero"]), .list(["idle", "walk", "run", "jump"]))
        let joints = try XCTUnwrap(stage.libraries.callPure("g3d.joints", ["hero"]).asList)
        XCTAssertEqual(joints.first, "root")
        XCTAssertTrue(joints.contains("rightHand"))
        XCTAssertEqual(stage.joint("hips"), .list([.double(2), .double(2.2), .double(-1)]))
        XCTAssertEqual(stage.joint("missing"), .null)
        let original = stage.joint("hips", on: "first")
        stage.runtime.handle("jump")
        stage.runtime.handle("seek", [.double(0.375)])
        XCTAssertEqual(stage.joint("hips"), .list([.double(2), .double(4.1), .double(-1)]))
        XCTAssertEqual(stage.joint("hips", on: "first"), original)
        XCTAssertFalse(first.wantsClock)
        XCTAssertTrue(second.wantsClock)
        XCTAssertEqual(stage.redraws, 2)
    }

    func testInspectingAClipDoesNotDeliverItsMarkersToAReplacementModel() throws {
        for drawFirst in [false, true] {
            let stage = try Stage("""
            state source = "hero.glb"
            on probe() { emit("hit", g3d.pick(48, 48)) }
            \(scene(#"Model(source).position([1, 0, 0]).events(["jump": [[0, "ready"]]]).id("hero")"#))
            """)
            let driver = try XCTUnwrap(stage.drivers.first)
            if drawFirst { XCTAssertTrue(driver.draw(width: 96, height: 96)) }
            stage.runtime.handle("jump")
            XCTAssertEqual(stage.joint("hips").asList?.first?.asDouble, 1)
            stage.runtime.handle("probe")
            stage.runtime.set("source", .string("missing.glb"))
            stage.sync()
            XCTAssertEqual(stage.joint("hips"), .null)
            XCTAssertTrue(driver.draw(width: 96, height: 96))
            XCTAssertTrue(stage.events.isEmpty)
        }
    }

    func testBeforeTheFirstFrameOnlyTheModelThatStaysKeepsItsMarker() throws {
        let stage = try Stage("""
        state source = "hero.glb"
        \(scene("""
        Model(source).play("jump").events(["jump": [[0, "old"]]]).id("hero")
        Model("hero.glb").play("jump").events(["jump": [[0, "other"]]]).id("partner")
        """))
        """)
        let driver = try XCTUnwrap(stage.drivers.first)
        XCTAssertNotEqual(stage.joint("hips"), .null)
        XCTAssertTrue(stage.events.isEmpty)
        stage.runtime.set("source", .string("missing.glb"))
        stage.sync()
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertEqual(stage.events, [["other", "partner", "jump"]])
    }

    func testStoppingAModelDoesNotStopWindInTheSameScene() throws {
        let stage = try Stage(scene("""
        Model("hero.glb").id("hero")
        Mesh(.box).position([0, 1.5, 0]).sway(wind: true).id("plant")
        """))
        let driver = try XCTUnwrap(stage.drivers.first)
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        stage.runtime.handle("walk")
        driver.advance(0.1)
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        let plant = try XCTUnwrap(driver.scene.node("plant"))
        let tilt = plant.sway.tilt
        stage.runtime.handle("freeze")
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertTrue(driver.wantsClock)
        driver.advance(0.1)
        XCTAssertNotEqual(plant.sway.tilt, tilt)
    }

    func testJointCoordinatesFollowAHiddenModel() throws {
        let stage = try Stage("""
        state x = 2
        \(scene(#"Model("hero.glb").position([x, 0.5, -1]).scale([2, 2, 2]).visible(false).id("hero")"#))
        """)
        XCTAssertEqual(stage.joint("hips"), .list([.double(2), .double(2.2), .double(-1)]))
        stage.runtime.set("x", .int(3))
        stage.sync()
        XCTAssertEqual(stage.joint("hips"), .list([.double(3), .double(2.2), .double(-1)]))
    }

    func testStoppingOnePlayerLeavesTheOtherOnTheSameSceneClock() throws {
        let stage = try Stage(scene("""
        Model("hero.glb").id("hero")
        Model("hero.glb").play("walk").id("partner")
        """))
        let driver = try XCTUnwrap(stage.drivers.first)
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        stage.runtime.handle("jump")
        stage.runtime.handle("freeze")
        XCTAssertTrue(driver.wantsClock)
        for _ in 0..<4 { driver.advance(1 / 16) }
        XCTAssertEqual(stage.events, [["footstep_left", "partner", "walk"]])
        stage.libraries.callAction("g3d.stop", ["partner"], LoomCall { _, _ in })
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        XCTAssertFalse(driver.wantsClock)
    }

    func testReversePlaybackWrapsAndACrossFadeKeepsAStillClipRunningUntilItFinishes() throws {
        let stage = try Stage(scene(#"Model("hero.glb").id("hero")"#))
        let driver = try XCTUnwrap(stage.drivers.first)
        stage.runtime.handle("walk")
        stage.runtime.handle("seek", [.double(-0.2)])
        stage.runtime.handle("rate", [.int(-1)])
        driver.advance(0.1)
        XCTAssertEqual(stage.events, [["footstep_right", "hero", "walk"]])
        stage.libraries.callAction("g3d.play", ["hero", "jump", .bool(false), .double(0.125), .int(0)], LoomCall { _, _ in })
        driver.advance(1 / 16)
        XCTAssertTrue(driver.wantsClock)
        driver.advance(1 / 16)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertEqual(stage.events.count, 1)
    }

    func testUnknownModelsClipsAndInvalidValuesLeaveTheDriverAtRest() throws {
        let stage = try Stage(scene(#"Model("hero.glb").id("hero"); Model("absent.glb").id("missing")"#))
        let driver = try XCTUnwrap(stage.drivers.first)
        XCTAssertTrue(driver.draw(width: 96, height: 96))
        let libraries = stage.libraries
        let call = LoomCall { _, _ in }
        libraries.callAction("g3d.play", ["missing", "jump"], call)
        libraries.callAction("g3d.play", ["hero", "absent"], call)
        libraries.callAction("g3d.setTime", ["hero", .double(.nan)], call)
        libraries.callAction("g3d.setSpeed", ["hero", .double(.infinity)], call)
        XCTAssertEqual(libraries.callPure("g3d.clips", ["missing"]), .list([]))
        XCTAssertEqual(stage.joint("hips", on: "missing"), .null)
        XCTAssertFalse(driver.wantsClock)
        XCTAssertFalse(driver.draw(width: 96, height: 96))
        stage.drivers.removeAll()
        stage.runtime.handle("jump")
        XCTAssertEqual(libraries.callPure("g3d.clips", ["hero"]), .list([]))
        XCTAssertEqual(libraries.callPure("g3d.joints", ["hero"]), .list([]))
        XCTAssertEqual(stage.joint("hips"), .null)
        XCTAssertEqual(stage.redraws, 0)
    }
}
