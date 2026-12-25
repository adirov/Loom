@testable import Loom3D
import LoomCompiler
@testable import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class SceneMaterialTests: XCTestCase {
    private func pictures(_ body: String, helpers: String = "", _ args: String = "", textures: String = "[]") throws -> (host: [UInt8], machine: [UInt8]) {
        let document = try LoomCompiler.compile("""
        shader made \"\"\"
        \(helpers)
        LOOM_MATERIAL(made) { \(body) }
        \"\"\"
        Scene3D(camera: .perspective(position: [1, 2, 4], fov: 40), background: "#204060") {
            Light(.directional, direction: [-0.4, -1, -0.5])
            Mesh(.box).size(2).color("#e5a04d").rotation([0.2, 0.5, 0.1]).material(.shader("made", args: [\(args)], textures: \(textures)))
        }.frame(width: 120, height: 120)
        """, trust: .app)
        let runtime = LoomRuntime(document: document, trust: .app)
        _ = runtime.flush()
        var scene: Element? = runtime.root.kind == .scene3D ? runtime.root : nil
        runtime.root.forEachDescendant { if $0.kind == .scene3D { scene = $0 } }
        let element = try XCTUnwrap(scene), programs = SceneDriver3D.materials(in: document)
        element.frame = CGRect(x: 0, y: 0, width: 120, height: 120)
        let driver = SceneDriver3D(trust: .app, materials: programs, handlers: []) { _, _ in }
        driver.sync(element)
        let page = SceneSprite3D(width: 13, height: 10, bgra: (0..<520).map { UInt8(truncatingIfNeeded: $0 * 37 + $0 / 7) })
        func draw() -> [UInt8] {
            XCTAssertTrue(driver.draw(width: 120, height: 120, element: { _ in page }))
            return driver.pixels
        }
        driver.materialRunner = SceneMaterialProgram.init
        let host = draw(), inputs = driver.raster.frame.materials.first?.inputs?.pictures ?? []
        XCTAssertEqual(inputs.compactMap { $0 }.count, textures == "[]" ? 0 : 2)
        XCTAssertTrue(try XCTUnwrap(SceneMaterialProgram(XCTUnwrap(programs["made"]))).bind(inputs))
        driver.materialRunner = nil
        return (host, draw())
    }

    func testTheHostShadesAMaterialLikeTheMachine() throws {
        let inputs = ["surface.world * 0.3 + 0.5", "surface.normal * 0.5 + 0.5", "surface.color.rgb * surface.color.a", "surface.view * 0.5 + 0.5", "float3(surface.screen, 0)", "surface.local * 0.4 + 0.5", "surface.localNormal * 0.5 + 0.5",
                      "surface.localView * 0.5 + 0.5", "surface.model * surface.local * 0.3 + 0.5", "u.camera.xyz * 0.2", "u.light.xyz * -0.5 + 0.2", "float3(u.viewport / 200, u.time)", "u.args[1].xyz * u.args[0].x"]
        for input in inputs {
            let (host, machine) = try pictures("return half4(half3(\(input)), 1);", input.contains("args") ? "0.9, [0.2, 0.4, 0.8, 0]" : "")
            XCTAssertLessThanOrEqual(zip(host, machine).map { abs(Int($0) - Int($1)) }.max() ?? 255, 1, input)
            XCTAssertGreaterThan(Set(host).count, 2, input)
        }
    }

    func testTheHostTakesTheSameSlopesAsTheMachine() throws {
        let helpers = "float line(float v) { float width = max(fwidth(v), 0.004); return smoothstep(-width, width, abs(fract(v * 4) - 0.5) - 0.2); }"
        for body in ["return half4(half3(line(surface.local.x), line(surface.local.y + surface.local.z), dfdx(surface.local.x) * 20 + 0.5), 1);",
                     "float3 p = surface.local; if (p.x > 0.1) { p = p.yzx * 1.5; } return half4(half3(dfdy(p) * 15 + 0.5), 1);"] {
            let (host, machine) = try pictures(body, helpers: helpers)
            XCTAssertLessThanOrEqual(zip(host, machine).map { abs(Int($0) - Int($1)) }.max() ?? 255, 2, body)
            XCTAssertGreaterThan(Set(host).count, 8, body)
        }
    }

    func testTheHostReadsTheSameTexelsAsTheMachine() throws {
        let page = "[\"element\": \"page\", \"filter\": \"trilinear\", \"wrap\": \"mirror\"]"
        for wrap in ["clamp", "repeat", "mirror", "zero"] {
            for filter in ["linear", "nearest"] {
                let noise = "[\"noise\": 7, \"width\": 9, \"height\": 6, \"wrap\": \"\(wrap)\", \"filter\": \"\(filter)\"]"
                let (host, machine) = try pictures("float2 p = surface.local.xy * 1.7 + 0.31; half4 page = inputs.sample1(p, 2.3); return half4(half3(inputs.sample0(p).r, page.r, page.b), 1);",
                                                   textures: "[\(noise), \(page)]")
                XCTAssertLessThanOrEqual(zip(host, machine).map { abs(Int($0) - Int($1)) }.max() ?? 255, 1, "\(wrap) \(filter)")
                XCTAssertGreaterThan(Set(host).count, 8, "\(wrap) \(filter)")
            }
        }
    }
}
