import XCTest
import AppKit
import simd
@testable import Loom3D
@testable import Loom2D
@testable import LoomUI
import LoomCompiler
import LoomCore
import LoomTools

final class ComposeTests: Loom3DTestCase {
    override func setUp() {
        super.setUp()
        Loom2D.install()
    }

    override func view(_ source: String, trust: LoomTrust = .app, size: CGSize = CGSize(width: 400, height: 400)) throws -> LoomView {
        try super.view(source, trust: trust, size: size)
    }

    func project(_ p: LoomScenePlugin, _ world: F3) -> CGPoint {
        let c = p.viewProj * F4(world, 1)
        let x = (c.x / c.w + 1) / 2 * Float(p.size.width), y = (1 - c.y / c.w) / 2 * Float(p.size.height)
        return CGPoint(x: CGFloat(x), y: CGFloat(y))
    }

    func apply(_ t: CATransform3D, _ local: CGPoint, frame f: CGRect) -> CGPoint {
        let x = local.x - f.width / 2, y = local.y - f.height / 2
        let X = x * t.m11 + y * t.m21 + t.m41, Y = x * t.m12 + y * t.m22 + t.m42, W = x * t.m14 + y * t.m24 + t.m44
        return CGPoint(x: f.midX + X / W, y: f.midY + Y / W)
    }

    static let settings = """
    state on = false
    state taps = 0
    state near = false
    Scene3D(camera: .perspective(fov: 45, position: [0, 2, 8], target: [0, 1, 0]), background: "#1d2433") {
        Light(.ambient, intensity: 0.5)
        Mesh(.plane).size([20, 1, 20]).color("#3a4660")
        Mesh(.box).size([1, 1, 1]).position([2.5, 0.5, -1]).id("cube")
        if near { Mesh(.box).size([4, 4, 0.2]).position([-0.5, 1, 3]).id("wall") }
        Panel3D(width: 3) {
            VStack(spacing: 10) {
                Toggle(isOn: $on).id("switch")
                Button("Tap") { taps += 1 }.id("button")
            }.padding(16).frame(width: 240).background("#ffffff").cornerRadius(14)
        }.position([-0.5, 1.2, 0]).rotation([0, 25, 0]).id("card")
    }.frame(width: 400, height: 400)
    """

    func testPanelsLayOutAsLayersAndFollowTheCamera() throws {
        let v = try view(ComposeTests.settings)
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        XCTAssertTrue(p.needs.contains(.transforms))
        XCTAssertNotNil(v.renderer.composer)
        let card = try XCTUnwrap(v.element(withId: "card"))
        XCTAssertEqual(card.frame.width, 240, accuracy: 0.5, "the panel's box is laid out like any 2D view")
        XCTAssertGreaterThan(card.frame.height, 60)
        let layer = try XCTUnwrap(card.renderObject as? CALayer)
        let sceneLayer = try XCTUnwrap(p.container?.renderObject as? CALayer)
        XCTAssertTrue(layer.superlayer === sceneLayer, "panel layers live in the scene's layer")
        XCTAssertNotNil(v.element(withId: "switch")?.renderObject as? CALayer, "the subtree stays real layers")
        p.render(dt: 0)
        let t = layer.transform
        XCTAssertNotEqual(t.m14, 0, "a perspective transform")
        let n = try XCTUnwrap(p.scene.panels.first)
        let centre = apply(t, CGPoint(x: card.frame.width / 2, y: card.frame.height / 2), frame: card.frame)
        let expected = project(p, n.worldPosition)
        XCTAssertEqual(centre.x, expected.x, accuracy: 0.5)
        XCTAssertEqual(centre.y, expected.y, accuracy: 0.5)
        let corner = apply(t, CGPoint(x: card.frame.width, y: 0), frame: card.frame)
        let u = Float(3.0 / card.frame.width)
        let world = n.world * F4(Float(card.frame.width) / 2 * u, Float(card.frame.height) / 2 * u, 0, 1)
        let cornerExpected = project(p, F3(world.x, world.y, world.z))
        XCTAssertEqual(corner.x, cornerExpected.x, accuracy: 0.5, "the top-right corner lands where the camera projects it")
        XCTAssertEqual(corner.y, cornerExpected.y, accuracy: 0.5)
    }

    func testTapsOnPanelsReachTheirControls() throws {
        let v = try view(ComposeTests.settings)
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        p.render(dt: 0)
        let card = try XCTUnwrap(v.element(withId: "card"))
        let button = try XCTUnwrap(v.element(withId: "button"))
        let t = try XCTUnwrap(card.renderObject as? CALayer).transform
        var origin = CGPoint.zero
        var e: Element? = button
        while let x = e, x !== card { origin.x += x.frame.minX; origin.y += x.frame.minY; e = x.layoutParent }
        let local = CGPoint(x: origin.x + button.frame.width / 2, y: origin.y + button.frame.height / 2)
        let onScreen = apply(t, local, frame: card.frame)
        let scene = try XCTUnwrap(p.container)
        let viewPoint = CGPoint(x: scene.frame.minX + onScreen.x, y: scene.frame.minY + onScreen.y)
        let hit = v.interactiveElement(at: viewPoint)
        XCTAssertTrue(hit === button, "the projected button takes the tap")
        XCTAssertTrue(p.panelTarget(v, at: viewPoint) === card)
        XCTAssertNil(v.interactiveElement(at: CGPoint(x: scene.frame.minX + 395, y: scene.frame.minY + 395)))
        v.runtime.set("near", .bool(true))
        v.updateNow()
        p.render(dt: 0)
        let placed = try XCTUnwrap(p.placements[ObjectIdentifier(card)])
        XCTAssertTrue(placed.behind, "a wall between the camera and the panel puts it behind the scene")
        XCTAssertNil(v.interactiveElement(at: viewPoint), "an occluded panel takes no taps")
    }

    func testManyNewTexturePanelsRasterOverSeveralFramesWithinABudget() throws {
        let panels = (0..<5).map { "Panel3D(.texture, width: 2) { Text(\"sign \($0)\").font(size: 20).frame(width: 200, height: 80) }.position([\(Double($0) * 2.2 - 4.4), 1, 0]).id(\"p\($0)\")" }.joined(separator: "\n")
        LoomScenePlugin.panelRasterBudget = 0
        defer { LoomScenePlugin.panelRasterBudget = 0.004 }
        let v = LoomView(document: try LoomCompiler.compile("Scene3D(camera: .perspective(fov: 50, position: [0, 2, 9], target: [0, 1, 0]), background: \"#000\") {\n\(panels)\n}.frame(width: 400, height: 240)"), frame: NSRect(x: 0, y: 0, width: 400, height: 240), trust: .app)
        v.startSources()
        v.updateNow()
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        guard p.renderer != nil else { throw XCTSkip("Metal unavailable") }
        var drawn = [p.panelTextures.values.filter { $0.current >= 0 }.count]
        while drawn.count < 7 {
            p.render(dt: 0)
            drawn.append(p.panelTextures.values.filter { $0.current >= 0 }.count)
        }
        XCTAssertEqual(Array(drawn.drop { $0 == 0 }.prefix(5)), [1, 2, 3, 4, 5], "one new panel per frame when the budget is spent, so a nightfall full of signs doesn't stall a frame")
        XCTAssertFalse(p.panelRastersDeferred)
    }

    func testTexturePanelsRedrawOnlyWhenTheirViewsChange() throws {
        let v = try view(ComposeTests.settings.replacingOccurrences(of: "Panel3D(width: 3)", with: "Panel3D(.texture, width: 3)") + "\nText(\"outside \\(taps)\")")
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        p.render(dt: 0)
        let card = try XCTUnwrap(v.element(withId: "card"))
        XCTAssertTrue(CATransform3DEqualToTransform(try XCTUnwrap(card.renderObject as? CALayer).transform, LoomScenePlugin.hiddenPanel), "the layers aren't composited")
        let hit = try XCTUnwrap(p.hitTransform(for: card))
        XCTAssertNotEqual(hit.m14, 0, "taps map through the projection")
        guard p.renderer != nil else { return }
        let t = try XCTUnwrap(p.panelTextures[ObjectIdentifier(card)])
        XCTAssertEqual(t.rasters, 1)
        XCTAssertGreaterThan(p.stats.panelTextureBytes, 0)
        XCTAssertLessThanOrEqual(p.stats.panelTextureBytes, LoomScenePlugin.panelTextureCap[.app]!)
        t.animateUntil = 0
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, 1, "an unchanged panel isn't redrawn")
        v.runtime.set("taps", .int(5))
        v.updateNow()
        t.animateUntil = 0
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, 1, "a change outside the panel doesn't redraw it")
        v.runtime.set("on", .bool(true))
        v.updateNow()
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, 2, "a change inside does")
    }

    func testStillTexturePanelsStopRedrawingAfterTheirChangeAndRedrawWhenContentsArrive() throws {
        let v = try view("state n = 0\nScene3D(camera: .perspective(fov: 45, position: [0, 2, 8], target: [0, 1, 0])) {\n    Panel3D(.texture, width: 3) { Text(\"count \\(n)\").padding(8) }.id(\"card\")\n}.frame(width: 400, height: 300)")
        let p = try XCTUnwrap(v.plugin(LoomScenePlugin.self))
        p.render(dt: 0)
        guard p.renderer != nil else { return }
        let card = try XCTUnwrap(v.element(withId: "card"))
        let t = try XCTUnwrap(p.panelTextures[ObjectIdentifier(card)])
        let first = t.rasters
        v.runtime.set("n", .int(1))
        v.updateNow()
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, first + 1, "a change inside redraws the panel")
        p.render(dt: 0)
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, first + 1, "with nothing animating inside, the panel stops redrawing right after its change")
        p.panelContentsChanged()
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, first + 2, "an image or text that arrives later redraws it once")
        p.render(dt: 0)
        XCTAssertEqual(t.rasters, first + 2)
    }

    func testScenesWithoutPanelsAndPhysicsWithoutBodiesKeepCulling() throws {
        let a = try view("Scene3D(camera: .ortho(size: 8)) { Mesh(.box) }.frame(height: 200)")
        XCTAssertNotNil(a.plugin(LoomScenePlugin.self))
        XCTAssertNil(a.renderer.composer)
        XCTAssertFalse(a.hitTransforms)
        let b = try view("import p2d\nPhysics { Button(\"Go\") { p2d.confetti() } }.frame(width: 300, height: 300)")
        XCTAssertNotNil(b.plugin(LoomPhysicsPlugin.self))
        XCTAssertNil(b.renderer.composer)
        let c = try view("VStack { Text(\"plain\") }")
        XCTAssertNil(c.composer)
    }

    func testBodiesTweenTheirOwnScaleWhileTheyFly() throws {
        LoomTransformComposer.now = { 0 }
        defer { LoomTransformComposer.now = { CACurrentMediaTime() } }
        let v = try view("""
        state big = false
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 40, height: 40).fill("#ff0000").offset(x: 100, y: 100).rotation(30).body(.dynamic).scale(big ? 2 : 1).animation(1).id("box")
        }.frame(width: 400, height: 400)
        """)
        let p = try XCTUnwrap(v.plugin(LoomPhysicsPlugin.self))
        let box = try XCTUnwrap(v.element(withId: "box"))
        let layer = try XCTUnwrap(box.renderObject as? CALayer)
        p.perform("p2d.velocity", [.string("box"), .double(50), .double(0)])
        for _ in 0..<30 { p.tick(1 / 60) }
        let before = layer.transform
        XCTAssertEqual(hypot(before.m11, before.m12), 1, accuracy: 1e-3)
        v.runtime.set("big", .bool(true))
        v.updateNow()
        LoomTransformComposer.now = { 0.5 }
        p.tick(1 / 60)
        let mid = layer.transform
        let midScale = hypot(mid.m11, mid.m12)
        XCTAssertGreaterThan(midScale, 1.2, "the scale tweens")
        XCTAssertLessThan(midScale, 1.9)
        XCTAssertEqual(atan2(mid.m12, mid.m11) * 180 / .pi, atan2(before.m12, before.m11) * 180 / .pi, accuracy: 3, "the body keeps its own angle")
        LoomTransformComposer.now = { 2 }
        p.tick(1 / 60)
        let end = layer.transform
        XCTAssertEqual(hypot(end.m11, end.m12), 2, accuracy: 1e-3)
        let centre = CGPoint(x: box.frame.midX + end.m41, y: box.frame.midY + end.m42)
        let corner = CGPoint(x: centre.x + 35, y: centre.y)
        XCTAssertTrue(v.hit(v.runtime.root, corner) { $0 === box }?.0 === box, "hit testing follows the composed transform")
    }

    func testNativeControlsInAPanelSitOnTheProjectedPanel() throws {
        final class Stub: LoomNativeControl {
            let view = NSView()
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        }
        let source = try XCTUnwrap(GalleryFixtures.page("loom3d-native")).source
        let ignored = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
        defer { LoomView.framesIgnoreOcclusion = ignored }
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.toggle], makeNativeControl: { _, _ in Stub() })
        let window = NSWindow(contentRect: NSRect(x: -14000, y: 40, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        window.orderFrontRegardless()
        let v = LoomView(document: try LoomCompiler.compile(source), context: context, frame: .zero, trust: .app)
        v.updateNow()
        window.contentView?.addSubview(v)
        v.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        v.updateNow()
        let toggle = try XCTUnwrap(v.element(withId: "panel.sounds"))
        let native = try XCTUnwrap(v.nativeView(for: toggle))
        let card = try XCTUnwrap(v.element(withId: "panel"))
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            if let placed = v.renderer.layerFrameInRoot(toggle), placed.width > 1,
               ((card.renderObject as? CALayer)?.transform.m14 ?? 0) != 0,
               abs(native.frame.minX - placed.minX) <= 0.5,
               abs(native.frame.minY - placed.minY) <= 0.5 {
                break
            }
            RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01))
        }
        let placed = try XCTUnwrap(v.renderer.layerFrameInRoot(toggle))
        XCTAssertNotEqual((card.renderObject as? CALayer)?.transform.m14 ?? 0, 0, "the frame clock projected the panel")
        XCTAssertEqual(native.frame.minX, placed.minX, accuracy: 0.5, "the native switch follows its toggle once the frame clock has projected the panel and the panel content has settled, without waiting for a document update")
        XCTAssertEqual(native.frame.minY, placed.minY, accuracy: 0.5)
        XCTAssertGreaterThan(native.frame.minX, v.renderedFrame(card).midX, "the switch is at the trailing side of the panel")
    }
}
