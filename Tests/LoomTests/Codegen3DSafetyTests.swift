import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class Codegen3DSafetyTests: XCTestCase {
    func testScene3DNodesPanel3DAndModifiersCompile() throws {
        var warnings: [CompileError] = []
        let source = """
        voxels hero(
            palette: ["a": "#f0a", "b": "#112233"],
            size: [2, 1, 1],
            data: "a b",
            scale: 0.25
        )
        Scene3D(camera: .follow("hero", offset: [0, 3, 6], smoothing: 0.2)) {
            Light(.point, color: "#ffffff", intensity: 2, range: 10)
            Light()
            Mesh(.sphere, size: [1, 1, 1], color: "#ff0000")
                .position(1, 2, 3)
                .move(0, 1, 0, wrap: 10)
                .body3d(.dynamic, shape: .sphere, material: .rubber, mass: 2)
                .joint3d("anchor", kind: .hinge, axis: [0, 1, 0])
            Mesh()
                .body3d(friction: 0.4)
                .joint3d("anchor")
            Terrain(size: [16, 16], height: .flat(0))
                .body3d(.dynamic)
            Model("character.usdz", color: "#cccccc") {
                Mesh(.box).attach("hand")
            }
                .play("idle", loop: true, blend: 0.2)
                .mix("wave", 0.5, joint: "arm")
                .mix("blink", 0.8)
                .stop(false)
            Voxels("hero").position(0, 1, 0)
            Group {
                Panel3D(.texture, width: 240, depth: .front) {
                    Text("HUD")
                }.position(0, 2, 0).attach(to: "hero", joint: "head")
            }
        }
        """
        let doc = try LoomCompiler.compile(source, warnings: { warnings.append($0) })
        XCTAssertTrue(doc.nodes.contains(where: { $0.kind == .scene3D }))
        XCTAssertTrue(doc.nodes.contains(where: { $0.props.contains(where: { $0.key == .panel3d }) }))
        XCTAssertTrue(warnings.contains(where: { $0.message == "Terrain uses a static heightfield body" }))
    }

    func testCodegen3DValidationDiagnostics() {
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.pyramid)
            }
            """),
            "Mesh shape is one of .box, .cylinder, .plane, .sphere"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Light(.spot)
            }
            """),
            "Light is one of .ambient, .directional, .point"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Panel3D(.layers)
            }
            """),
            "Panel3D { … } needs its views"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).body3d(.bogus)
            }
            """),
            "body3d type is one of .breakable, .chain, .character, .cloth, .custom, .dynamic, .kinematic, .rope, .sensor, .soft, .static, .vehicle, .wheel"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).body3d(shape: .cone)
            }
            """),
            "body3d shape is one of .box, .capsule, .hull, .sphere"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).joint3d("other", kind: .elastic)
            }
            """),
            "joint3d kind is one of .ball, .distance, .fixed, .gear, .hinge, .motor, .mouse, .prismatic, .pulley, .revolute, .rope, .slider, .spring, .weld, .wheel"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Model("a.usdz").play(loop: true)
            }
            """),
            ".play(\"clip\", loop:, blend:) needs a clip name"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Model("a.usdz").play(unknownArg: 1)
            }
            """),
            "unknown .play argument unknownArg (blend, clip, loop, speed, time)"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Model("a.usdz").mix("walk", 0.5, weight: 0.7)
            }
            """),
            "unknown .mix argument weight (additive, clip, joint, loop, sync, weight)"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Model("a.usdz").mix(weight: 0.5)
            }
            """),
            ".mix(\"clip\", weight:) needs a clip name"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).attach()
            }
            """),
            ".attach(\"joint\"), .attach(to: \"id\") or .attach(to: \"id\", joint: \"name\") needs a joint or a node"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).attach(bad: "x")
            }
            """),
            "unknown .attach argument bad (joint, to)"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).body3d(.dynamic, bad: 1)
            }
            """),
            "unknown body3d argument bad (\(LoomSyntax.body3DLabels.sorted().joined(separator: ", ")))"
        )
        XCTAssertEqual(
            compileErrorMessage("""
            Scene3D(camera: .perspective) {
                Mesh(.box).body3d(.bogus, bad: 1)
            }
            """),
            "body3d type is one of .breakable, .chain, .character, .cloth, .custom, .dynamic, .kinematic, .rope, .sensor, .soft, .static, .vehicle, .wheel"
        )
    }

    func testHexColorRejectsSignedStringsAndDecimalCoercion() {
        XCTAssertNil(Codegen.hexColor(.string("#-12345")))
        XCTAssertNil(Codegen.hexColor(.string("#+12345")))
        XCTAssertNil(Codegen.hexColor(.string("-12345")))
        XCTAssertNil(Codegen.hexColor(.string("+12345")))
        XCTAssertNil(Codegen.hexColor(.string("5")))
        XCTAssertNil(Codegen.hexColor(.bool(true)))
        XCTAssertFalse(Codegen.hexColor8(.string("#+1234567")))
        XCTAssertFalse(Codegen.hexColor8(.string("+1234567")))
        XCTAssertEqual(Codegen.hexColor(.string("112233")), 0x112233)
        XCTAssertEqual(Codegen.hexColor(.string("123")), 0x112233)
        XCTAssertEqual(Codegen.hexColor(.int(0x112233)), 0x112233)
        XCTAssertEqual(Codegen.hexColor(.string("#1a2B3c")), 0x1a2b3c)
        XCTAssertTrue(Codegen.hexColor8(.string("#1a2B3c80")))
        XCTAssertEqual(
            compileErrorMessage("""
            voxels hero(
                palette: ["a": "#-12345"],
                size: [1, 1, 1],
                data: "a"
            )
            Scene3D(camera: .perspective) {
                Voxels("hero")
            }
            """),
            "voxels palette colour for a is \"#rrggbb\""
        )
    }
}
