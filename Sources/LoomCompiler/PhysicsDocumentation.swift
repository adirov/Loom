import Foundation
import LoomCore

#if !LOOM_NO_SWIFT_ENGINE
extension Codegen {

    func validateFields(_ expression: ExprAST, _ loc: Location) throws {
        guard case let .list(items) = expression else { return }
        for item in items {
            guard case let .record(values) = item,
                  let name = values.first(where: { $0.0 == "case" }),
                  case let .literal(.string(kind)) = name.1 else { continue }
            guard LoomSyntax.fieldKinds.contains(kind) else {
                throw error("unknown physics field .\(kind) (\(LoomSyntax.fieldKinds.sorted().joined(separator: ", ")))", loc)
            }
            for (label, _) in values where label != "case" && !LoomSyntax.fieldLabels.contains(label) {
                throw error("unknown physics field argument \(label) (\(LoomSyntax.fieldLabels.sorted().joined(separator: ", ")))", loc)
            }
        }
    }
}
#endif

extension LoomDocCatalog {
    private static let descriptions: [String: (String, String)] = [
        "pressure": ("number", "Target area or enclosed volume as a multiple of rest size. Default 1."),
        "compressibility": ("number", "Gas compliance. Larger values allow greater deformation under load."),
        "minArea": ("number", "Minimum attempted area, expressed as a fraction of the starting area."),
        "minVolume": ("number", "Minimum attempted volume, expressed as a fraction of the starting volume."),
        "stiffness": ("number", "Strength of the distance and shape correction, from 0.05 to 1."),
        "particles": ("int", "Maximum particle count for this body, up to 96."),
        "tear": ("number", "Tear an edge at this multiple of its rest length. Values at or below 1 disable tearing."),
        "pinned": ("bool", "Pin the first rope or chain vertex, or both top corners of a cloth."),
        "material": ("PhysicsMaterial", "Physics preset .rubber, .ice, .wood, .metal or .jelly. Explicit coefficients override it."),
        "category": ("int", "Unsigned 32-bit collision category. Default 1."),
        "mask": ("int", "Unsigned 32-bit set of categories this body or field can affect."),
        "oneWay": ("bool", "Let bodies pass upward through a horizontal static platform."),
        "breakImpulse": ("number", "Remove this rigid body or joint when its solver impulse reaches the threshold."),
        "force": ("number", "Maximum motor or drag constraint force."),
        "ratio": ("number", "Lever ratio in the gear angle or pulley cable-length equation."),
        "pulleyAnchor": ("[number]", "Second pulley guide position in container points."),
        "fields": ("[PhysicsField]", "Up to 16 gravity, wind, magnet, drag, buoyancy or vortex regions."),
        "eventPairs": ("[[int]]", "Up to 16 [categoriesA, categoriesB] pairs; contact events (collide, physicsContactBegin, End, Impulse) run only for bodies whose categories match a pair. Empty reports every contact."),
        "seed": ("int", "Initial seed for repeatable physics effects."),
        "drag": ("bool", "Allow the pointer to grab this body."),
        "gravity": ("[number]", "World acceleration vector."),
        "center": ("[number]", "Field centre in world coordinates."),
        "size": ("[number]", "Full size of the field's axis-aligned box."),
        "radius": ("number", "Radius of a round field, or a rounded body shape."),
        "vector": ("[number]", "Replacement acceleration for gravity, acceleration for wind, or the spin axis of a 3D vortex."),
        "strength": ("number", "Magnitude or multiplier. A negative magnet strength repels."),
        "type": ("BodyKind", "Rigid, sensor, breakable or deformable body kind."),
        "kind": ("JointKind", "The constraint equation that links the bodies."),
        "to": ("string", "ID of the other physics body."),
        "shape": ("BodyShape", "Shape used by the rigid collision solver."),
        "at": ("[number]", "Local attachment point on this body."),
        "anchor": ("[number]", "Attachment point on the other body, or a world anchor."),
        "axis": ("[number]", "Axis of sliding or rotation."),
        "bounds": ("bool", "Enable container edge walls."),
        "scale": ("number", "Points per solver metre."),
        "paused": ("bool", "Pause the physics clock.")
    ]

    static let gameSection = "Game core (Loom2D and Loom3D)"

    private static let gameDescriptions: [String: [String: (String, String)]] = [
        "Physics": [
            "camera": ("Camera2D", ".follow(\"id\", smoothing:, deadZone:, lookAhead:, bounds:, zoom:, shake:) or .fixed(at: [x, y]): the game camera over the container."),
            "world": ("[number]", "Level size [w, h] in points; bounds the camera and the edge walls."),
            "timeScale": ("number", "Game time multiplier 0…8: 0.25 is slow motion, 0 stops the loop."),
            "tickHz": ("number", "Rate of on fixedTick(dt) on game time. Default 60."),
            "layers": ("[string]", "Collision layer names in bit order for .body(layer:, collidesWith:)."),
        ],
        "Scene3D": [
            "timeScale": ("number", "Game time multiplier 0…8 for physics and on fixedTick."),
            "tickHz": ("number", "Rate of on fixedTick(dt) on game time. Default 60."),
            "idleFps": ("number", "Frame rate 1…60 of a quiet scene: while it is set, on tick, on fixedTick, physics, panels and the camera no longer hold the display's full rate, and only input brings it back for 1.5 s. 0 or nil keeps the default cadence. Set it while the document knows nothing is happening."),
            "layers": ("[string]", "Collision layer names in bit order for .body3d(layer:, collidesWith:)."),
        ],
        "body": [
            "layer": ("string | [string]", "Collision layer(s) of this body, named in Physics(layers:)."),
            "collidesWith": ("[string]", "Layers this body touches and senses; both sides must list each other."),
            "speed": ("number", "Platformer run speed in points per second. Default 220."),
            "acceleration": ("number", "Platformer ground acceleration in points per second squared. Default 2400."),
            "airControl": ("number", "Fraction 0…1 of the acceleration available in the air. Default 0.65."),
            "jumpHeight": ("number", "Platformer jump apex in points; the jump speed follows from gravity. Default 80."),
            "coyote": ("number", "Seconds after walking off a ledge a jump still works. Default 0.1."),
            "buffer": ("number", "Seconds a jump press before landing is remembered. Default 0.12."),
            "slope": ("number", "Steepest walkable slope in degrees. Default 50."),
            "airJumps": ("int", "Extra jumps in the air (2 = triple jump). Default 0."),
            "keys": ("bool", "Read arrows / WASD / space directly. Default true."),
            "snap": ("number", "Points the platformer sticks down to the ground on steps and slopes. Default 8."),
            "fallGravity": ("number", "Gravity multiplier while falling. Default 1.7."),
            "lowJumpGravity": ("number", "Gravity multiplier while rising with jump released (variable jump height). Default 2.6."),
            "maxFall": ("number", "Terminal fall speed in points per second. Default 1200."),
        ],
        "body3d": [
            "layer": ("string | [string]", "Collision layer(s) of this body, named in Scene3D(layers:)."),
            "collidesWith": ("[string]", "Layers this body touches and senses; characters cast only against these."),
        ],
        "Tilemap": [
            "scale": ("number", "Points per map pixel. Default 1."),
            "layer": ("string", "Collision layer of the tile colliders."),
            "collidesWith": ("[string]", "Layers the tiles collide with."),
            "friction": ("number", "Friction of the tile colliders. Default 0.6."),
            "draw": ("[string]", "Map layers to draw. Default all visible layers."),
            "collide": ("bool", "Build colliders, one-way platforms and triggers. Default true."),
        ],
        "Sprite": [
            "clip": ("string", "Clip to play; without it a platformer body picks idle, run, jump or fall."),
            "flip": ("bool", "Mirror horizontally; a platformer sprite follows its facing by default."),
            "speed": ("number", "Playback speed multiplier. Default 1."),
            "playing": ("bool", "Advance frames. Default true."),
            "scale": ("number", "Points per sheet pixel. Default 1."),
        ],
        "follow": [
            "smoothing": ("number", "Seconds the camera takes to catch up (time constant); 0 snaps."),
            "deadZone": ("[number]", "Box around the centre ([w, h] in 2D, [x, y, z] in 3D) the target moves in without moving the camera."),
            "lookAhead": ("[number] | number", "Leads the camera by velocity × seconds."),
            "lookAheadSmoothing": ("number", "Time constant of the look-ahead. Default 0.3."),
            "bounds": ("[number]", "Level rectangle [x, y, w, h] in 2D or [[min], [max]] in 3D the view stays inside."),
            "zoom": ("number", "2D zoom 0.1…8. Default 1."),
            "shake": ("number", "Shake amplitude (points in 2D, units in 3D) at full trauma."),
            "shakeDecay": ("number", "Trauma lost per second. Default 1.6."),
            "offset": ("[number]", "3D eye offset from the followed node."),
        ],
        "fixed": [
            "at": ("[number]", "Point [x, y] the camera centres on."),
            "zoom": ("number", "2D zoom 0.1…8. Default 1."),
            "shake": ("number", "Shake amplitude in points at full trauma."),
            "shakeDecay": ("number", "Trauma lost per second. Default 1.6."),
            "bounds": ("[number]", "Level rectangle [x, y, w, h] the view stays inside."),
        ],
    ]

    static func physicsLabels(for call: String) -> Set<String> {
        switch call {
        case "Physics": return LoomSyntax.physicsLabels.union(["alignment"])
        case "Scene3D": return LoomSyntax.scene3DLabels.union(["perspective"])
        case "Tilemap": return LoomSyntax.tilemapViewLabels
        case "Sprite": return LoomSyntax.spriteViewLabels
        case "follow": return LoomSyntax.camera2DLabels.subtracting(["at"]).union(["offset"])
        case "fixed": return LoomSyntax.camera2DLabels.subtracting(["lookAhead", "lookAheadSmoothing", "deadZone", "smoothing"])
        case "body": return LoomSyntax.bodyLabels.union(LoomSyntax.platformerLabels)
        case "body3d": return LoomSyntax.body3DLabels
        case "joint": return LoomSyntax.jointLabels
        case "joint3d": return LoomSyntax.joint3DLabels
        case "gravity", "wind", "magnet", "drag", "buoyancy", "vortex": return LoomSyntax.fieldLabels
        default: return []
        }
    }

    static func physicsParameters(_ call: String, existing: [LoomParameterDoc] = []) -> [LoomParameterDoc] {
        let extra = physicsLabels(for: call).subtracting(existing.map(\.name)).sorted()
        return existing + extra.map { label in
            let info = gameDescriptions[call]?[label] ?? descriptions[label]
            return LoomParameterDoc(name: label, type: info?.0, optional: true, summary: info?.1)
        }
    }

    static func physicsLabel(_ call: String, _ label: String) -> LoomDocEntry? {
        guard physicsLabels(for: call).contains(label) else { return nil }
        let game = gameDescriptions[call]?[label]
        let info = game ?? descriptions[label]
        return LoomDocEntry(name: label, qualifiedName: "\(call).\(label)", category: "Physics", kind: .field,
                            signature: label + (info.map { ": " + $0.0 } ?? ":"), summary: info?.1 ?? "The \(label) option of \(call).",
                            sourceLocation: .languageDoc(topic: game == nil ? "physics" : "game", section: game == nil ? "Physics" : gameSection))
    }

    static func physicsKind(_ call: String, label: String?, name: String) -> LoomDocEntry? {
        let values: Set<String>
        switch call {
        case "body":
            values = label == "material" ? LoomSyntax.physicsMaterials : LoomSyntax.bodyTypes.union(["box", "circle", "capsule", "rounded"])
        case "body3d":
            values = label == "material" ? LoomSyntax.physicsMaterials : LoomSyntax.body3DTypes.union(LoomSyntax.body3DShapes)
        case "joint": values = LoomSyntax.jointKinds
        case "joint3d": values = LoomSyntax.joint3DKinds
        case "fields": values = LoomSyntax.fieldKinds
        default: return nil
        }
        guard values.contains(name) else { return nil }
        let summaries = [
            "soft": "Pressurised particle ring in 2D or closed surface mesh in 3D.",
            "chain": "Linked particles with additional bending constraints.",
            "rope": "Slack length constraint or a simulated strand of linked particles.",
            "cloth": "A tearable grid with structural and diagonal support.",
            "fluid": "A 2D droplet system with local density and cohesion.",
            "particles": "A capped collection of repelling 2D grains.",
            "sensor": "A static trigger volume that reports overlaps.",
            "breakable": "A dynamic rigid body destroyed on a sufficiently strong collision.",
            "wheel": "A motorised rotating joint for a wheel.",
            "pulley": "A fixed weighted sum of cable lengths to the two world guides.",
            "gear": "A fixed weighted sum of two body angles.",
            "motor": "A powered constraint with limited force or torque.",
            "mouse": "A damped spring toward a declarative anchor.",
            "gravity": "Replaces the gravity vector inside the region.",
            "wind": "Adds a directional acceleration inside the region.",
            "magnet": "Attracts or repels bodies radially.",
            "drag": "Damps velocity inside the region.",
            "buoyancy": "Adds acceleration opposite gravity and damps velocity inside the region.",
            "vortex": "Swirls bodies around the centre; a positive strength turns clockwise on screen in 2D.",
            "platformer": "A kinematic character controller: run, jump with coyote time, jump buffer and variable height, slopes, one-way platforms and moving platforms.",
            "kinematic": "Moves at its velocity, unaffected by forces; enters static sensors."
        ]
        return LoomDocEntry(name: name, qualifiedName: ".\(name)", category: "Physics", kind: .enumCase,
                            signature: ".\(name)", summary: summaries[name] ?? "The .\(name) option of \(call).",
                            sourceLocation: .languageDoc(topic: "physics", section: "Physics"))
    }
}
