import CLoomBridge
import Foundation
import LoomBridge
import LoomSIMD
import LoomCore

struct RigFootIK: Equatable {
    var feet: [String] = []
    var weight: Float = 1
    var maxStep: Float = 0.45
    var align = true
    var events = true
    var tilt: Float = 35
    var dust: UInt32?
}

struct RigLookAt: Equatable {
    var point: F3?
    var node: String?
    var joints: [String] = ["head", "neck"]
    var eyes: [String] = []
    var weight: Float = 1
    var limits = SIMD2<Float>(70, 40)
    var smoothing: Float = 0.15
}

struct RigSpring: Equatable {
    var joints: [String] = []
    var stiffness: Float = 0.6
    var damping: Float = 0.2
    var gravity = F3(0, -0.6, 0)
    var sceneWind = false
    var wind = F3.zero
}

struct RigLocomotion: Equatable {
    var walk = ""
    var run: String?
    var idle: String?
    var speeds = SIMD2<Float>(1.2, 2.8)
    var lean: Float = 1
    var leanJoint: String?
    var face = false
    var turn: Float = 10
    var blend: Float = 0.25
}

struct RigSpec: Equatable {
    var footIK: RigFootIK?
    var lookAt: RigLookAt?
    var springs: [RigSpring] = []
    var locomotion: RigLocomotion?

    static let maxFeet = 4
    static let maxChains = 8
    static let maxChainJoints = 12
    static let maxLookJoints = 4

    static func float(_ v: Value?, _ fallback: Float, _ range: ClosedRange<Float>) -> Float {
        guard let d = v?.asDouble, d.isFinite else { return fallback }
        return Float(d).clamped(range)
    }

    static func names(_ v: Value?, limit: Int) -> [String] {
        if let s = v?.asString, !s.isEmpty { return [String(s.prefix(64))] }
        return (v?.asList ?? []).prefix(limit).compactMap { $0.asString.map { String($0.prefix(64)) } }.filter { !$0.isEmpty }
    }

    static func vector(_ v: Value?) -> F3? {
        guard let l = v?.asList, l.count == 3, let x = l[0].asDouble, let y = l[1].asDouble, let z = l[2].asDouble,
              x.isFinite, y.isFinite, z.isFinite else { return nil }
        return F3(Float(x), Float(y), Float(z)).clamped(lowerBound: F3(repeating: -1e5), upperBound: F3(repeating: 1e5))
    }

    static func record(_ v: Value?, positional: String) -> LoomRecord? {
        guard let v, v != .null else { return nil }
        if case let .record(r) = v { return r }
        return LoomRecord([positional: v])
    }

    static func parse(_ r: LoomRecord) -> RigSpec? {
        var spec = RigSpec()
        if let f = record(r["footIK"], positional: "feet") {
            var ik = RigFootIK()
            ik.feet = names(f["feet"] ?? f["_0"], limit: maxFeet)
            ik.weight = float(f["weight"], 1, 0...1)
            ik.maxStep = float(f["maxStep"], 0.45, 0...5)
            if let a = f["align"] { ik.align = a.isTruthy }
            if let e = f["events"] { ik.events = e.isTruthy }
            if let d = f["dust"], d != .null, d != .bool(false) { ik.dust = SceneColor3D.packed(d, 0xFF8A_B4C9) }
            ik.tilt = float(f["tilt"], 35, 0...80)
            if !ik.feet.isEmpty { spec.footIK = ik }
        }
        if let l = record(r["lookAt"], positional: "target") {
            var look = RigLookAt()
            let target = l["target"] ?? l["_0"]
            look.point = vector(target)
            look.node = target?.asString.map { String($0.prefix(200)) }
            let joints = names(l["joints"], limit: maxLookJoints)
            if !joints.isEmpty { look.joints = joints }
            look.eyes = names(l["eyes"], limit: 2)
            look.weight = float(l["weight"], 1, 0...1)
            if let lim = l["limits"]?.asList, lim.count == 2 {
                look.limits = SIMD2(float(lim[0], 70, 0...179), float(lim[1], 40, 0...89))
            } else if l["limits"]?.asDouble != nil {
                let a = float(l["limits"], 70, 0...179)
                look.limits = SIMD2(a, min(a, 89))
            }
            look.smoothing = float(l["smoothing"], 0.15, 0...5)
            if look.point != nil || look.node != nil { spec.lookAt = look }
        }
        if let list = r["springs"]?.asList {
            #if DEBUG
            if list.count > maxChains { print("Loom3D: .springBones keeps \(maxChains) chains per model, got \(list.count); the rest are ignored") }
            #endif
            for item in list.prefix(maxChains) {
                guard let s = record(item, positional: "joints") else { continue }
                var chain = RigSpring()
                chain.joints = names(s["joints"] ?? s["_0"], limit: maxChainJoints)
                chain.stiffness = float(s["stiffness"], 0.6, 0...20)
                chain.damping = float(s["damping"], 0.2, 0...1)
                if let g = vector(s["gravity"]) {
                    chain.gravity = g.clamped(lowerBound: F3(repeating: -50), upperBound: F3(repeating: 50))
                } else if s["gravity"]?.asDouble != nil {
                    chain.gravity = F3(0, -float(s["gravity"], 0.6, -50...50), 0)
                }
                if let w = vector(s["wind"]) {
                    chain.wind = w.clamped(lowerBound: F3(repeating: -50), upperBound: F3(repeating: 50))
                } else if let w = s["wind"] {
                    chain.sceneWind = w.isTruthy
                }
                if chain.joints.count >= 2 { spec.springs.append(chain) }
            }
        }
        if let m = record(r["locomotion"], positional: "walk") {
            var loco = RigLocomotion()
            loco.walk = String((m["walk"] ?? m["_0"])?.asString?.prefix(64) ?? "")
            loco.run = m["run"]?.asString.map { String($0.prefix(64)) }
            loco.idle = m["idle"]?.asString.map { String($0.prefix(64)) }
            if let sp = m["speeds"]?.asList, sp.count == 2 {
                let walk = float(sp[0], 1.2, 0.05...100)
                loco.speeds = SIMD2(walk, max(walk + 0.05, float(sp[1], 2.8, 0.05...100)))
            } else if m["speeds"]?.asDouble != nil {
                let walk = float(m["speeds"], 1.2, 0.05...100)
                loco.speeds = SIMD2(walk, walk * 2.3)
            }
            if let lean = m["lean"], case let .record(lr) = lean {
                loco.lean = float(lr["amount"] ?? lr["_0"], 1, 0...3)
                loco.leanJoint = lr["joint"]?.asString
            } else {
                loco.lean = float(m["lean"], 1, 0...3)
            }
            if let f = m["face"] { loco.face = f.isTruthy }
            loco.turn = float(m["turn"], 10, 0.5...60)
            loco.blend = float(m["blend"], 0.25, 0...2)
            if !loco.walk.isEmpty { spec.locomotion = loco }
        }
        return spec.footIK == nil && spec.lookAt == nil && spec.springs.isEmpty && spec.locomotion == nil ? nil : spec
    }
}

extension F3 {
    func clamped(lowerBound: F3, upperBound: F3) -> F3 { simd_min(simd_max(self, lowerBound), upperBound) }
}

private extension LoomRigMatrix {
    init(_ matrix: M4) {
        self.init(columns: (.init(matrix[0]), .init(matrix[1]), .init(matrix[2]), .init(matrix[3])))
    }
}

private extension LoomRigSpring {
    init(_ spring: RigSpring) {
        self.init(stiffness: spring.stiffness, damping: spring.damping, gravity: .init(spring.gravity),
                  wind: .init(spring.wind), scene_wind: spring.sceneWind ? 1 : 0)
    }
}

private extension LoomRigOptionalFloat {
    init(_ value: Float?) { self.init(value: value ?? 0, present: value == nil ? 0 : 1) }
}

enum RigMath {
    static let identity = simd_quatf(ix: 0, iy: 0, iz: 0, r: 1)

    static func translation(_ matrix: M4) -> F3 { F3(matrix.columns.3.x, matrix.columns.3.y, matrix.columns.3.z) }

    static func point(_ matrix: M4, _ point: F3) -> F3 {
        let transformed = matrix * F4(point, 1)
        return F3(transformed.x, transformed.y, transformed.z)
    }

    static func normalized(_ value: F3, _ fallback: F3) -> F3 {
        let length = simd_length(value)
        return length > 1e-8 && length.isFinite ? value / length : fallback
    }

    static func fromTo(_ from: F3, _ to: F3) -> simd_quatf {
        simd_quatf(vector: loom_rig_from_to(.init(from), .init(to)).vector)
    }

    static func limited(_ value: simd_quatf, maxAngle: Float) -> simd_quatf {
        let angle = value.angle
        guard angle > maxAngle, angle > 1e-6 else { return value }
        return simd_slerp(identity, value, maxAngle / angle)
    }
}

struct RigNode3D {
    var instance: M4
    var position: F3
    var speed: Float?
}

final class CharacterRig3D {
    struct Leg {
        var foot: Int
        var knee: Int
        var hip: Int
        var name: String
        var offset: Float = 0
        var normal = F3(0, 1, 0)
        var ankle: Float = 0
        var contact = true
        var settled = false
    }

    struct Chain {
        var joints: [Int]
        var axes: [F3]
        var lengths: [Float]
        var tails: [F3] = []
        var previous: [F3] = []
        var rootWorld = F3.zero
        var spec: RigSpring
        var source: Int
    }

    struct GroundHit {
        var height: Float
        var normal: F3
    }

    private(set) var spec: RigSpec
    private var boundAsset: ObjectIdentifier?
    private weak var playbackPlayer: AnimationPlayer3D?
    private var object: LoomBridgeObject?
    private var springSources: [Int] = []
    private(set) var legs: [Leg] = []
    private var boundChains: [Chain] = []
    private var pelvisOffset: Float = 0
    private var lookYaw: Float = 0
    private var lookPitch: Float = 0
    private var lookWeight: Float = 0
    private var springClock: Float = 0

    private(set) var velocity = F3.zero
    private(set) var speed: Float = 0
    private(set) var moving = false
    private(set) var heading: Float = 0
    private(set) var yawOffset: Float = 0
    private var walkClip = -1
    private var runClip = -1
    private var idleClip = -1

    private var poseOutput: [LoomRigPose] = []
    private var globalOutput: [LoomRigMatrix] = []
    private var hitInput: [LoomRigHit] = []

    var instance = M4(diagonal: F4(1, 1, 1, 1))
    var inverse: M4 { instance.inverse }
    var pendingDt: Float = 0
    var time: Float = 0
    var sceneWind = F3.zero
    var lookTarget: F3?
    var probe: ((_ x: Float, _ z: Float, _ top: Float, _ bottom: Float) -> GroundHit?)?
    private(set) var active = false
    var footsteps: [F3] = []

    init(spec: RigSpec) { self.spec = spec }

    var chains: [Chain] {
        var states = [LoomRigChain](repeating: .init(), count: RigSpec.maxChains)
        guard let object, object.use({ loom_rig_chains($0, &states, states.count) }) == LOOM_BRIDGE_DONE else { return boundChains }
        return zip(boundChains, states).map { bound, state in
            var chain = bound
            let l = state.links
            let links = [l.0, l.1, l.2, l.3, l.4, l.5, l.6, l.7, l.8, l.9, l.10].prefix(Int(state.link_count))
            chain.rootWorld = state.root.vector
            chain.tails = links.map(\.tail.vector)
            chain.previous = links.map(\.previous.vector)
            return chain
        }
    }

    func update(spec next: RigSpec) {
        guard next != spec else { return }
        let springsChanged = next.springs != spec.springs
        let rebind = next.footIK?.feet != spec.footIK?.feet || next.lookAt?.joints != spec.lookAt?.joints || next.lookAt?.eyes != spec.lookAt?.eyes
            || next.springs.map(\.joints) != spec.springs.map(\.joints) || next.locomotion?.walk != spec.locomotion?.walk
            || next.locomotion?.run != spec.locomotion?.run || next.locomotion?.idle != spec.locomotion?.idle || next.locomotion?.leanJoint != spec.locomotion?.leanJoint
        spec = next
        if rebind {
            boundAsset = nil
        } else if springsChanged, boundAsset != nil, let object {
            let springs = springSources.map { LoomRigSpring(next.springs[$0]) }
            if withExtendedLifetime(object, { loom_rig_update_springs(object.id, springs, springs.count) == LOOM_BRIDGE_DONE }) {
                for i in boundChains.indices { boundChains[i].spec = next.springs[boundChains[i].source] }
            }
        }
    }

    func bind(_ asset: Model3DAsset) {
        let id = ObjectIdentifier(asset)
        guard boundAsset != id else { return }
        boundAsset = nil
        legs = []
        boundChains = []
        springSources = []
        walkClip = -1
        runClip = -1
        idleClip = -1

        let skeleton = asset.skeleton
        let joints = skeleton?.joints ?? []
        func named(_ name: String) -> Int? { skeleton?.jointIndex(named: name) }
        func parent(_ j: Int) -> Int { joints.indices.contains(j) ? joints[j].parentIndex : -1 }
        if let ik = spec.footIK {
            for name in ik.feet.prefix(RigSpec.maxFeet) {
                guard let foot = named(name) else { continue }
                let knee = parent(foot), hip = parent(knee)
                guard knee >= 0, hip >= 0 else { continue }
                legs.append(Leg(foot: foot, knee: knee, hip: hip, name: joints[foot].name))
            }
        }
        let pelvisFromLeg = legs.first.map { parent($0.hip) } ?? -1
        let pelvis = pelvisFromLeg >= 0 ? pelvisFromLeg :
            (["hips", "pelvis", "Hips", "Pelvis", "mixamorig:Hips"].lazy.compactMap(named).first ?? skeleton?.order.first ?? -1)
        var root = pelvis
        while parent(root) >= 0 { root = parent(root) }
        var lean = -1
        if let loco = spec.locomotion, skeleton != nil {
            walkClip = asset.clipIndexByName[loco.walk] ?? -1
            runClip = loco.run.flatMap { asset.clipIndexByName[$0] } ?? -1
            idleClip = loco.idle.flatMap { asset.clipIndexByName[$0] } ?? -1
            let spine = ["spine_1", "spine", "spine1", "Spine", "chest", "torso", "mixamorig:Spine"]
            lean = loco.leanJoint.flatMap(named) ?? spine.lazy.compactMap(named).first ?? pelvis
        }
        let look = spec.lookAt?.joints.prefix(RigSpec.maxLookJoints).reversed().compactMap(named) ?? []
        let eyes = spec.lookAt?.eyes.prefix(2).compactMap(named) ?? []
        var paths: [[Int]] = []
        for (source, spring) in spec.springs.prefix(RigSpec.maxChains).enumerated() {
            var path: [Int] = []
            for name in spring.joints.prefix(RigSpec.maxChainJoints) {
                guard let j = named(name) else { break }
                if let last = path.last, parent(j) != last { break }
                path.append(j)
            }
            if path.count >= 2 {
                paths.append(path)
                springSources.append(source)
            }
        }
        let binding = LoomRigBinding(pelvis: Int32(pelvis), root: Int32(root), lean_joint: Int32(lean),
                                     foot_count: UInt32(legs.count), look_count: UInt32(look.count), eye_count: UInt32(eyes.count))
        let encodedJoints = joints.map { joint in
            LoomRigJoint(parent: Int32(joint.parentIndex),
                         pose: .init(translation: .init(joint.bindTranslation), rotation: .init(joint.bindRotation), scale: .init(joint.bindScale)))
        }
        let indices = legs.map { UInt32($0.foot) } + look.map(UInt32.init) + eyes.map(UInt32.init) + paths.flatMap { $0.map(UInt32.init) }
        let springs = zip(paths, springSources).map { path, source in
            LoomRigSpringInput(joint_count: UInt32(path.count), spring: .init(spec.springs[source]))
        }
        let didBind: Bool
        if let object {
            didBind = withExtendedLifetime(object) {
                loom_rig_rebind(object.id, binding, encodedJoints, encodedJoints.count, indices, indices.count, springs, springs.count)
            } == LOOM_BRIDGE_DONE
        } else {
            let answer = loom_rig_make(binding, encodedJoints, encodedJoints.count, indices, indices.count, springs, springs.count)
            object = try? LoomBridgeObject(answer)
            didBind = object != nil
        }
        guard didBind, let object, readBindings(object) else {
            legs = []
            pendingDt = 0
            active = false
            return
        }
        pelvisOffset = 0
        springClock = 0
        poseOutput = [LoomRigPose](repeating: .init(), count: joints.count)
        globalOutput = [LoomRigMatrix](repeating: .init(), count: joints.count)
        boundAsset = id
    }

    private func readBindings(_ object: LoomBridgeObject) -> Bool {
        var bindings = [LoomRigSpringBinding](repeating: .init(), count: RigSpec.maxChains)
        let state = withExtendedLifetime(object) { loom_rig_spring_bindings(object.id, &bindings, bindings.count) }
        guard state == LOOM_BRIDGE_DONE else { return false }
        for binding in bindings where binding.link_count > 0 {
            let source = springSources[Int(binding.source)]
            let l = binding.links
            let links = Array([l.0, l.1, l.2, l.3, l.4, l.5, l.6, l.7, l.8, l.9, l.10].prefix(Int(binding.link_count)))
            boundChains.append(Chain(joints: links.map { Int($0.joint) } + [Int(binding.end)], axes: links.map { $0.axis.vector },
                                     lengths: links.map(\.length), spec: spec.springs[source], source: source))
        }
        return true
    }

    func step(node: RigNode3D, player: AnimationPlayer3D, dt: Float, docClip: String?) {
        bind(player.asset)
        instance = node.instance
        if let object, boundAsset == ObjectIdentifier(player.asset) {
            pendingDt += dt
            stepLocomotion(object, node: node, player: player, dt: dt, docClip: docClip)
        }
        player.markPoseDirty()
        player.evaluatePose()
    }

    func releaseLocomotion(speed: Float?, player: AnimationPlayer3D) {
        guard let object, playbackPlayer === player else { return }
        let playback = withExtendedLifetime(object) { loom_rig_release_locomotion(object.id, .init(speed)) }
        updatePlayback(playback, player: player)
    }

    private func stepLocomotion(_ object: LoomBridgeObject, node: RigNode3D, player: AnimationPlayer3D, dt: Float, docClip: String?) {
        let loco = spec.locomotion
        let managed = docClip == nil || docClip == loco?.walk || docClip == loco?.run || docClip == loco?.idle
        let input = LoomRigLocomotion(position: .init(node.position), instance: .init(instance), dt: dt,
                                      walk_speed: loco?.speeds.x ?? 0, run_speed: loco?.speeds.y ?? 0,
                                      lean: loco?.lean ?? 0, turn: loco?.turn ?? 0, playback_speed: .init(node.speed),
                                      walk_duration: .init(walkClip >= 0 ? player.asset.clips[walkClip].duration : nil),
                                      run_duration: .init(runClip >= 0 ? player.asset.clips[runClip].duration : nil),
                                      enabled: loco == nil ? 0 : 1, face: loco?.face == true ? 1 : 0,
                                      managed: managed ? 1 : 0, idle_available: idleClip >= 0 ? 1 : 0)
        let output = withExtendedLifetime(object) { loom_rig_step_locomotion(object.id, input) }
        guard output.state == LOOM_BRIDGE_DONE else { return }
        velocity = output.velocity.vector
        speed = output.speed
        moving = output.moving != 0
        heading = output.heading
        yawOffset = output.yaw_offset
        if output.playback.changed != 0 { playbackPlayer = player }
        updatePlayback(output.playback, player: player)
    }

    private func updatePlayback(_ playback: LoomRigPlayback, player: AnimationPlayer3D) {
        guard playback.changed != 0 else { return }
        if playback.walk != 0 {
            if player.clipIndex != walkClip || !player.playing, let loco = spec.locomotion {
                player.play(clip: loco.walk, loop: true, blend: loco.blend)
            }
            player.setLocomotionBlend(clip: runClip, weight: playback.run_weight)
        } else {
            player.setLocomotionBlend(clip: -1, weight: 0)
            if playback.idle != 0, player.clipIndex != idleClip, let idle = spec.locomotion?.idle {
                player.play(clip: idle, loop: true, blend: spec.locomotion?.blend ?? 0)
            }
        }
        player.setSpeed(playback.speed)
    }

    @discardableResult
    func apply(to player: AnimationPlayer3D) -> Bool {
        guard player.asset.skeleton != nil, boundAsset == ObjectIdentifier(player.asset) else { return false }
        let dt = pendingDt
        pendingDt = 0
        guard let object else { return false }
        let frame = preparePose(dt: dt)
        let result: LoomRigResult
        if let probe, !legs.isEmpty, (spec.footIK?.weight ?? 0) > 0 {
            let output = withExtendedLifetime(object) { loom_rig_prepare(object.id, frame, player.local, player.local.count) }
            guard output.state == LOOM_BRIDGE_DONE else { return false }
            let q = output.queries
            hitInput.removeAll(keepingCapacity: true)
            for query in [q.0, q.1, q.2, q.3].prefix(Int(output.count)) {
                let hit = probe(query.x, query.z, query.top, query.bottom)
                hitInput.append(LoomRigHit(height: hit?.height ?? 0, normal: .init(hit?.normal ?? .zero), present: hit == nil ? 0 : 1))
            }
            result = withExtendedLifetime(object) { loom_rig_finish(object.id, hitInput, hitInput.count, &poseOutput, poseOutput.count) }
        } else {
            result = withExtendedLifetime(object) { loom_rig_apply(object.id, frame, player.local, player.local.count, &poseOutput, poseOutput.count) }
        }
        guard result.state == LOOM_BRIDGE_DONE else { return false }
        readPose(result, player, dt: dt)
        return object.use { loom_rig_globals($0, &globalOutput, globalOutput.count) == LOOM_BRIDGE_DONE && player.readGlobals(globalOutput) }
    }

    private func preparePose(dt: Float) -> LoomRigFrame {
        let ik = spec.footIK
        let look = spec.lookAt
        return LoomRigFrame(instance: .init(instance), dt: dt, time: time, scene_wind: .init(sceneWind),
                            look_target: .init(lookTarget ?? .zero),
                            foot_ik: .init(weight: ik?.weight ?? 0, max_step: ik?.maxStep ?? 0, tilt: ik?.tilt ?? 0,
                                           enabled: ik == nil ? 0 : 1, align: ik?.align == true ? 1 : 0,
                                           track_contact: ik?.events == true || ik?.dust != nil ? 1 : 0),
                            look: .init(weight: look?.weight ?? 0, smoothing: look?.smoothing ?? 0,
                                        yaw_limit: look?.limits.x ?? 0, pitch_limit: look?.limits.y ?? 0, enabled: look == nil ? 0 : 1),
                            has_look_target: lookTarget == nil ? 0 : 1)
    }

    private func readPose(_ result: LoomRigResult, _ player: AnimationPlayer3D, dt: Float) {
        active = result.active != 0
        pelvisOffset = result.pelvis_offset
        lookYaw = result.look_yaw
        lookPitch = result.look_pitch
        lookWeight = result.look_weight
        springClock = result.spring_clock
        let l = result.legs
        for (i, leg) in zip(legs.indices, [l.0, l.1, l.2, l.3]) {
            legs[i].offset = leg.offset
            legs[i].normal = leg.normal.vector
            legs[i].ankle = leg.ankle
            legs[i].contact = leg.contact != 0
            legs[i].settled = leg.settled != 0
            if moving, dt > 0, leg.has_landed != 0, let ik = spec.footIK {
                if ik.events, player.pendingEvents.count < 16 { player.pendingEvents.append(("footstep", legs[i].name)) }
                if ik.dust != nil, footsteps.count < 8 { footsteps.append(leg.landed.vector) }
            }
        }
        swap(&player.local, &poseOutput)
    }
}
