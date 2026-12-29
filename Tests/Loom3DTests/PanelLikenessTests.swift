import AppKit
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomUI
import Metal
import XCTest

final class PanelLikenessTests: XCTestCase {
    private static let scale = Int(NSScreen.main?.backingScaleFactor ?? 2)
    private static let width = 240 * scale, height = 160 * scale
    private static let colors: [SIMD4<UInt8>] = [SIMD4(255, 80, 0, 255), SIMD4(0, 200, 40, 255), SIMD4(20, 60, 255, 255), SIMD4(240, 240, 240, 255)]

    private static let source: String = {
        func square(_ color: String) -> String { "Rect().fill(\"\(color)\").frame(width: 50, height: 50)" }
        let views = "VStack(spacing: 0) { HStack(spacing: 0) { \(square("#ff5000")); \(square("#00c828")) }; HStack(spacing: 0) { \(square("#143cff")); \(square("#f0f0f0")) } }.frame(width: 100, height: 100)"
        func panel(_ arguments: String, _ look: String) -> String { "Panel3D(.texture, \(arguments)) { \(views) }.frame(width: 100, height: 100)\(look)" }
        return """
        Scene3D(camera: .perspective(fov: 45, position: [1, 2, 8], target: [0, 0, 0]), background: "#101828", fog: [6, 14]) {
            Light(.ambient, intensity: 0.3)
            Light(.directional, intensity: 0.8, direction: [-0.4, -1, -0.8])
            Mesh(.plane).size([12, 1, 12]).position([0, -1.5, 0]).color("#8090a0")
            Mesh(.box).size([0.8, 0.8, 0.8]).position([0.6, 0.2, 1]).color("#ffcc00")
            \(panel("width: 2", ".position([-2.6, 0, 0]).rotation([0, 30, 0])"))
            \(panel("width: 2, bevel: 0.4", ".position([0, 0, 0]).rotation([-20, -25, 0])"))
            \(panel("width: 2, shade: 0.4", ".position([2.6, 0, -1]).rotation([0, -40, 10])"))
        }.frame(width: 240, height: 160)
        """
    }()

    private func metal() throws -> [UInt8] {
        let view = LoomView(document: try LoomCompiler.compile(Self.source), frame: NSRect(x: 0, y: 0, width: 240, height: 160), trust: .app)
        view.startSources()
        view.updateNow()
        guard let plugin = view.plugin(LoomScenePlugin.self), let renderer = plugin.renderer else { throw XCTSkip("Metal unavailable") }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: Self.width, height: Self.height, mipmapped: false)
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .shared
        guard let target = renderer.metal.device.makeTexture(descriptor: descriptor) else { throw XCTSkip("Metal unavailable") }
        plugin.render(dt: 0, snapshot: target)
        renderer.waitIdle()
        var pixels = [UInt8](repeating: 0, count: Self.width * Self.height * 4)
        target.getBytes(&pixels, bytesPerRow: Self.width * 4, from: MTLRegionMake2D(0, 0, Self.width, Self.height), mipmapLevel: 0)
        for i in stride(from: 0, to: pixels.count, by: 4) { pixels.swapAt(i, i + 2) }
        return pixels
    }

    private func portable() throws -> [UInt8] {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(Self.source), trust: .app), scene = try XCTUnwrap(runtime.root)
        XCTAssertEqual(scene.kind, .scene3D)
        scene.frame = CGRect(x: 0, y: 0, width: 240, height: 160)
        scene.forEachDescendant { if $0.style.panel3d != .null { $0.frame = CGRect(x: 0, y: 0, width: 100, height: 100) } }
        let driver = SceneDriver3D(trust: .app)
        driver.holdsPanels = true
        driver.sync(scene)
        let texels = (0..<100 * 100).map { i -> SIMD4<UInt8> in
            let row = i / 100 / 50, column = i % 100 / 50
            return Self.colors[row * 2 + column]
        }
        for view in driver.panelViews(backing: 1) {
            driver.show(PanelPicture3D(width: 100, height: 100, extent: CGSize(width: 100, height: 100), texels: texels), for: view.element)
        }
        XCTAssertTrue(withExtendedLifetime(runtime) { driver.draw(width: Self.width, height: Self.height) })
        return driver.pixels
    }

    func testAPanelOfTheCPULooksLikeTheOneOfMetal() throws {
        Loom3D.install()
        let expected = try metal(), drawn = try portable()
        XCTAssertEqual(expected.count, drawn.count)
        func differs(_ i: Int) -> Bool { abs(Int(expected[i]) - Int(drawn[i])) > 8 }
        let different = stride(from: 0, to: expected.count, by: 4).count { differs($0) || differs($0 + 1) || differs($0 + 2) }
        let share = Double(different) / Double(Self.width * Self.height)
        XCTAssertLessThan(share, 0.02)
    }
}
