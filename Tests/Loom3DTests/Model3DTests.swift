import XCTest
import AppKit
import Metal
import simd
import LoomCore
import LoomCompiler
import LoomUI
import LoomModelPayload
@testable import Loom3D

final class Model3DTests: Loom3DTestCase {

    override func setUp() {
        super.setUp()
        DemoCharacter3D.register()
    }

    private func twoBonePayload() -> ModelPreviewPayload {
        let j0 = ModelPreviewPayload.Joint(
            name: "base",
            parentIndex: -1,
            bindTranslation: SIMD3(0, 0, 0),
            bindRotation: SIMD4(0, 0, 0, 1),
            bindScale: SIMD3(1, 1, 1),
            inverseBindMatrix: matrix_identity_float4x4
        )
        var inv1 = matrix_identity_float4x4
        inv1.columns.3 = SIMD4(0, -1, 0, 1)
        let j1 = ModelPreviewPayload.Joint(
            name: "tip",
            parentIndex: 0,
            bindTranslation: SIMD3(0, 1, 0),
            bindRotation: SIMD4(0, 0, 0, 1),
            bindScale: SIMD3(1, 1, 1),
            inverseBindMatrix: inv1
        )
        let mesh = ModelPreviewPayload.Mesh(
            positions: [0, 0, 0, 0.5, 1, 0, 0, 2, 0],
            normals: [0, 0, 1, 0, 0, 1, 0, 0, 1],
            texcoords: [0, 0, 0.5, 0.5, 0, 1],
            indices: [0, 1, 2],
            material: -1,
            jointIndices: [0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0],
            jointWeights: [1, 0, 0, 0, 0.5, 0.5, 0, 0, 1, 0, 0, 0]
        )
        let q0 = SIMD4<Float>(0, 0, 0, 1)
        let q90 = simd_quatf(angle: .pi / 2, axis: SIMD3(0, 0, 1)).vector
        let qNeg90 = simd_quatf(angle: -.pi / 2, axis: SIMD3(0, 0, 1)).vector
        let clipBend = ModelPreviewPayload.AnimationClip(
            name: "bend",
            duration: 1.0,
            tracks: [
                ModelPreviewPayload.AnimationTrack(
                    jointIndex: 1,
                    times: [0, 1.0],
                    translations: [0, 1, 0, 0, 1, 0],
                    rotations: [q0.x, q0.y, q0.z, q0.w, q90.x, q90.y, q90.z, q90.w],
                    scales: [1, 1, 1, 1, 1, 1]
                )
            ],
            events: [
                ModelPreviewPayload.AnimationEvent(time: 0.25, name: "quarter"),
                ModelPreviewPayload.AnimationEvent(time: 0.75, name: "threeQuarter"),
            ]
        )
        let clipReverse = ModelPreviewPayload.AnimationClip(
            name: "reverse",
            duration: 1.0,
            tracks: [
                ModelPreviewPayload.AnimationTrack(
                    jointIndex: 1,
                    times: [0, 1.0],
                    translations: [0, 1, 0, 0, 1, 0],
                    rotations: [qNeg90.x, qNeg90.y, qNeg90.z, qNeg90.w, qNeg90.x, qNeg90.y, qNeg90.z, qNeg90.w],
                    scales: [1, 1, 1, 1, 1, 1]
                )
            ]
        )
        let clipLift = ModelPreviewPayload.AnimationClip(
            name: "lift",
            duration: 1.0,
            tracks: [
                ModelPreviewPayload.AnimationTrack(
                    jointIndex: 0,
                    times: [0, 1.0],
                    translations: [0, 2, 0, 0, 2, 0]
                )
            ]
        )
        return ModelPreviewPayload(
            meshes: [mesh],
            materials: [],
            textures: [],
            skeleton: ModelPreviewPayload.Skeleton(joints: [j0, j1]),
            animations: [clipBend, clipReverse, clipLift]
        )
    }

    func testEncodedAndDirectModelLoadsHonorTheSameLimits() throws {
        let payload = twoBonePayload()
        let encoded = payload.encoded()
        let directlyLoaded = try Model3DAsset(id: "fixture", payload: payload)
        let decoded = try Model3DAsset(id: "fixture", data: encoded)
        XCTAssertEqual(decoded.lo, directlyLoaded.lo)
        XCTAssertEqual(decoded.hi, directlyLoaded.hi)
        XCTAssertEqual(decoded.totalTriangles, directlyLoaded.totalTriangles)
        XCTAssertEqual(decoded.clips.map(\.name), directlyLoaded.clips.map(\.name))

        var limits = ModelPreviewLimits.standard
        limits.maxVertices = 2
        XCTAssertThrowsError(try Model3DAsset(id: "fixture", payload: payload, limits: limits)) {
            XCTAssertEqual($0 as? ModelPreviewPayloadError, .limitExceeded)
        }
        XCTAssertThrowsError(try Model3DAsset(id: "fixture", data: encoded, limits: limits)) {
            XCTAssertEqual($0 as? ModelPreviewPayloadError, .limitExceeded)
        }
    }

    func testSkinningMathRigidTwoBoneElbowAndFourJointWeights() throws {
        let asset = try Model3DAsset(id: "two_bone", payload: twoBonePayload(), limits: .standard)
        let player = AnimationPlayer3D(asset: asset)

        player.play(clip: "bend", loop: false)
        player.setTime(0)
        player.evaluatePose()
        let vTip = F3(0, 2, 0)
        let (p0, _) = AnimationPlayer3D.skinPoint(vTip, normal: F3(1, 0, 0), joints: SIMD4(1, 0, 0, 0), weights: F4(1, 0, 0, 0), skinMatrices: player.skinMatrices)
        XCTAssertEqual(p0.x, 0, accuracy: 1e-4)
        XCTAssertEqual(p0.y, 2, accuracy: 1e-4)
        XCTAssertEqual(p0.z, 0, accuracy: 1e-4)

        player.setTime(1.0)
        player.evaluatePose()
        let (pBase, _) = AnimationPlayer3D.skinPoint(F3(0, 0, 0), normal: F3(0, 0, 1), joints: SIMD4(0, 0, 0, 0), weights: F4(1, 0, 0, 0), skinMatrices: player.skinMatrices)
        XCTAssertEqual(pBase.x, 0, accuracy: 1e-4)
        XCTAssertEqual(pBase.y, 0, accuracy: 1e-4)

        let (pBentTip, nBentTip) = AnimationPlayer3D.skinPoint(F3(0, 2, 0), normal: F3(1, 0, 0), joints: SIMD4(1, 0, 0, 0), weights: F4(1, 0, 0, 0), skinMatrices: player.skinMatrices)
        XCTAssertEqual(pBentTip.x, -1, accuracy: 1e-4)
        XCTAssertEqual(pBentTip.y, 1, accuracy: 1e-4)
        XCTAssertEqual(pBentTip.z, 0, accuracy: 1e-4)
        XCTAssertEqual(nBentTip.x, 0, accuracy: 1e-4)
        XCTAssertEqual(nBentTip.y, 1, accuracy: 1e-4)

        let (pMid, _) = AnimationPlayer3D.skinPoint(F3(0.5, 1, 0), normal: F3(0, 0, 1), joints: SIMD4(0, 1, 0, 0), weights: F4(0.5, 0.5, 0, 0), skinMatrices: player.skinMatrices)
        XCTAssertEqual(pMid.x, 0.25, accuracy: 1e-4)
        XCTAssertEqual(pMid.y, 1.25, accuracy: 1e-4)
        XCTAssertEqual(pMid.z, 0, accuracy: 1e-4)

        var m0 = M3D.identity; m0.columns.3 = F4(1, 0, 0, 1)
        var m1 = M3D.identity; m1.columns.3 = F4(0, 2, 0, 1)
        var m2 = M3D.identity; m2.columns.3 = F4(0, 0, 3, 1)
        var m3 = M3D.identity; m3.columns.3 = F4(4, 4, 4, 1)
        let (p4, _) = AnimationPlayer3D.skinPoint(F3(0, 0, 0), normal: F3(0, 1, 0), joints: SIMD4(0, 1, 2, 3), weights: F4(0.4, 0.3, 0.2, 0.1), skinMatrices: [m0, m1, m2, m3])
        XCTAssertEqual(p4.x, 0.8, accuracy: 1e-4)
        XCTAssertEqual(p4.y, 1.0, accuracy: 1e-4)
        XCTAssertEqual(p4.z, 1.0, accuracy: 1e-4)
    }

    func testPlaybackControlsLoopClampSpeedReverseAndStop() throws {
        let asset = try Model3DAsset(id: "two_bone", payload: twoBonePayload(), limits: .standard)
        let player = AnimationPlayer3D(asset: asset)

        player.play(clip: "bend", loop: true)
        player.advance(dt: 1.3)
        XCTAssertEqual(player.time, 0.3, accuracy: 1e-4)
        XCTAssertTrue(player.playing)

        player.setSpeed(2.0)
        player.advance(dt: 0.2)
        XCTAssertEqual(player.time, 0.7, accuracy: 1e-4)

        player.setSpeed(-1.0)
        player.advance(dt: 0.9)
        XCTAssertEqual(player.time, 0.8, accuracy: 1e-4)

        player.play(clip: "bend", loop: false)
        player.setSpeed(1.0)
        player.advance(dt: 2.0)
        XCTAssertEqual(player.time, 1.0, accuracy: 1e-4)
        XCTAssertFalse(player.playing)

        player.play(clip: "bend", loop: true)
        player.stop()
        XCTAssertFalse(player.playing)
        player.advance(dt: 0.5)
        XCTAssertEqual(player.time, 0, accuracy: 1e-4)
    }

    func testLoopingClipWithOnlyCustomEventsEmitsAcrossWrap() throws {
        let asset = try Model3DAsset(id: "fixture", payload: DemoCharacter3D.payload())
        let player = AnimationPlayer3D(asset: asset)
        player.setCustomEvents(["": [AnimationEvent3D(time: 0.125, name: "marker")]])
        player.play(clip: "idle", loop: true)
        player.advance(dt: 0.25)
        XCTAssertEqual(player.time, 0.25)
        XCTAssertEqual(player.pendingEvents.map(\.name), ["marker"])

        player.pendingEvents.removeAll()
        player.setTime(1.375)
        player.advance(dt: 0.25)
        XCTAssertEqual(player.time, 0.125)
        XCTAssertEqual(player.pendingEvents.map(\.name), ["marker"])
        XCTAssertEqual(player.pendingEvents.map(\.clip), ["idle"])
    }

    func testCrossFadeBlendingAndMidBlendInterruption() throws {
        let asset = try Model3DAsset(id: "two_bone", payload: twoBonePayload(), limits: .standard)
        let player = AnimationPlayer3D(asset: asset)

        player.play(clip: "bend", loop: false, startTime: 1.0)
        player.evaluatePose()
        let (pA, _) = AnimationPlayer3D.skinPoint(F3(0, 2, 0), normal: F3(0, 0, 1), joints: SIMD4(1, 0, 0, 0), weights: F4(1, 0, 0, 0), skinMatrices: player.skinMatrices)
        XCTAssertEqual(pA.x, -1, accuracy: 1e-4)

        player.play(clip: "reverse", loop: false, blend: 0.4)
        XCTAssertTrue(player.isBlending)
        player.advance(dt: 0.2)
        player.evaluatePose()
        let (pHalf, _) = AnimationPlayer3D.skinPoint(F3(0, 2, 0), normal: F3(0, 0, 1), joints: SIMD4(1, 0, 0, 0), weights: F4(1, 0, 0, 0), skinMatrices: player.skinMatrices)
        XCTAssertEqual(pHalf.x, 0, accuracy: 1e-3)
        XCTAssertEqual(pHalf.y, 2, accuracy: 1e-3)

        player.play(clip: "lift", loop: false, blend: 0.4)
        XCTAssertTrue(player.isBlending)
        player.evaluatePose()
        let yStart = player.globalPose[0].columns.3.y
        XCTAssertEqual(yStart, 0, accuracy: 1e-3)
        player.advance(dt: 0.2)
        player.evaluatePose()
        let yMid = player.globalPose[0].columns.3.y
        XCTAssertEqual(yMid, 1.0, accuracy: 1e-3)
        player.advance(dt: 0.2)
        player.evaluatePose()
        XCTAssertFalse(player.isBlending)
        XCTAssertEqual(player.globalPose[0].columns.3.y, 2.0, accuracy: 1e-3)
    }

    func testAnimationEventsAndCustomMarkersAndG3DImperativeControls() throws {
        Loom3D.headless = true
        defer { Loom3D.headless = false }

        ModelLibrary.register(name: "two_bone_ev.usdz", payload: twoBonePayload())
        defer { ModelLibrary.unregister(name: "two_bone_ev.usdz") }

        let src = """
        import g3d
        state log = []
        state clips = []
        state joints = []
        state handPos = []
        on animationEvent(name, id) { log = log + ["\\(id):\\(name)"] }
        on inspect() {
            clips = g3d.clips("rig")
            joints = g3d.joints("rig")
            handPos = g3d.jointPosition("rig", "tip")
        }
        on switchClip() {
            g3d.play("rig", "lift", false, 0.1, 1.0)
        }
        on seekHalf() {
            g3d.stop("rig")
            g3d.setTime("rig", 0.5)
        }
        Scene3D(camera: .perspective(fov: 50, position: [0, 2, 5], target: [0, 1, 0])) {
            Model("two_bone_ev.usdz")
                .play("bend", loop: true)
                .events(["bend": [[0.5, "customHalf"]]])
                .id("rig")
        }.frame(width: 200, height: 200)
        """
        let view = try loomView(src, width: 200, height: 200)
        view.updateNow()
        let plugin = try XCTUnwrap(view.plugin(LoomScenePlugin.self))

        for _ in 0 ..< 11 {
            plugin.tick(0.1)
        }
        let events = view.runtime.value(of: "log")?.asList?.compactMap(\.asString) ?? []
        XCTAssertEqual(events, ["rig:quarter", "rig:customHalf", "rig:threeQuarter"])

        _ = view.handle("inspect")
        let clips = view.runtime.value(of: "clips")?.asList?.compactMap(\.asString) ?? []
        let joints = view.runtime.value(of: "joints")?.asList?.compactMap(\.asString) ?? []
        let handPos = view.runtime.value(of: "handPos")?.asList?.compactMap(\.asDouble) ?? []
        XCTAssertEqual(clips, ["bend", "reverse", "lift"])
        XCTAssertEqual(joints, ["base", "tip"])
        XCTAssertEqual(handPos.count, 3)
        XCTAssertEqual(handPos[1], 1.0, accuracy: 0.05)

        _ = view.handle("switchClip")
        XCTAssertEqual(plugin.scene.node("rig")?.animPlayer?.clipName, "lift")
        _ = view.handle("seekHalf")
        XCTAssertEqual(plugin.scene.node("rig")?.animPlayer?.playing, false)
        XCTAssertEqual(plugin.scene.node("rig")?.animPlayer?.time ?? -1, 0.5, accuracy: 1e-4)
    }

    func testJointAttachmentForChildMeshPanel3DAndSiblingNode() throws {
        Loom3D.headless = true
        defer { Loom3D.headless = false }

        let src = """
        Scene3D(camera: .perspective(fov: 50, position: [0, 2, 6], target: [0, 1, 0])) {
            Model("hero.usdz") {
                Mesh(.box).size([0.1, 0.5, 0.1]).position([0, 0.2, 0]).attach("rightHand").id("sword")
                Panel3D(width: 1.4) {
                    Text("Hero")
                }.position([0, 0.3, 0]).attach("head").id("badge")
            }.position([2, 0, 0]).play("jump", loop: false).id("hero")
            Mesh(.sphere).size(0.2).attach(to: "hero", joint: "rightHand").id("orb")
        }.frame(width: 300, height: 300)
        """
        let view = try loomView(src, width: 300, height: 300)
        view.updateNow()
        let plugin = try XCTUnwrap(view.plugin(LoomScenePlugin.self))

        let hero = try XCTUnwrap(plugin.scene.node("hero"))
        let sword = try XCTUnwrap(plugin.scene.node("sword"))
        let badge = try XCTUnwrap(plugin.scene.node("badge"))
        let orb = try XCTUnwrap(plugin.scene.node("orb"))

        let hand0 = try XCTUnwrap(hero.jointWorldPosition(named: "rightHand"))
        let head0 = try XCTUnwrap(hero.jointWorldPosition(named: "head"))
        XCTAssertEqual(orb.worldPosition.x, hand0.x, accuracy: 1e-3)
        XCTAssertEqual(orb.worldPosition.y, hand0.y, accuracy: 1e-3)
        XCTAssertEqual(badge.worldPosition.y, head0.y + 0.3, accuracy: 1e-3)

        for _ in 0 ..< 4 {
            plugin.tick(0.09)
        }
        let handMid = try XCTUnwrap(hero.jointWorldPosition(named: "rightHand"))
        let headMid = try XCTUnwrap(hero.jointWorldPosition(named: "head"))
        let headMatrix = try XCTUnwrap(hero.jointWorldMatrix(named: "head"))
        let expectedBadge = headMatrix * SIMD4<Float>(0, 0.3, 0, 1)
        XCTAssertGreaterThan(headMid.y, head0.y + 0.4)
        XCTAssertEqual(orb.worldPosition.x, handMid.x, accuracy: 1e-3)
        XCTAssertEqual(orb.worldPosition.y, handMid.y, accuracy: 1e-3)
        XCTAssertEqual(orb.worldPosition.z, handMid.z, accuracy: 1e-3)
        XCTAssertEqual(badge.worldPosition.x, expectedBadge.x, accuracy: 1e-3)
        XCTAssertEqual(badge.worldPosition.y, expectedBadge.y, accuracy: 1e-3)
        XCTAssertEqual(badge.worldPosition.z, expectedBadge.z, accuracy: 1e-3)
        XCTAssertGreaterThan(sword.worldPosition.y, hand0.y + 0.5)
    }

    func testQueriesUseTheCallingViewAndUserViewsCannotReadBundledModels() throws {
        Loom3D.headless = true
        defer { Loom3D.headless = false }
        let document = try LoomCompiler.compile("""
        import g3d
        state count = 0
        on inspect() { count = g3d.clips("hero").count }
        Scene3D(camera: .perspective()) {
            Model("hero.usdz").id("hero")
        }.frame(width: 100, height: 100)
        """)
        let appView = LoomView(document: document, trust: .app)
        let userView = LoomView(document: document, trust: .user)
        appView.updateNow()
        userView.updateNow()
        XCTAssertTrue(appView.handle("inspect"))
        XCTAssertTrue(userView.handle("inspect"))
        XCTAssertGreaterThan(appView.runtime.value(of: "count")?.asInt ?? 0, 0)
        XCTAssertEqual(userView.runtime.value(of: "count")?.asInt, 0)
        XCTAssertNil(userView.plugin(LoomScenePlugin.self)?.scene.node("hero")?.modelAsset)
    }

    func testSharedAssetMemoryInstancingAndFrustumCullingForFiftyCharacters() throws {
        Loom3D.headless = false
        LoomView.framesIgnoreOcclusion = true

        func buildScene(zOffset: Double) -> String {
            var lines = [
                "Scene3D(camera: .perspective(fov: 48, position: [0, 8, 16], target: [0, 1, 0]), shadows: true) {",
                "    Light(.ambient, intensity: 0.5)",
                "    Light(.directional, intensity: 0.9, direction: [-0.4, -1, -0.5])",
            ]
            for i in 0 ..< 50 {
                let x = Double(i % 10) * 1.3 - 5.8
                let z = Double(i / 10) * 1.4 - 2.8 + zOffset
                lines.append("    Model(\"hero.usdz\").position([\(x), 0, \(z)]).play(\"walk\", loop: true).id(\"c\(i)\")")
            }
            lines.append("}.frame(width: 320, height: 320)")
            return lines.joined(separator: "\n")
        }

        let (view, window, plugin) = try hosted(buildScene(zOffset: 0), size: CGSize(width: 320, height: 320))

        let firstAsset = try XCTUnwrap(plugin.scene.node("c0")?.modelAsset)
        for i in 1 ..< 50 {
            XCTAssertTrue(plugin.scene.node("c\(i)")?.modelAsset === firstAsset, "character \(i) should share one Model3DAsset")
        }

        plugin.tick(1.0 / 120.0)
        plugin.waitForGPU()
        if plugin.stats.metal {
            XCTAssertEqual(plugin.stats.instances, 50)
            XCTAssertEqual(plugin.stats.culled, 0)
            XCTAssertLessThanOrEqual(plugin.stats.drawCalls, 2)
        }
        window.close()
        withExtendedLifetime(view) {}

        let (view2, window2, plugin2) = try hosted(buildScene(zOffset: 120), size: CGSize(width: 320, height: 320))
        plugin2.tick(1.0 / 120.0)
        plugin2.waitForGPU()
        if plugin2.stats.metal {
            XCTAssertEqual(plugin2.stats.instances, 0)
            XCTAssertEqual(plugin2.stats.culled, 50)
            XCTAssertEqual(plugin2.stats.drawCalls, 0)
        }
        window2.close()
        withExtendedLifetime(view2) {}
    }

    func testModelAndPrimitiveShareTheSameDrawBudget() throws {
        Loom3D.registerModel(name: "mixed-budget.usdz", payload: twoBonePayload())
        defer { Loom3D.unregisterModel(name: "mixed-budget.usdz") }
        let (view, _, plugin) = try hosted("""
        Scene3D(camera: .perspective(position: [0, 2, 6], target: [0, 1, 0]), shadows: false) {
            Model("mixed-budget.usdz").play("bend")
            Mesh(.plane)
        }.frame(width: 100, height: 100)
        """, size: CGSize(width: 100, height: 100))
        guard plugin.stats.metal else { throw XCTSkip("Metal is unavailable") }
        plugin.waitForGPU()
        plugin.scene.limits.triangles = 2
        plugin.tick(1.0 / 120.0)
        plugin.waitForGPU()
        XCTAssertEqual(plugin.stats.triangles, 1)
        XCTAssertEqual(plugin.stats.instances, 1)
        XCTAssertEqual(plugin.stats.culled, 1)
        withExtendedLifetime(view) {}
    }

    func testInterleavedModelAssetsKeepSubmeshAndBoneInstanceOrder() throws {
        guard let renderer = SceneRenderer() else { throw XCTSkip("Metal is unavailable") }
        Loom3D.headless = true
        defer { Loom3D.headless = false }
        var rigged = twoBonePayload()
        rigged.meshes.append(rigged.meshes[0])
        var rigid = twoBonePayload()
        rigid.skeleton = nil
        rigid.animations = []
        rigid.meshes[0].jointIndices = []
        rigid.meshes[0].jointWeights = []
        Loom3D.registerModel(name: "batch-order-rigged.usdz", payload: rigged)
        Loom3D.registerModel(name: "batch-order-rigid.usdz", payload: rigid)
        defer {
            Loom3D.unregisterModel(name: "batch-order-rigged.usdz")
            Loom3D.unregisterModel(name: "batch-order-rigid.usdz")
        }
        let document = try LoomCompiler.compile("""
        Scene3D(shadows: false) {
            Model("batch-order-rigged.usdz").position([-1, 0, 0]).play("bend")
            Model("batch-order-rigid.usdz").material(.unlit("#00ff00"))
            Model("batch-order-rigged.usdz").position([1, 0, 0]).play("lift")
        }.frame(width: 64, height: 64)
        """)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 64, height: 64), trust: .app)
        view.updateNow()
        let scene = try XCTUnwrap(view.plugin(LoomScenePlugin.self)?.scene)
        XCTAssertEqual(scene.nodes.count, 3)
        XCTAssertNotEqual(renderer.resize(CGSize(width: 64, height: 64), scale: 1, textureCap: 24 << 20), .zero)
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: 64, height: 64, mipmapped: false)
        descriptor.usage = .renderTarget
        let texture = try XCTUnwrap(renderer.metal.device.makeTexture(descriptor: descriptor))
        var uniforms = Uniforms3D()
        uniforms.viewProj = M3D.ortho(halfWidth: 3, halfHeight: 3, near: 0.1, far: 20)
            * M3D.lookAt(eye: F3(0, 0, 5), target: .zero)
        let planes = M3D.frustumPlanes(uniforms.viewProj)
        func draw(_ cap: Int) -> [Instance3D] {
            guard renderer.draw(scene, uniforms: &uniforms, planes: planes,
                                clear: MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1),
                                shadows: false, triangleCap: cap, snapshot: texture) else {
                XCTFail("Model draw failed")
                return []
            }
            let slot = (renderer.frame - 1) % renderer.buffers.count
            let storage = renderer.buffers[slot].contents() + SceneRenderer.uniformBytes
            let instances = storage.bindMemory(to: Instance3D.self, capacity: renderer.instanceCapacity)
            return Array(UnsafeBufferPointer(start: instances, count: renderer.stats.instances))
        }
        let all = draw(5)
        XCTAssertEqual(all.map { $0.m.columns.3.x }, [-1, 1, -1, 1, 0])
        XCTAssertEqual(all.map(\.boneOffset), [0, 2, 0, 2, 0])
        XCTAssertEqual(all.map(\.boneCount), [2, 2, 2, 2, 0])
        XCTAssertEqual(all.last.map { $0.params & 3 }, 0)
        XCTAssertEqual(renderer.stats.drawCalls, 3)
        let limited = draw(3)
        XCTAssertEqual(limited.map { $0.m.columns.3.x }, [-1, -1, 0])
        XCTAssertEqual(renderer.stats.culled, 1)
    }

    func testCompletionMetadataIncludesModelAndPlaybackModifiers() {
        let data = LoomCompletionData(libraries: [LoomStandardLibrary.g3d])
        let inScene = "Scene3D(camera: .perspective()) {\n    Mo"
        let views = LoomCompletion.complete(inScene, cursor: inScene.utf16.count, data: data).items.map(\.label)
        XCTAssertTrue(views.contains("Model"), "\(views)")

        let afterModel = "Scene3D(camera: .perspective()) {\n    Model(\"hero.usdz\")."
        let mods = LoomCompletion.complete(afterModel, cursor: afterModel.utf16.count, data: data).items.map(\.label)
        for expected in ["play", "stop", "speed", "time", "attach", "events"] {
            XCTAssertTrue(mods.contains(expected), "missing modifier \(expected)")
        }

        let g3dCode = "import g3d\non go() { g3d."
        let funcs = LoomCompletion.complete(g3dCode, cursor: g3dCode.utf16.count, data: data).items.map(\.label)
        for expected in ["play", "stop", "setSpeed", "setTime", "jointPosition", "clips", "joints"] {
            XCTAssertTrue(funcs.contains(expected), "missing g3d.\(expected)")
        }
    }
}
