import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class GlassOutlineTests: XCTestCase {
    func testTemplateReplacesRoundedFallbackWithoutClippingItsLayers() throws {
        let cache = LoomGlassTemplates.cache
        let available = LoomGlassTemplates.available
        defer {
            LoomGlassTemplates.cache = cache
            LoomGlassTemplates.available = available
        }
        let day = LoomGlassKey(dark: false, tint: [])
        let night = LoomGlassKey(dark: true, tint: [])
        let part = CALayer()
        part.frame = LoomGlassTemplatePlan.templateBounds
        part.cornerRadius = LoomGlassTemplatePlan.templateCornerRadius
        LoomGlassTemplates.cache = [night: try NSKeyedArchiver.archivedData(withRootObject: [part], requiringSecureCoding: false)]
        LoomGlassTemplates.available = false

        let glass = LoomGlass()
        let tint = LoomTheme.rgb(0x567890)
        let border = LoomTheme.rgb(0xFFFFFF)
        let size = CGSize(width: 120, height: 40)
        glass.configure(key: day, tint: tint, border: border)
        glass.layout(size: size, radius: 8, curve: nil)
        glass.layout(size: size, radius: 12, curve: .standard)
        XCTAssertTrue(glass.root.masksToBounds)
        XCTAssertEqual(glass.root.cornerRadius, 12)
        XCTAssertNotNil(glass.root.animation(forKey: "cornerRadius"))

        glass.configure(key: night, tint: tint, border: border)
        glass.layout(size: size, radius: 16, curve: nil)
        let layer = try XCTUnwrap(glass.root.sublayers?.first)
        XCTAssertFalse(glass.root.masksToBounds)
        XCTAssertEqual(glass.root.cornerRadius, 0)
        XCTAssertNil(glass.root.animation(forKey: "cornerRadius"))
        XCTAssertNil(glass.root.backgroundColor)
        XCTAssertNil(glass.root.backgroundFilters)
        XCTAssertEqual(glass.root.borderWidth, 0)
        XCTAssertEqual(layer.cornerRadius, 16)
        XCTAssertEqual(layer.frame.size, size)
        glass.configure(key: night, tint: tint, border: border)
        XCTAssertTrue(glass.root.sublayers?.first === layer)

        glass.configure(key: day, tint: tint, border: border)
        XCTAssertNil(layer.superlayer)
        XCTAssertTrue(glass.root.masksToBounds)
        XCTAssertEqual(glass.root.backgroundColor, tint)
        XCTAssertEqual(glass.root.borderWidth, 0.5)
    }

    func testFallbackReusesItsOutlineAndRestoresTheRoundedFill() throws {
        let glass = LoomGlass()
        let tint = LoomTheme.rgb(0x567890)
        let other = LoomTheme.rgb(0xABCDEF)
        glass.configure(key: LoomGlassKey(dark: false, tint: [], shaped: true), tint: tint, border: other)
        glass.layout(size: CGSize(width: 50, height: 30), radius: 8, curve: nil)
        let path = CGPath(rect: glass.root.bounds, transform: nil)
        glass.outline(path, tint: tint)
        let fill = try XCTUnwrap(glass.root.sublayers?.first as? LoomGlassOutlineMask)
        XCTAssertFalse(glass.root.masksToBounds)
        XCTAssertNil(glass.root.backgroundColor)
        XCTAssertEqual(glass.root.borderWidth, 0)
        glass.outline(path, tint: other)
        XCTAssertTrue(glass.root.sublayers?.first === fill)
        XCTAssertEqual(fill.fillColor, other)
        glass.outline(nil, tint: tint)
        XCTAssertNil(fill.superlayer)
        XCTAssertTrue(glass.root.masksToBounds)
        XCTAssertEqual(glass.root.backgroundColor, tint)
        XCTAssertEqual(glass.root.borderWidth, 0.5)
    }

    private func render(_ source: String) throws -> (LoomView, NSWindow) {
        let view = try loomView(source, width: 300, height: 200, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func testScaleKeepsGlassMountedAndResizesItWithContent() throws {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        let surface = try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()")
        context.makeGlass = { _ in LoomDocumentModalView.HostedControl(view: LoomView(document: surface)) }
        let frame = CGRect(x: 0, y: 0, width: 800, height: 640)
        let window = makeWindow(frame: frame)
        defer { window.close() }
        let controller = LoomWindowScale()
        controller.install(on: window, percent: 100) { _ in .zero }
        let view = LoomView(document: try LoomCompiler.compile("""
        HStack(spacing: 20) {
            Text("Previous Tip").fillWidth().frame(height: 32).glass(radius: 16, interactive: true).id("previous")
            Text("Next Tip").fillWidth().frame(height: 32).glass(radius: 16, interactive: true).id("next")
        }.fillWidth().keyframes(opacity: [0, 1], duration: 0.2).id("navigation")
        """), context: context, frame: frame)
        view.autoresizingMask = [.width, .height]
        window.contentView?.addSubview(view)
        controller.attach(view, to: window)
        view.updateNow()
        let buttons = try ["previous", "next"].map { id in
            let owner = try layer(view, id: id)
            return (id, owner, try XCTUnwrap(owner.surface?.hostedGlass))
        }
        let detaches = view.layerDetaches
        let navigation = try layer(view, id: "navigation")
        func checkButtons() throws {
            XCTAssertTrue(try layer(view, id: "navigation") === navigation)
            XCTAssertEqual(navigation.animationKeys() ?? [], [])
            XCTAssertEqual(navigation.opacity, 1)
            XCTAssertEqual(view.layerDetaches, detaches)
            for (id, owner, slot) in buttons {
                XCTAssertTrue(try layer(view, id: id) === owner)
                XCTAssertTrue(owner.surface?.hostedGlass === slot)
                XCTAssertTrue(slot.layer?.superlayer === owner)
                XCTAssertEqual(slot.glass.view.frame.size, owner.bounds.size)
                XCTAssertEqual(owner.contentsScale, controller.metrics(for: window).density)
                XCTAssertEqual(owner.bounds.width, (view.bounds.width - 20) / 2, accuracy: 1)
                XCTAssertEqual(slot.layer?.animationKeys() ?? [], [])
            }
        }
        for percent in [110, 125, 150, 175, 200, 100] {
            controller.setPercent(percent)
            try checkButtons()
            var theme = view.theme
            theme.imageScale = controller.metrics(for: window).density
            view.theme = theme
            view.updateNow()
            try checkButtons()
        }
    }

    func testGlassOnAPathTakesThePathShapeAndARoundedRectDoesNot() throws {
        let (view, window) = try render("""
        VStack(spacing: 10) {
            Path("M0 0 L100 0 L100 30 L60 30 L50 40 L40 30 L0 30 Z").frame(width: 100, height: 40).glass(radius: 10, tint: "card", tintAlpha: 0.9).id("bubble")
            Rect().frame(width: 100, height: 40).glass(radius: 10).id("plain")
        }
        """)
        defer { window.close() }
        #if LOOM_NO_SWIFT_ENGINE
        let mask = try XCTUnwrap(view.rustPage?.layers(id: "bubble").compactMap { $0 as? CAShapeLayer }.first)
        let root: CALayer = mask
        #else
        let root = try XCTUnwrap(try layer(view, id: "bubble").surface?.glass).root
        let mask = try XCTUnwrap(root.mask as? CAShapeLayer)
        #endif
        let box = try XCTUnwrap(mask.path?.boundingBoxOfPath)
        XCTAssertEqual(box.width, 100, accuracy: 0.01)
        XCTAssertEqual(box.height, 40, accuracy: 0.01)
        let flipped = root.isGeometryFlipped
        let tip = flipped ? CGPoint(x: 50, y: 1) : CGPoint(x: 50, y: 39)
        let corner = flipped ? CGPoint(x: 10, y: 5) : CGPoint(x: 10, y: 35)
        XCTAssertTrue(mask.path?.contains(tip) == true)
        XCTAssertFalse(mask.path?.contains(corner) == true)
        XCTAssertNil(root.backgroundColor)
        let plain = try XCTUnwrap(try layer(view, id: "plain").surface?.glass)
        XCTAssertNil(plain.root.mask)
    }

    func testDrawnGlassKeepsATintOfItsOwnAndChromeFollowsTheBackground() throws {
        let (view, window) = try render("""
        Rect().frame(width: 100, height: 40).glass(tint: [0, 0, 1, 0.5], tintAlpha: 0, customTint: true, appearance: "chrome").id("glass")
        """)
        defer { window.close() }
        XCTAssertEqual(try layer(view, id: "glass").surface?.glass?.key, LoomGlassKey(dark: false, tint: [0, 0, 1, 0.5]))
        var theme = LoomTheme.light
        theme.colors["background"] = LoomTheme.rgb(0x000000)
        view.theme = theme
        view.updateNow()
        XCTAssertEqual(try layer(view, id: "glass").surface?.glass?.key, LoomGlassKey(dark: true, tint: [0, 0, 1, 0.5]))
    }

    func testParsedPathsAreSharedForTheSameDataAndLongDataIsNotKept() throws {
        let data = "M0 0 L100 0 L100 30 L60 30 L50 40 L40 30 L0 30 Z"
        let first = try XCTUnwrap(LoomPathData.path(data))
        let second = try XCTUnwrap(LoomPathData.path(data))
        XCTAssertTrue(first === second)
        XCTAssertEqual(first.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 100, height: 40))
        let other = try XCTUnwrap(LoomPathData.path("M0 0 L10 0 L10 10 Z"))
        XCTAssertFalse(other === first)
        let long = "M0 0" + String(repeating: " L1 1", count: LoomPathData.parsedPathMaxBytes / 5 + 1)
        let longFirst = try XCTUnwrap(LoomPathData.path(long))
        let longSecond = try XCTUnwrap(LoomPathData.path(long))
        XCTAssertFalse(longFirst === longSecond)
        XCTAssertNil(LoomPathData.path("M0 0 X"))
    }
}

extension LoomDocumentModalView.HostedControl: LoomHostedGlass {
    public func update(_ spec: LoomGlassSpec, size: CGSize, transition: LoomGlassTransition?) {
        view.frame = CGRect(origin: .zero, size: size)
    }
}

final class HostedGlassSlotTests: XCTestCase {
    private final class Surface: LoomLayerSlot, LoomHostedGlass {
        var providesHost = false
        func update(_ spec: LoomGlassSpec, size: CGSize, transition: LoomGlassTransition?) {}
    }

    @MainActor func testMissingOrIncompatibleRootDoesNotAttachGlass() {
        let surface = Surface(), owner = LoomLayer()
        let renderer = LoomPipelineHost(theme: .light, root: CALayer())
        let slot = LoomHostedGlassSlot(surface, poolKey: "test")
        XCTAssertNil(slot.mount(in: renderer, owner: owner))
        let container = LoomLayerSlot()
        renderer.hostView = container.view
        XCTAssertNil(slot.mount(in: renderer, owner: owner))
        XCTAssertTrue(container.view.subviews.isEmpty)
        XCTAssertNil(surface.view.superview)
        XCTAssertNil(slot.layer)
    }

    @MainActor func testProvidedHostRestoresLayerOrderAndClearsClippingOnUnmount() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), rendersInitially: false)
        let root = try XCTUnwrap(view.layer as? LoomRootLayer)
        let surface = Surface()
        surface.providesHost = true
        let slot = LoomHostedGlassSlot(surface, poolKey: "test")
        let first = LoomLayer(), second = LoomLayer()
        let layer = try XCTUnwrap(slot.mount(in: view.renderer, owner: first))
        XCTAssertTrue(layer === surface.view.layer)
        XCTAssertTrue(surface.view.superview === view)
        XCTAssertTrue(root.isPinned(layer))
        let frame = surface.view.frame
        slot.resizeWrapper(CGSize(width: 120, height: 48))
        XCTAssertEqual(surface.view.frame, frame)
        first.insertSublayer(CALayer(), at: 0)
        XCTAssertTrue(slot.mount(in: view.renderer, owner: first) === layer)
        XCTAssertTrue(first.sublayers?.first === layer)
        XCTAssertTrue(slot.mount(in: view.renderer, owner: second) === layer)
        XCTAssertTrue(second.sublayers?.first === layer)
        XCTAssertEqual(view.subviews.filter { $0 === surface.view }.count, 1)
        layer.mask = CALayer()
        layer.cornerRadius = 9
        layer.masksToBounds = true
        slot.unmount(from: root)
        slot.unmount(from: root)
        XCTAssertFalse(root.isPinned(layer))
        XCTAssertNil(slot.layer)
        XCTAssertNil(surface.view.superview)
        XCTAssertNil(layer.superlayer)
        XCTAssertNil(layer.mask)
        XCTAssertEqual(layer.cornerRadius, 0)
        XCTAssertFalse(layer.masksToBounds)
    }

    @MainActor func testWrapperIsReusedAndDoesNotInterceptHitsOrExposeAccessibilityChildren() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), rendersInitially: false)
        let root = try XCTUnwrap(view.layer as? LoomRootLayer)
        let surface = Surface(), owner = LoomLayer()
        let slot = LoomHostedGlassSlot(surface, poolKey: "test")
        let layer = try XCTUnwrap(slot.mount(in: view.renderer, owner: owner))
        let wrapper = try XCTUnwrap(surface.view.superview)
        XCTAssertTrue(wrapper.superview === view)
        XCTAssertTrue(wrapper.layer === layer)
        let size = CGSize(width: 120, height: 48)
        slot.resizeWrapper(size)
        XCTAssertEqual(wrapper.frame, CGRect(origin: .zero, size: size))
        XCTAssertNil(wrapper.hitTest(CGPoint(x: 10, y: 10)))
        XCTAssertFalse(wrapper.isAccessibilityElement())
        XCTAssertNil(wrapper.accessibilityChildren())
        let mask = CALayer()
        surface.view.layer?.mask = mask
        slot.unmount(from: root)
        XCTAssertFalse(root.isPinned(layer))
        XCTAssertNil(wrapper.superview)
        XCTAssertTrue(surface.view.layer?.mask === mask)
        let remounted = try XCTUnwrap(slot.mount(in: view.renderer, owner: owner))
        XCTAssertTrue(surface.view.superview === wrapper)
        XCTAssertTrue(root.isPinned(remounted))
        slot.unmount(from: root)
    }
}
