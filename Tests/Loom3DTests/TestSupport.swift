import AppKit
import Metal
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomUI
@testable import LoomTools
import XCTest

class Loom3DTestCase: XCTestCase {
    override func setUp() {
        super.setUp()
        Loom3D.install()
    }

    func view(_ source: String, trust: LoomTrust = .app, size: CGSize = CGSize(width: 400, height: 300)) throws -> LoomView {
        let v = try loomView(source, width: size.width, height: size.height, trust: trust)
        v.startSources()
        v.updateNow()
        return v
    }

    func loadScene(_ source: String, trust: LoomTrust = .app, size: CGSize = CGSize(width: 400, height: 300)) throws -> (LoomView, LoomScenePlugin) {
        let v = try view(source, trust: trust, size: size)
        return (v, try XCTUnwrap(v.plugin(LoomScenePlugin.self)))
    }

    func hosted(_ source: String, trust: LoomTrust = .app, size: CGSize = CGSize(width: 400, height: 300)) throws -> (view: LoomView, window: NSWindow, plugin: LoomScenePlugin) {
        let v = try loomView(source, width: size.width, height: size.height, trust: trust)
        let window = SnapshotWindow(hosting: v)
        addTeardownBlock { window.close() }
        v.startSources()
        v.updateNow()
        return (v, window, try XCTUnwrap(v.plugin(LoomScenePlugin.self)))
    }

    func run(_ plugin: LoomScenePlugin, _ seconds: Double, hz: Double = 120) {
        for _ in 0..<Int(seconds * hz) { plugin.tick(1 / hz) }
    }

    func run(_ plugin: LoomScenePlugin, seconds: Double, hz: Double = 120) { run(plugin, seconds, hz: hz) }

    func sendMouse(_ type: NSEvent.EventType, at point: CGPoint, in view: LoomView, window: NSWindow, flags: NSEvent.ModifierFlags = []) {
        let event = NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: type == .mouseMoved ? 0 : 1, pressure: type == .mouseMoved ? 0 : 1)!
        switch type {
        case .mouseMoved: view.mouseMoved(with: event)
        case .leftMouseDown: view.mouseDown(with: event)
        case .leftMouseDragged: view.mouseDragged(with: event)
        case .leftMouseUp: view.mouseUp(with: event)
        case .rightMouseDown: view.rightMouseDown(with: event)
        case .rightMouseUp: view.rightMouseUp(with: event)
        default: break
        }
    }

    func click(_ point: CGPoint, in view: LoomView, window: NSWindow) {
        sendMouse(.leftMouseDown, at: point, in: view, window: window)
        sendMouse(.leftMouseUp, at: point, in: view, window: window)
        view.updateNow()
    }
}

class Headless3DTestCase: Loom3DTestCase {
    override func setUp() {
        super.setUp()
        Loom3D.headless = true
    }

    override func tearDown() {
        Loom3D.headless = false
        super.tearDown()
    }
}

func loomView(_ source: String, width: CGFloat, height: CGFloat, trust: LoomTrust = .app) throws -> LoomView {
    LoomView(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: width, height: height), trust: trust)
}

func bothPictures(_ source: String, _ asset: Model3DAsset, side: CGFloat = 160) throws -> (metal: [UInt8], portable: [UInt8]) {
    let view = try loomView(source, width: side, height: side)
    view.updateNow()
    let plugin = try XCTUnwrap(view.plugin(LoomScenePlugin.self))
    guard let still = plugin.still() else { throw XCTSkip("Metal is unavailable") }
    defer { still.removeFromSuperlayer() }
    let contents = try XCTUnwrap(still.contents) as! CGImage
    var metal = [UInt8](try XCTUnwrap(contents.dataProvider?.data) as Data)
    for i in stride(from: 0, to: metal.count, by: 4) { metal.swapAt(i, i + 2) }
    let runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app), driver = SceneDriver3D(trust: .app)
    driver.scene.modelResolver = { _, _ in asset }
    var found = runtime.root.kind == .scene3D ? runtime.root : nil
    runtime.root.forEachDescendant { if $0.kind == .scene3D { found = $0 } }
    let container = try XCTUnwrap(found)
    container.frame = CGRect(x: 0, y: 0, width: side, height: side)
    driver.sync(container)
    XCTAssertTrue(driver.draw(width: contents.width, height: contents.height))
    XCTAssertEqual(metal.count, driver.pixels.count)
    return (metal, driver.pixels)
}

extension LoomScenePlugin {
    func snapshotTarget(width: Int, height: Int, pixelFormat: MTLPixelFormat = .bgra8Unorm) -> MTLTexture? {
        guard let renderer else { return nil }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: pixelFormat, width: width, height: height, mipmapped: false)
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .shared
        return renderer.metal.device.makeTexture(descriptor: descriptor)
    }

    func snapshotPixels(from target: MTLTexture, dt: Double = 0) -> [UInt8] {
        render(dt: dt, snapshot: target)
        renderer?.waitIdle()
        var pixels = [UInt8](repeating: 0, count: target.width * target.height * 4)
        target.getBytes(&pixels, bytesPerRow: target.width * 4, from: MTLRegionMake2D(0, 0, target.width, target.height), mipmapLevel: 0)
        return pixels
    }
}

enum GalleryFixtures {
    static let pages = LoomDemoCatalog.read(
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures")
    ).engine

    static func page(_ id: String) -> LoomGalleryPage? {
        pages.first { $0.id == id }
    }
}
