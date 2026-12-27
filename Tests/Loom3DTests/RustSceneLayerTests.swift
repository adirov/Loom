#if DEBUG && os(macOS)
import AppKit
@testable import Loom3D
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RustSceneLayerTests: Loom3DTestCase {
    private var wasOn = false, oldUI: String?

    override func setUp() {
        super.setUp()
        wasOn = LoomRustPage.isOn
        oldUI = getenv("TG_RUST_UI").map { String(cString: $0) }
        setenv("TG_RUST_UI", "1", 1)
        LoomRustPage.isOn = true
    }

    override func tearDown() {
        LoomRustPage.isOn = wasOn
        if let oldUI { setenv("TG_RUST_UI", oldUI, 1) } else { unsetenv("TG_RUST_UI") }
        super.tearDown()
    }

    private func open(_ content: String) throws -> (LoomView, LoomScenePlugin) {
        let source = """
        state count = 0
        state top = 0
        state dashed = false
        VStack(spacing: 0, alignment: .leading) {
            Rect().fill("#dddddd").frame(width: 100, height: top)
            Scene3D(camera: .perspective(fov: 45, position: [0, 0, 6], target: [0, 0, 0]), shadows: false) { \(content) }.frame(width: 200, height: 120).id("scene")
            Text("count \\(count)")
            if dashed { Rect().border(.red, 2, dash: [4, 2]).frame(width: 40, height: 20) }
        }
        """
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, frame: CGRect(x: 0, y: 0, width: 300, height: 240), trust: .app, rendersInitially: false)
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = view; window.orderFrontRegardless()
        addTeardownBlock { window.close() }
        update(view)
        let plugin = try XCTUnwrap(view.plugin(LoomScenePlugin.self))
        try XCTSkipIf(plugin.renderer == nil, "needs Metal")
        return (view, plugin)
    }

    private func update(_ view: LoomView) {
        view.updateNow()
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
    }

    private func isSeen(_ plugin: LoomScenePlugin, in view: LoomView) throws -> Bool {
        let above = Array(sequence(first: try XCTUnwrap(plugin.renderer?.layer) as CALayer, next: \.superlayer))
        return above.contains { $0 === view.layer } && above.allSatisfy { $0.opacity > 0 && !$0.isHidden }
    }

    private func assertSceneIsSeen(_ view: LoomView, _ plugin: LoomScenePlugin, live: Bool = true, _ step: String, line: UInt = #line) throws {
        let layer = try XCTUnwrap(plugin.renderer?.layer), element = try XCTUnwrap(view.element(id: "scene"))
        XCTAssertEqual(view.rustPage?.isLive, live, step, line: line)
        XCTAssertTrue(try isSeen(plugin, in: view), "\(step): the scene is hidden", line: line)
        XCTAssertEqual(layer.superlayer === element.renderObject, !live, "\(step): the scene is in the wrong layer", line: line)
        let shown = layer.convert(layer.bounds, to: view.content), place = view.rect(of: element)
        XCTAssertEqual(shown.minY, place.minY, accuracy: 1, step, line: line)
        XCTAssertEqual(shown.size.width, place.width, accuracy: 1, step, line: line)
        XCTAssertEqual(shown.size.height, place.height, accuracy: 1, step, line: line)
    }

    func testASceneWithAModelIsShownBySwiftOnARustPage() throws {
        let (view, plugin) = try open("Model(\"star.glb\")")
        try assertSceneIsSeen(view, plugin, "opened")
        update(view); try assertSceneIsSeen(view, plugin, "no change")
        update(view); try assertSceneIsSeen(view, plugin, "no change again")
        view.runtime.set("count", .int(1)); update(view); try assertSceneIsSeen(view, plugin, "a value")
        view.runtime.set("top", .int(30)); update(view); try assertSceneIsSeen(view, plugin, "moved")
        view.theme = .dark; update(view); try assertSceneIsSeen(view, plugin, "dark")
        view.runtime.set("dashed", .bool(true)); update(view); try assertSceneIsSeen(view, plugin, live: false, "refused")
        view.runtime.set("dashed", .bool(false)); view.theme = .light; update(view); update(view)
        try assertSceneIsSeen(view, plugin, "live again")
    }

    func testASceneWithParticlePicturesIsShownBySwiftOnARustPage() throws {
        let (view, plugin) = try open("Mesh(.box)\n Emitter3D(image: \"resource:particles.png\", rate: 10)")
        try assertSceneIsSeen(view, plugin, "opened")
        update(view); try assertSceneIsSeen(view, plugin, "no change")
    }

    func testPanelContentsDoNotStartTheSwiftScene() throws {
        let (view, plugin) = try open("Panel3D(.texture, width: 2) { Rect().fill(.red).frame(width: 40, height: 40) }.frame(width: 40, height: 40).material(.unlit)")
        XCTAssertTrue(view.rustDeferredLayout)
        XCTAssertTrue(plugin.usesPageScene)
        XCTAssertNil(plugin.legacyScene)
        XCTAssertNil(plugin.container)
        XCTAssertFalse(try isSeen(plugin, in: view))
    }

    func testAPlainSceneStaysWithRust() throws {
        let (view, plugin) = try open("Mesh(.box).material(.unlit(\"#ff8800\"))")
        for _ in 1 ... 2 {
            XCTAssertEqual(view.rustPage?.isLive, true)
            XCTAssertTrue(view.rustDeferredLayout)
            XCTAssertNil(plugin.container)
            XCTAssertFalse(try isSeen(plugin, in: view), "the scene is drawn twice")
            update(view)
        }
    }
}
#endif
