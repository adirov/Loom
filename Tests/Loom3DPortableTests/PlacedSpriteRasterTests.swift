import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import XCTest

final class PlacedSpriteRasterTests: XCTestCase {
    func testMultiplePlacedShaderNodesCompositeInOrderInEachDepthLayer() throws {
        let source = #"""
        shader firstPaint """
        LOOM_INSTANCE(firstPaint) { return half4(instance.args); }
        """
        shader secondPaint """
        LOOM_INSTANCE(secondPaint) { return half4(half3(instance.args.rgb), half(instance.args.w)); }
        """
        shader paintPlace """
        LOOM_PLACE(paintPlace) {
            float4 at = u.args[0];
            return float4x4(float4(u.size.x * at.x, u.size.y * at.y, u.size.y * at.z, at.w),
                             u.args[1], float4(0), float4(1, 0, 0, 0));
        }
        """
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "clear", shadows: false) {
            Sprites3D("firstPaint", [0.5, 0.5, 0.8, 0], [0.5, 0, 0, 0.5], instances: 1, place: "paintPlace", depth: .back)
            Sprites3D("secondPaint", [0.5, 0.5, 0.8, 0], [0, 0, 0.5, 0.5], instances: 1, place: "paintPlace", depth: .back)
            Mesh(.box).size([1, 1, 1]).material(.unlit).color("#00FF00")
            Sprites3D("firstPaint", [0.5, 0.5, 0.16, 0.1], [0.5, 0, 0, 0.5], instances: 1, place: "paintPlace", depth: .front)
            Sprites3D("secondPaint", [0.5, 0.5, 0.16, -0.1], [0, 0, 0.5, 0.5], instances: 1, place: "paintPlace", depth: .front)
            Sprites3D("secondPaint", [-5, -5, 0.2, 0], [1, 1, 1, 1], instances: 1, place: "paintPlace", depth: .front)
        }.frame(width: 100, height: 100)
        """#
        let document = try LoomCompiler.compile(source, trust: .app)
        let runtime = LoomTestPage(document: document, trust: .app)
        let scene = try runtime.scene3D(100)
        let driver = SceneDriver3D(trust: .app, materials: SceneDriver3D.materials(in: document))
        driver.sync(scene)
        XCTAssertTrue(driver.draw(width: 100, height: 100))
        func pixel(_ x: Int, _ y: Int) -> SIMD4<UInt8> { driver.pixel(x, y) }
        XCTAssertEqual(pixel(15, 50), SIMD4(64, 0, 128, 191))
        XCTAssertEqual(pixel(39, 50), SIMD4(0, 255, 0, 255))
        XCTAssertEqual(pixel(50, 50), SIMD4(64, 64, 128, 255))
        XCTAssertEqual(pixel(2, 2), SIMD4(0, 0, 0, 0))
    }
}
