@testable import Loom3D
import LoomCore
import LoomModelPayload
import LoomSIMD
import XCTest

final class ModelRigTests: XCTestCase {
    private func character(_ spec: RigSpec) throws -> (AnimationPlayer3D, CharacterRig3D) {
        let player = AnimationPlayer3D(asset: try Model3DAsset(id: "rig", payload: DemoRig3D.payload()))
        let rig = CharacterRig3D(spec: spec)
        player.rig = rig
        return (player, rig)
    }

    private func node(at position: F3 = .zero, speed: Float? = nil) -> RigNode3D {
        var instance = M4(diagonal: F4(1, 1, 1, 1))
        instance.columns.3 = F4(position, 1)
        return RigNode3D(instance: instance, position: position, speed: speed)
    }

    private func pose(_ player: AnimationPlayer3D, _ joint: String) throws -> M4 {
        let index = try XCTUnwrap(player.asset.skeleton?.jointIndex(named: joint))
        return player.globalPose[index]
    }

    private func height(_ player: AnimationPlayer3D, _ joint: String) throws -> Float { try pose(player, joint).columns.3.y }

    func testModelBuildsItsSkeletonClipsAndBounds() throws {
        let asset = try Model3DAsset(id: "rig", payload: DemoRig3D.payload())
        XCTAssertEqual(asset.skeleton?.joints.count, 26)
        XCTAssertEqual(asset.clips.map(\.name).sorted(), ["breathe", "idle", "jog", "walk"])
        XCTAssertEqual(asset.submeshes.count, 4)
        XCTAssertTrue(asset.submeshes.allSatisfy { $0.isSkinned && $0.triangles * 3 == $0.indices.count })
        XCTAssertThrowsError(try Model3DAsset(id: "broken", data: Data([1, 2, 3])))
    }

    private func box(_ points: [F3]) -> [F3] {
        var lo = F3(repeating: .greatestFiniteMagnitude), hi = F3(repeating: -.greatestFiniteMagnitude)
        for point in points { (lo, hi) = (simd_min(lo, point), simd_max(hi, point)) }
        return [lo, hi]
    }

    func testBoundsOfASkinnedModelMatchItsVertices() throws {
        var seed: UInt32 = 182
        func next(_ limit: Int) -> Int {
            seed = seed &* 1_664_525 &+ 1_013_904_223
            return Int(seed >> 16) % limit
        }
        let shares: [[Float]] = [[1, 0, 0, 0], [0.4, 0.6, 0, 0], [0.2, 0.3, 0.5, 0], [0.1, 0.2, 0.3, 0.4]]
        var points: [F3] = [], positions: [Float] = [], weights: [Float] = [], joints: [UInt16] = [], strongest: [Int] = [], held: [[F3]] = [[], [], [], []]
        for i in 0 ..< 80 {
            let point = F3(Float(next(400) - 200) / 8, Float(next(400) - 200) / 8, Float(next(400) - 200) / 8), turn = next(4)
            points.append(point)
            positions += [point.x, point.y, point.z]
            weights += shares[i % 4]
            for k in 0 ..< 4 {
                let bone = (k + turn) % 4
                joints.append(UInt16(bone))
                if k <= i % 4 { held[bone].append(point) }
            }
            strongest.append((i % 4 + turn) % 4)
        }
        var indices: [UInt32] = [], owned: [[UInt32]] = [[], [], [], []]
        for _ in 0 ..< 60 {
            let first = next(80)
            let triangle: [UInt32] = [UInt32(first), UInt32(next(80)), UInt32(next(80))]
            indices += triangle
            owned[strongest[first]] += triangle
        }
        let origins: [F3] = [F3(0, 0, 0), F3(1, 0, 0), F3(0, 2, 0), F3(0, 0, -3)]
        var skeleton: [ModelPreviewPayload.Joint] = []
        for (i, origin) in origins.enumerated() {
            var inverse = M3D.identity
            inverse.columns.3 = F4(-origin, 1)
            skeleton.append(.init(name: "j\(i)", parentIndex: -1, bindTranslation: origin, inverseBindMatrix: inverse))
        }
        let mesh = ModelPreviewPayload.Mesh(positions: positions, normals: [], texcoords: [], indices: indices, material: -1, jointIndices: joints, jointWeights: weights)
        let asset = try Model3DAsset(id: "bounds", payload: .init(
            meshes: [mesh], materials: [], textures: [], skeleton: .init(joints: skeleton),
            animations: [.init(name: "still", duration: 1, tracks: [])]
        ))
        let built = asset.submeshes[0]
        XCTAssertEqual([built.lo, built.hi], box(points))
        var reach = points
        for (joint, origin) in origins.enumerated() {
            let rank = Int(asset.jointRank[joint])
            let range = Int(built.rankOffsets[rank]) * 3 ..< Int(built.rankOffsets[rank + 1]) * 3
            XCTAssertEqual(Array(built.indices[range]), owned[joint])
            XCTAssertEqual([built.rankBounds[rank * 2], built.rankBounds[rank * 2 + 1]], box(owned[joint].map { points[Int($0)] }))
            var radius: Float = 0
            for point in held[joint] { radius = max(radius, simd_length(point - origin)) }
            reach += [origin - F3(repeating: radius), origin + F3(repeating: radius)]
        }
        XCTAssertEqual([asset.lo, asset.hi], box(reach))
    }

    func testAModelWithAPositionOutOfRangeIsRefused() throws {
        let limit = ModelPreviewPayload.maxPositionMagnitude
        for cards: [Float] in [[], [0.5, 0, 0, 0.5, 0, 0]] {
            for axis in 0 ..< 3 {
                for (value, accepted) in [(limit, true), (-limit, true), (limit.nextUp, false), (-limit.nextUp, false)] {
                    var positions: [Float] = [0, 0, 0, 1, 0, 0, 0, 1, 0]
                    positions[axis] = value
                    let mesh = ModelPreviewPayload.Mesh(positions: positions, normals: [], texcoords: [], indices: [0, 1, 2], material: -1, cards: cards)
                    let asset = try? Model3DAsset(id: "far", payload: .init(meshes: [mesh], materials: [], textures: []))
                    XCTAssertEqual(asset != nil, accepted, "\(value) \(axis)")
                }
            }
        }
    }

    private func trianglePlayer(
        positions: [Float] = [-1, -1, 0, 1, -1, 0, 1, 1, 0],
        joints: [ModelPreviewPayload.Joint], indices: [UInt16], weights: [Float],
        tracks: [ModelPreviewPayload.AnimationTrack], cards: [Float] = []
    ) throws -> AnimationPlayer3D {
        let mesh = ModelPreviewPayload.Mesh(
            positions: positions, normals: [], texcoords: [], indices: [0, 1, 2], material: -1,
            jointIndices: indices + indices + indices, jointWeights: weights + weights + weights, cards: cards
        )
        let asset = try Model3DAsset(id: "triangle", payload: .init(
            meshes: [mesh], materials: [], textures: [], skeleton: .init(joints: joints),
            animations: [.init(name: "move", duration: 1, tracks: tracks)]
        ))
        return AnimationPlayer3D(asset: asset)
    }

    private func trianglePositions(_ player: AnimationPlayer3D) -> [F3] {
        player.asset.submeshes[0].vertices.map { v in
            AnimationPlayer3D.skinPoint(
                F3(v.px, v.py, v.pz), normal: F3(0, 0, 1),
                joints: .init(v.j0, v.j1, v.j2, v.j3), weights: F4(v.w0, v.w1, v.w2, v.w3),
                skinMatrices: player.skinMatrices
            ).position
        }
    }

    func testSkinStartsInTheBindPoseBeforeAClipPlays() throws {
        var inverseBind = M3D.identity
        inverseBind.columns.3.x = -5
        let player = try trianglePlayer(
            positions: [4, -1, 0, 6, -1, 0, 6, 1, 0],
            joints: [
                .init(name: "root", parentIndex: -1, bindTranslation: F3(5, 0, 0)),
                .init(name: "part", parentIndex: 0, bindScale: .zero, inverseBindMatrix: inverseBind),
            ],
            indices: [1, 0, 0, 0], weights: [1, 0, 0, 0],
            tracks: [.init(jointIndex: 1, times: [0, 1], scales: [0, 0, 0, 1, 1, 1])]
        )
        XCTAssertEqual(trianglePositions(player), Array(repeating: F3(5, 0, 0), count: 3))
        let collapsed = try XCTUnwrap(player.asset.posedBounds(player.skinMatrices, hidden: []))
        XCTAssertEqual(collapsed.0, collapsed.1)
        player.play(clip: "move", loop: false, startTime: 1)
        player.evaluatePose()
        XCTAssertEqual(trianglePositions(player), [F3(4, -1, 0), F3(6, -1, 0), F3(6, 1, 0)])
    }

    func testAnimatedBoundsDoNotDependOnTheBindScale() throws {
        func player(_ scale: F3) throws -> AnimationPlayer3D {
            try trianglePlayer(
                joints: [.init(name: "moving", parentIndex: -1, bindScale: scale,
                               inverseBindMatrix: M4(diagonal: F4(1 / scale.x, 1 / scale.y, 1 / scale.z, 1)))],
                indices: [0, 0, 0, 0], weights: [1, 0, 0, 0],
                tracks: [.init(jointIndex: 0, times: [0, 1], translations: [0, 0, 0, 10, 0, 0])]
            )
        }
        let reference = try player(F3(repeating: 1)).asset
        for scale in [F3(repeating: 0.01), F3(repeating: 100), F3(-2, 0.25, 4)] {
            let scaled = try player(scale)
            XCTAssertLessThan(simd_length(scaled.asset.lo - reference.lo), 0.001)
            XCTAssertLessThan(simd_length(scaled.asset.hi - reference.hi), 0.001)
            scaled.play(clip: "move", loop: false, startTime: 1)
            scaled.evaluatePose()
            let vertex = trianglePositions(scaled)[1]
            XCTAssertEqual(vertex.x, 11, accuracy: 0.001)
            XCTAssertGreaterThanOrEqual(scaled.asset.hi.x + 0.001, vertex.x)
        }
    }

    func testAnimatedBoundsContainMixedSkinWeights() throws {
        let player = try trianglePlayer(
            joints: [.init(name: "base", parentIndex: -1), .init(name: "accent", parentIndex: 0)],
            indices: [0, 1, 0, 0], weights: [0.995, 0.005, 0, 0],
            tracks: [.init(jointIndex: 1, times: [0, 1], scales: [1, 1, 1, 500, -30, 2])]
        )
        player.play(clip: "move", loop: false)
        for t in [Float(0), 0.5, 1] {
            player.setTime(t)
            player.evaluatePose()
            for position in trianglePositions(player) {
                for axis in 0 ..< 3 {
                    XCTAssertGreaterThanOrEqual(position[axis] + 0.001, player.asset.lo[axis])
                    XCTAssertLessThanOrEqual(position[axis] - 0.001, player.asset.hi[axis])
                }
            }
        }
    }

    func testAnimatedBoundsSkipUnusedJointsButKeepPointInfluences() throws {
        let player = try trianglePlayer(
            positions: Array(repeating: 0, count: 9),
            joints: [
                .init(name: "parent", parentIndex: -1, bindTranslation: F3(100, 0, 0)),
                .init(name: "child", parentIndex: 0, bindTranslation: F3(-100, 0, 0)),
            ],
            indices: [1, 0, 0, 0], weights: [1, 0, 0, 0],
            tracks: [.init(jointIndex: 1, times: [0, 1], translations: [-100, 0, 0, -90, 0, 0])]
        )
        player.play(clip: "move", loop: false, startTime: 1)
        player.evaluatePose()
        XCTAssertEqual(trianglePositions(player), Array(repeating: F3(10, 0, 0), count: 3))
        XCTAssertEqual(player.asset.lo, .zero)
        XCTAssertEqual(player.asset.hi, F3(10, 0, 0))
    }

    func testAnimatedBoundsContainAcceptedSkinWeightTotals() throws {
        for origin: Float in [-1000, 1000] {
            var inverseBind = M4(diagonal: F4(0.01, 0.01, 0.01, 1))
            inverseBind.columns.3.x = -origin / 100
            for weight: Float in [0.99, 1.01] {
                let player = try trianglePlayer(
                    positions: [origin - 1, -1, 0, origin + 1, -1, 0, origin + 1, 1, 0],
                    joints: [.init(name: "moving", parentIndex: -1, bindTranslation: F3(origin, 0, 0),
                                   bindScale: F3(repeating: 100), inverseBindMatrix: inverseBind)],
                    indices: [0, 0, 0, 0], weights: [weight, 0, 0, 0],
                    tracks: [.init(jointIndex: 0, times: [0, 1], translations: [origin, 0, 0, origin + 10, 0, 0])]
                )
                player.play(clip: "move", loop: false)
                for time: Float in [0, 1] {
                    player.setTime(time)
                    player.evaluatePose()
                    let points = trianglePositions(player)
                    XCTAssertEqual(points[1].x, (origin + 1 + 10 * time) * weight, accuracy: 0.001)
                    XCTAssertGreaterThanOrEqual(points[0].x + 0.001, player.asset.lo.x)
                    XCTAssertLessThanOrEqual(points[1].x - 0.001, player.asset.hi.x)
                }
            }
        }
        let mesh = ModelPreviewPayload.Mesh(
            positions: [-1, -1, 0, 1, -1, 0, 1, 1, 0], normals: [], texcoords: [], indices: [0, 1, 2], material: -1
        )
        let asset = try Model3DAsset(id: "static", payload: .init(meshes: [mesh], materials: [], textures: []))
        XCTAssertEqual(asset.lo, F3(-1, -1, 0))
        XCTAssertEqual(asset.hi, F3(1, 1, 0))
    }

    func testAnimatedBoundsKeepTheReachOfSkinnedCards() throws {
        let player = try trianglePlayer(
            joints: [.init(name: "moving", parentIndex: -1, bindScale: F3(repeating: 100),
                           inverseBindMatrix: M4(diagonal: F4(0.01, 0.01, 0.01, 1)))],
            indices: [0, 0, 0, 0], weights: [1, 0, 0, 0],
            tracks: [.init(jointIndex: 0, times: [0, 1], translations: [0, 0, 0, 100, 0, 0])],
            cards: [0, 0, 3, 4, 0, 0]
        )
        player.play(clip: "move", loop: false, startTime: 1)
        player.evaluatePose()
        let position = trianglePositions(player)[1]
        let packed = player.asset.submeshes[0].vertices[1].pad0
        let dx = Float(Int16(truncatingIfNeeded: packed)) / 1024
        let dy = Float(Int16(truncatingIfNeeded: packed >> 16)) / 1024
        XCTAssertEqual(position.x, 101, accuracy: 0.001)
        XCTAssertEqual(F3(dx, dy, 0), F3(3, 4, 0))
        let right = F3(0.6, -0.8, 0), up = F3(0.8, 0.6, 0)
        for scale in [F3(repeating: 1), F3(2, 0.25, 3), F3(2, 0, 1)] {
            let world = M3D.transformBounds(M4(diagonal: F4(scale, 1)), player.asset.lo, player.asset.hi)
            let corner = position * scale + (right * dx + up * dy) * abs(scale.x)
            XCTAssertLessThanOrEqual(corner.x, world.1.x)
        }
    }

    func testMaterialNamesDropTheirCopyNumber() {
        XCTAssertEqual(ModelMaterial3D.key("Skin.001"), "skin")
        XCTAssertEqual(ModelMaterial3D.key(" Leather.12 "), "leather")
        XCTAssertEqual(ModelMaterial3D.key("v1.5a"), "v1.5a")
        XCTAssertEqual(ModelMaterial3D.key("stone."), "stone.")
    }

    func testUploadReleasesTheVertices() throws {
        final class Upload: ModelUpload3D {}
        let mesh = try XCTUnwrap(Model3DAsset(id: "rig", payload: DemoRig3D.payload()).submeshes.first)
        XCTAssertFalse(mesh.vertices.isEmpty)
        mesh.upload = Upload()
        XCTAssertTrue(mesh.vertices.isEmpty && mesh.indices.isEmpty)
        XCTAssertGreaterThan(mesh.triangles, 0)
    }

    func testGeneratedNormalsFollowSmallTriangles() throws {
        for edge: Float in [1, 0.0005, 0.000001] {
            let mesh = ModelPreviewPayload.Mesh(positions: [0, 0, 0, 0, edge, 0, 0, 0, edge], normals: [], texcoords: [], indices: [0, 1, 2], material: -1)
            let asset = try Model3DAsset(id: "small", payload: ModelPreviewPayload(meshes: [mesh], materials: [], textures: []))
            for v in asset.submeshes[0].vertices {
                XCTAssertEqual(simd_distance(F3(v.nx, v.ny, v.nz), F3(1, 0, 0)), 0, accuracy: 1e-5, "\(edge)")
            }
        }
        for back: [UInt32] in [[0, 2, 1], [2, 1, 0], [1, 0, 2]] {
            let mesh = ModelPreviewPayload.Mesh(positions: [0.1, 0.2, 0.3, 1.7, 0.4, 0.9, 0.3, 1.1, 0.6], normals: [], texcoords: [], indices: [0, 1, 2] + back, material: -1)
            let asset = try Model3DAsset(id: "folded", payload: ModelPreviewPayload(meshes: [mesh], materials: [], textures: []))
            for v in asset.submeshes[0].vertices {
                XCTAssertEqual(F3(v.nx, v.ny, v.nz), F3(0, 1, 0), "\(back)")
            }
        }
    }

    func testFeetStandOnTheGroundUnderEachOfThem() throws {
        var spec = RigSpec()
        spec.footIK = RigFootIK(feet: ["foot_L", "foot_R"])
        let (player, rig) = try character(spec)
        player.play(clip: "idle", speed: 0)
        rig.probe = { x, _, _, _ in .init(height: x > 0 ? 0.2 : 0, normal: F3(0, 1, 0)) }
        rig.step(node: node(speed: 0), player: player, dt: 0, docClip: "idle")
        XCTAssertEqual(try height(player, "foot_L"), 0.2 + DemoRig3D.ankleHeight, accuracy: 0.01)
        XCTAssertEqual(try height(player, "foot_R"), DemoRig3D.ankleHeight, accuracy: 0.01)
        let hip = try pose(player, "thigh_L").columns.3, knee = try pose(player, "shin_L").columns.3
        XCTAssertEqual(simd_length(knee - hip), simd_length(F3(0, 0.42, -0.01)), accuracy: 1e-3)
        XCTAssertGreaterThan(knee.z, 0.02)
    }

    func testHeadTurnsToTheTargetAndStopsAtItsLimit() throws {
        func yaw(_ target: F3) throws -> Float {
            var spec = RigSpec()
            spec.lookAt = RigLookAt(point: target, joints: ["head", "neck", "spine_3"], smoothing: 0)
            let (player, rig) = try character(spec)
            player.play(clip: "idle", speed: 0)
            rig.lookTarget = target
            rig.step(node: node(speed: 0), player: player, dt: 0, docClip: "idle")
            let forward = try pose(player, "head").columns.2
            return atan2(forward.x, forward.z) * 180 / .pi
        }
        XCTAssertEqual(try yaw(F3(1.73, 1.65, 3)), 30, accuracy: 2)
        XCTAssertEqual(try yaw(F3(5, 1.65, 0.01)), 70, accuracy: 2)
    }

    func testLocomotionPicksTheClipFromTheMeasuredSpeed() throws {
        func run(at speed: Float) throws -> AnimationPlayer3D {
            var spec = RigSpec()
            spec.locomotion = RigLocomotion(walk: "walk", run: "jog", idle: "idle")
            let (player, rig) = try character(spec)
            for frame in 0 ..< 120 {
                rig.step(node: node(at: F3(0, 0, Float(frame) / 60 * speed)), player: player, dt: 1 / 60, docClip: nil)
                player.advance(dt: 1 / 60)
            }
            XCTAssertEqual(rig.speed, speed, accuracy: 0.05)
            return player
        }
        XCTAssertEqual(try run(at: 0).clipName, "idle")
        let walk = try run(at: DemoRig3D.walkSpeed)
        XCTAssertEqual(walk.clipName, "walk")
        XCTAssertEqual(walk.speed, 1, accuracy: 0.05)
    }

    func testSpringChainKeepsItsBoneLengths() throws {
        let scarf = [F3(0, 1.46, -0.1), F3(0, 1.34, -0.13), F3(0, 1.22, -0.15), F3(0, 1.1, -0.16), F3(0, 0.98, -0.17)]
        var spec = RigSpec()
        spec.springs = [RigSpring(joints: (1 ... 5).map { "scarf_\($0)" }, wind: F3(4, 0, 1))]
        let (player, rig) = try character(spec)
        player.play(clip: "idle")
        for frame in 0 ..< 90 {
            rig.step(node: node(at: F3(sin(Float(frame) / 9), 0, 0)), player: player, dt: 1 / 60, docClip: "idle")
            for link in 1 ..< 5 {
                let a = try pose(player, "scarf_\(link)").columns.3, b = try pose(player, "scarf_\(link + 1)").columns.3
                let bound = scarf[link] - scarf[link - 1]
                XCTAssertEqual(simd_length(b - a), simd_length(bound), accuracy: 1e-3)
            }
        }
    }

    func testTransformsUndoThemselves() {
        let transform = M3D.trs(F3(1, 2, 3), F3(0, 90, 0), F3(2, 1, 1))
        let corner = transform * F4(0.5, 0.5, 0.5, 1)
        for (actual, expected) in zip([corner.x, corner.y, corner.z], [Float(1.5), 2.5, 2]) { XCTAssertEqual(actual, expected, accuracy: 1e-5) }
        let back = transform.inverse * corner
        for (actual, expected) in zip([back.x, back.y, back.z, back.w], [Float(0.5), 0.5, 0.5, 1]) { XCTAssertEqual(actual, expected, accuracy: 1e-5) }
    }
}
