import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class MetalTabBarTests: LoomUITestCase {
    private var saved: (Bool, () -> Bool, CGColorSpace?, Bool) = (false, { false }, nil, false)

    override func setUpWithError() throws {
        saved = (LoomMetalGlass.enabled, LoomMetalGlass.reduceTransparency, LoomMetalGlass.workingSpace, LoomMetalGlass.stills)
        LoomMetalGlass.enabled = true
        LoomMetalGlass.reduceTransparency = { false }
        LoomMetalGlass.workingSpace = nil
        LoomMetalGlass.stills = true
        LoomTabGroup.install()
        LoomTabGroup.reduceMotion = { false }
        LoomTabGroup.lensEnabled = { true }
        guard LoomShaders.isAvailable, #available(macOS 10.14, *), LoomMetalGlassPipelines.shared != nil else { throw XCTSkip("Metal glass pipelines unavailable") }
    }

    override func tearDown() {
        (LoomMetalGlass.enabled, LoomMetalGlass.reduceTransparency, LoomMetalGlass.workingSpace, LoomMetalGlass.stills) = saved
        LoomTabGroup.reduceMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        LoomTabGroup.lensEnabled = { !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency }
        super.tearDown()
    }

    private static let bands = """
        VStack(spacing: 0) {
            for i in range(15) key i {
                Rect().fill(i % 3 == 0 ? "#C02040" : (i % 3 == 1 ? "#20A060" : "#3050D0")).frame(width: 400, height: 20)
            }
        }
    """

    private static let glass = "ZStack {}.frame(width: 200, height: 48).glass(radius: 24).offset(x: 100, y: 205).id(\"glass\")"

    private func view(_ body: String, state: String = "", height: CGFloat = 300) throws -> LoomView {
        let source = state + "\nZStack(alignment: .topLeading) {\n" + body + "\n}.frame(width: 400, height: \(Int(height)))"
        return LoomView(document: try Document(data: LoomCompiler.compile(source).encoded()), theme: LoomTheme.light,
                        frame: NSRect(x: 0, y: 0, width: 400, height: height))
    }

    private func show(_ view: LoomView) {
        keepWindow(view)
    }

    private func spin() { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.2)) }

    private func element(_ view: LoomView, id: String) -> Element? {
        var found: Element?
        view.runtime.root.forEachDescendant { if found == nil, $0.style.id == id { found = $0 } }
        return found
    }

    private func bytes(_ contents: Any?) throws -> (width: Int, height: Int, data: [UInt8]) {
        let object = try XCTUnwrap(contents as AnyObject?)
        let image: CGImage
        if let surface = contents as? IOSurface {
            let picture = CIImage(ioSurface: surface)
            image = try XCTUnwrap(CIContext(options: [.workingColorSpace: NSNull()]).createCGImage(picture, from: picture.extent))
        } else {
            XCTAssertEqual(CFGetTypeID(object), CGImage.typeID)
            image = object as! CGImage
        }
        var data = [UInt8](repeating: 0, count: image.width * image.height * 4)
        let context = try XCTUnwrap(CGContext(data: &data, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4,
                                              space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return (image.width, image.height, data)
    }

    private func glassBytes(_ view: LoomView) throws -> (width: Int, height: Int, data: [UInt8]) {
        let layer = try XCTUnwrap(element(view, id: "glass")?.renderObject as? LoomLayer)
        return try bytes(XCTUnwrap(layer.surface?.metalGlass?.group).output.contents)
    }

    func testGlassInANestedViewSeesTheViewBehindIt() throws {
        LoomMetalGlass.stills = false
        let single = try view(MetalTabBarTests.bands + "\n" + MetalTabBarTests.glass)
        show(single)
        single.updateNow()
        spin()
        let outer = try view(MetalTabBarTests.bands), inner = try view(MetalTabBarTests.glass)
        show(outer)
        inner.backgroundToken = ""
        outer.addSubview(inner)
        outer.updateNow()
        inner.updateNow()
        spin()
        let alone = try view(MetalTabBarTests.glass)
        show(alone)
        alone.updateNow()
        spin()
        for view in [single, inner, alone] {
            view.renderer.drawMetalGlass(still: false)
            spin()
        }
        let expected = try glassBytes(single), nested = try glassBytes(inner), blank = try glassBytes(alone)
        XCTAssertEqual(nested.width, expected.width)
        XCTAssertEqual(nested.height, expected.height)
        XCTAssertEqual(nested.data, expected.data)
        XCTAssertNotEqual(blank.data, expected.data)
    }

    func testGlassWorksInTheDisplaysSpaceWhateverTheWindowIsTagged() throws {
        let view = try view(MetalTabBarTests.glass)
        show(view)
        let window = try XCTUnwrap(view.window), screen = try XCTUnwrap(window.screen?.colorSpace?.cgColorSpace)
        let expected = LoomMetalGlassSpace.of(screen)
        for tag in [NSColorSpace.sRGB, NSColorSpace.displayP3] {
            window.colorSpace = tag
            XCTAssertEqual(LoomMetalGlassSpace.shown(window.shownColorSpace).name, expected.name)
            XCTAssertEqual(LoomMetalGlassSpace.shown(under: try XCTUnwrap(element(view, id: "glass")?.renderObject as? CALayer)).name, expected.name)
        }
        XCTAssertEqual(LoomMetalGlassSpace.shown(nil).name, LoomMetalGlassSpace.sRGB.name)
    }

    func testGlassThatMatchesThePageStaysSolid() throws {
        defer { LoomGlassSetup.baseTint = nil }
        LoomGlassSetup.baseTint = { _, _ in CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1) }
        LoomMetalGlass.stills = false
        let view = try view("Rect().fill(\"#FFFFFF\").frame(width: 400, height: 300)\n" + MetalTabBarTests.glass)
        show(view)
        view.updateNow()
        spin()
        view.renderer.drawMetalGlass(still: false)
        spin()
        let layer = try XCTUnwrap(element(view, id: "glass")?.renderObject as? LoomLayer)
        let output = try XCTUnwrap(layer.surface?.metalGlass?.group).output, picture = try bytes(output.contents)
        func alpha(_ x: CGFloat, _ y: CGFloat) -> UInt8 {
            let p = output.convert(CGPoint(x: x, y: y), from: layer), scale = output.contentsScale
            return picture.data[(Int(p.y * scale) * picture.width + Int(p.x * scale)) * 4 + 3]
        }
        for point in [(100, 24), (4, 24), (196, 24), (100, 3), (100, 45), (12, 12)] { XCTAssertEqual(alpha(CGFloat(point.0), CGFloat(point.1)), 255, "\(point)") }
        XCTAssertEqual(picture.data[3], 0)
    }

    func testAPressedBarRedrawsItsGlassAsItGrows() throws {
        LoomMetalGlass.stills = false
        let tabs = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                for i in range(3) key i {
                    ZStack {}.frame(width: 100, height: 40).margin(leading: 4 + i * 100, top: 4).background("#00000000").id("tabs.item." + str(i))
                        .accessibility(str(i), role: "radioButton", value: i == 0)
                }
            }.id("tabs.items").frame(width: 308, height: 48).background("#00000000")
        }.id("tabs").frame(width: 308, height: 48).glass(radius: 24).margin(leading: 46, top: 100).accessibility("Tabs", role: "tabGroup")
        """
        let view = try view(tabs, state: "meta tabGroup = \"tabs\"\nmeta tabGroupState = \"group\"\nmeta tabGroupElasticSelection = true\nstate group = [\"selected\": 0, \"reorder\": true, \"hidden\": false]", height: 200)
        show(view)
        view.updateNow()
        spin()
        let output = try XCTUnwrap((element(view, id: "tabs")?.renderObject as? LoomLayer)?.surface?.metalGlass?.group).output
        let resting = try bytes(output.contents).width
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(NSPoint(x: 100, y: 124), to: nil), modifierFlags: [], timestamp: 0,
                                             windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        view.mouseDown(with: try mouse(.leftMouseDown))
        spin()
        XCTAssertGreaterThan(try bytes(output.contents).width, resting)
        let glass = try XCTUnwrap((element(view, id: "tabs")?.renderObject as? LoomLayer)?.surface?.metalGlass)
        let glow = try XCTUnwrap(glass.pressState), expected = LoomGlassTouchPlan.barGlow(height: 48)
        XCTAssertEqual(glow.bigGlowOpacity, expected.bigGlowLevel, accuracy: 0.05)
        XCTAssertEqual(glow.glowOpacity, expected.glowLevel, accuracy: 0.02)
        XCTAssertEqual(glow.scale, 1)
        view.mouseUp(with: try mouse(.leftMouseUp))
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 1.5))
        XCTAssertNil(glass.pressState)
        XCTAssertFalse(glass.glowsOnly)
    }

    func testSegmentLabelsStandUpright() throws {
        let place = try XCTUnwrap(LoomGlassLabelPlacement("T", advance: LoomGlassSegmentedText.advance("T"), origin: CGPoint(x: 10, y: 20), scale: 2, light: false))
        let context = try XCTUnwrap(LoomGlassLabelRaster().draw("T", at: place, scale: 2, light: false))
        let coverage = try XCTUnwrap(context.loomCoverage)
        let rows = (0..<place.height).map { y in coverage[(y * place.width)..<((y + 1) * place.width)].filter { $0 > 127 }.count }
        let inked = rows.filter { $0 > 0 }
        XCTAssertGreaterThan(try XCTUnwrap(inked.first), 2 * (try XCTUnwrap(inked.last)))
    }

    func testUntintedGlassTakesTheHostsBaseTint() throws {
        defer { LoomGlassSetup.baseTint = nil }
        LoomGlassSetup.baseTint = { _, appearance in CGColor(srgbRed: appearance == "dark" ? 0 : 1, green: 0, blue: 0, alpha: 1) }
        func tint(_ options: String) throws -> [Double]? {
            let view = try view("ZStack {}.frame(width: 200, height: 48).glass(radius: 24\(options)).id(\"glass\")")
            show(view)
            view.updateNow()
            return try XCTUnwrap((element(view, id: "glass")?.renderObject as? LoomLayer)?.surface?.metalGlass).look.tint
        }
        XCTAssertEqual(try tint(""), [1, 0, 0, 0.3])
        XCTAssertEqual(try tint(", tintAlpha: 0.15"), [1, 0, 0, 0.15])
        XCTAssertEqual(try tint(", appearance: \"dark\""), [0, 0, 0, 0.3])
        XCTAssertEqual(try tint(", tint: \"#0000ff\"")?.prefix(3), [0, 0, 1])
        XCTAssertEqual(try tint(", tint: [0, 0, 1, 0.5], tintAlpha: 0, customTint: true"), [0, 0, 1, 0.5])
        XCTAssertEqual(try tint(", tint: [0, 0, 1, 0.5], tintAlpha: 9"), [0, 0, 1, 1])
        LoomGlassSetup.baseTint = nil
        XCTAssertNil(try tint(""))
    }

    func testTheLiftedLensDrawsTheTabsInsideItAboveThem() throws {
        let tabs = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                for i in range(4) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#ff0000").frame(width: 20, height: 20).offset(x: 39, y: 10)
                    }.frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).background("#00000000").id("tabs.item." + str(i))
                        .accessibility(str(i), role: "radioButton", value: i == 0)
                }
            }.id("tabs.items").frame(width: 400, height: 48).background("#00000000")
        }.id("tabs").frame(width: 400, height: 48).background("#00000000").margin(leading: 0, top: 100).accessibility("Tabs", role: "tabGroup")
        """
        let view = try view(tabs, state: "meta tabGroup = \"tabs\"\nmeta tabGroupState = \"group\"\nstate group = [\"selected\": 0, \"reorder\": false, \"hidden\": false]", height: 200)
        show(view)
        view.updateNow()
        spin()
        let items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
        func raised() -> LoomMetalGlassLayer? {
            let layers = items.superlayer?.sublayers ?? []
            guard let index = layers.firstIndex(of: items), index + 1 < layers.count else { return nil }
            return layers[index + 1] as? LoomMetalGlassLayer
        }
        XCTAssertNil(raised()?.contents)
        let point = view.convert(NSPoint(x: 53, y: 124), to: nil)
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: view.window?.windowNumber ?? 0, context: nil,
                                             eventNumber: 0, clickCount: 1, pressure: 1))
        }
        view.mouseDown(with: try mouse(.leftMouseDown))
        spin()
        let overlay = try XCTUnwrap(raised()), picture = try bytes(overlay.contents)
        func pixel(_ x: CGFloat, _ y: CGFloat) -> [UInt8] {
            let p = overlay.convert(CGPoint(x: x, y: y), from: items), scale = overlay.contentsScale
            let i = (Int(p.y * scale) * picture.width + Int(p.x * scale)) * 4
            return Array(picture.data[i..<i + 4])
        }
        let inside = pixel(53, 24), grown = pixel(43 - 0.5, 24)
        XCTAssertEqual(inside[3], 255)
        XCTAssertGreaterThan(Int(inside[0]) - Int(inside[1]), 120)
        XCTAssertGreaterThan(Int(grown[0]) - Int(grown[1]), 60)
        XCTAssertEqual(pixel(15, 24)[3], 255)
        view.mouseUp(with: try mouse(.leftMouseUp))
        spin()
        XCTAssertNil(raised()?.contents)
    }

    private func elasticTabs(icons: Bool = false, selects: Bool = false, reorder: Bool = false) throws -> LoomView {
        let icon = ##"ZStack { Rect().fill("#808080").frame(width: 20, height: 20) }.margin(leading: 39, top: 10).background("#00000000").id("tabs.icon." + str(i))"##
        let view = try view("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                for i in range(4) key i {
                    ZStack(alignment: .topLeading) { \(icons ? icon : "") }.frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).background("#00000000").id("tabs.item." + str(i))
                        .accessibility(str(i), role: "radioButton", value: i == \(selects ? "group.selected" : "0"))
                }
            }.id("tabs.items").frame(width: 400, height: 48).background("#00000000")
        }.id("tabs").frame(width: 400, height: 48).glass(radius: 24).margin(leading: 0, top: 100).accessibility("Tabs", role: "tabGroup")
        """, state: """
        meta tabGroup = "tabs"
        meta tabGroupState = "group"
        meta tabGroupElasticSelection = true
        \(icons ? "meta tabGroupInk = \"text\"\nmeta tabGroupSelectedInk = \"accent\"" : "")
        state group = ["selected": 0, "reorder": \(reorder), "hidden": false]
        \(selects ? "on tabSelect(index, dragged) { group = [\"selected\": index, \"reorder\": false, \"hidden\": false] }" : "")
        """, height: 200)
        show(view)
        view.updateNow()
        spin()
        return view
    }

    func testAnElasticBarRecolorsTheIconsUnderTheLensAndMovesInWholePoints() throws {
        let view = try elasticTabs(icons: true)
        let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self)), items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
        let overlay = try XCTUnwrap(items.superlayer?.sublayers?.drop { $0 !== items }.dropFirst().first as? LoomMetalGlassLayer)
        XCTAssertNil(overlay.contents)
        let metal = try XCTUnwrap(plugin.lens?.metal)
        XCTAssertEqual(metal.ink?.icons.count, 4)
        plugin.beginSelection(at: CGPoint(x: 53, y: 24), timestamp: 1)
        plugin.updateSelection(at: CGPoint(x: 60, y: 24), timestamp: 100)
        let held = plugin.selectionFrame
        plugin.updateSelection(at: CGPoint(x: 60.4, y: 24), timestamp: 100)
        XCTAssertEqual(plugin.selectionFrame, held)
        plugin.updateSelection(at: CGPoint(x: 61, y: 24), timestamp: 100)
        XCTAssertNotEqual(plugin.selectionFrame, held)
        plugin.updateSelection(at: CGPoint(x: 53, y: 24), timestamp: 100)
        spin()
        let picture = try bytes(overlay.contents)
        func pixel(_ x: CGFloat) -> [Int] {
            let p = overlay.convert(CGPoint(x: x, y: 24), from: items), scale = overlay.contentsScale
            let i = (Int(p.y * scale) * picture.width + Int(p.x * scale)) * 4
            return picture.data[i..<i + 4].map(Int.init)
        }
        let inside = pixel(53), outside = pixel(249)
        XCTAssertNotEqual(metal.ink?.selected, metal.ink?.neutral)
        XCTAssertGreaterThan(inside[2] - inside[0], 120)
        XCTAssertLessThan(outside.prefix(3).max() ?? 255, 60)
        XCTAssertEqual(outside[3], 255)
        plugin.endSelection(at: CGPoint(x: 53, y: 24))
        spin()
        XCTAssertNil(overlay.contents)
    }

    func testAPressThatTurnsTheLensOnLiftsItLikeEveryOtherPress() throws {
        var frames: [CGRect] = [], springs: [CGFloat?] = []
        for enabled in [true, false] {
            LoomTabGroup.lensEnabled = { enabled }
            let view = try elasticTabs()
            LoomTabGroup.lensEnabled = { true }
            let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self))
            plugin.beginSelection(at: CGPoint(x: 151, y: 24), timestamp: 1)
            springs.append(((plugin.group?.renderObject as? CALayer)?.animation(forKey: LoomGlassTouch.key) as? CASpringAnimation)?.stiffness)
            plugin.updateSelection(at: CGPoint(x: 151, y: 24), timestamp: 2)
            frames.append(plugin.selectionFrame)
            plugin.cancelSelection(animated: false)
        }
        XCTAssertEqual(frames[0], frames[1])
        XCTAssertEqual(springs, [411, 411])
    }

    func testTheIconUnderTheLensUsesTheColorsOfTheScreen() throws {
        LoomMetalGlass.stills = false
        let before = LoomMetalGlass.workingSpace
        defer { LoomMetalGlass.workingSpace = before }
        func icon(on space: CGColorSpace) throws -> [CGFloat] {
            LoomMetalGlass.workingSpace = space
            let view = try elasticTabs(icons: true)
            let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self)), items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
            let overlay = try XCTUnwrap(items.superlayer?.sublayers?.drop { $0 !== items }.dropFirst().first as? LoomMetalGlassLayer)
            plugin.beginSelection(at: CGPoint(x: 53, y: 24), timestamp: 1)
            for _ in 0..<6 { spin() }
            let picture = try bytes(overlay.contents), p = overlay.convert(CGPoint(x: 53, y: 24), from: items), scale = overlay.contentsScale
            let i = (Int(p.y * scale) * picture.width + Int(p.x * scale)) * 4
            plugin.cancelSelection(animated: false)
            return picture.data[i..<i + 3].map { CGFloat($0) / 255 }
        }
        let wide = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let plain = try icon(on: LoomRasterSpace.sRGB), shown = try icon(on: wide)
        let color = try XCTUnwrap(CGColor(colorSpace: LoomRasterSpace.sRGB, components: plain + [1])?.converted(to: wide, intent: .relativeColorimetric, options: nil)?.components)
        XCTAssertGreaterThan(abs(color[0] - plain[0]), 0.05)
        for i in 0..<3 { XCTAssertEqual(shown[i], color[i], accuracy: 0.03) }
    }

    func testTheHighlightIsNotDrawnTwiceWhenThePressStarts() throws {
        LoomMetalGlass.stills = false
        for (from, to) in [(53.0, 53.0), (53.0, 347.0)] {
            let view = try elasticTabs()
            for _ in 0..<3 { spin() }
            let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self)), items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
            let overlay = try XCTUnwrap(items.superlayer?.sublayers?.drop { $0 !== items }.dropFirst().first as? LoomMetalGlassLayer)
            let group = try XCTUnwrap((plugin.group?.renderObject as? LoomLayer)?.surface?.metalGlass?.group)
            func red(_ layer: CALayer, _ x: Double) throws -> Int {
                let picture = try bytes(layer.contents), p = layer.convert(CGPoint(x: x, y: 24), from: items), scale = layer.contentsScale
                return Int(picture.data[(Int(p.y * scale) * picture.width + Int(p.x * scale)) * 4])
            }
            let rest = try red(group.output, from), bar = try red(group.output, 200)
            XCTAssertGreaterThan(abs(rest - bar), 10)
            plugin.beginSelection(at: CGPoint(x: to, y: 24), timestamp: 1)
            for _ in 0..<400 where overlay.contents == nil { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.002)) }
            let first = try red(overlay, from)
            XCTAssertLessThan(abs(first - bar), abs(rest - bar) + 6)
            plugin.cancelSelection(animated: false)
        }
    }

    func testTheHighlightReturnsAfterATabIsMoved() throws {
        LoomMetalGlass.stills = false
        let view = try elasticTabs(reorder: true)
        let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self))
        func glass() -> LoomMetalGlass? { (plugin.group?.renderObject as? LoomLayer)?.surface?.metalGlass }
        let resting = try XCTUnwrap(glass()?.highlight)
        plugin.beginSelection(at: CGPoint(x: 249, y: 24), timestamp: 1)
        for _ in 0..<4 { spin() }
        for x in [240.0, 210, 200] {
            plugin.updateSelection(at: CGPoint(x: x, y: 24), timestamp: 100)
            spin()
        }
        XCTAssertNotNil(plugin.gesture.flatMap { $0.reordersTabs ? $0 : nil })
        XCTAssertNil(glass()?.highlight)
        plugin.endSelection(at: CGPoint(x: 249, y: 24))
        for _ in 0..<8 { spin() }
        let returned = try XCTUnwrap(glass()?.highlight)
        XCTAssertEqual(returned.minX, resting.minX, accuracy: 0.01)
        XCTAssertEqual(returned.width, resting.width, accuracy: 0.01)
        XCTAssertNotNil(glass()?.shownHighlight)
    }

    func testIconMasksRefreshBothTexturesAfterGeometryAndAnimationChanges() throws {
        guard #available(macOS 10.14, *), let gpu = LoomMetalGlassPipelines.shared else { throw XCTSkip("Metal unavailable") }
        let root = CALayer(), host = LoomLayer(), icon = CALayer(), child = CALayer()
        let glass = LoomMetalGlass(layer: host)
        root.bounds = CGRect(x: 0, y: 0, width: 512, height: 320)
        host.frame = CGRect(x: 164, y: 96, width: 152, height: 60)
        root.addSublayer(host)
        glass.own.add(glass)
        glass.own.mount(on: host)
        icon.frame = CGRect(x: 170, y: 101, width: 65, height: 42)
        root.addSublayer(icon)
        child.frame = CGRect(x: 0, y: 0, width: 52, height: 39)
        child.backgroundColor = CGColor(gray: 1, alpha: 1)
        icon.addSublayer(child)
        let plan = try XCTUnwrap(glass.own.plan(root: root, scale: 2, live: false, gamma: 2.2))
        let rect = CGRect(x: 172, y: 104, width: 62, height: 36)
        let ink = LoomTabInk(icons: [icon], neutral: CGColor(gray: 0, alpha: 1), selected: CGColor(gray: 1, alpha: 1))
        func pixels(_ target: LoomTabIconInk<CALayer>, radius: Double) throws -> [Data] {
            target.ink = ink
            let snapshot = target.snapshot(in: root, live: false)
            let masks = try XCTUnwrap(target.masks.render(snapshot, plan: plan, highlight: (rect, radius), scale: 2, space: LoomRasterSpace.sRGB, live: false, pipelines: gpu))
            return try [masks.inside, masks.outside].map { texture in
                let output = try XCTUnwrap(gpu.device.makeTexture(descriptor: LoomMetalGlassPipelines.surfaceDescriptor(plan.width, plan.height)))
                let buffer = try XCTUnwrap(gpu.queue.makeCommandBuffer())
                XCTAssertTrue(gpu.copy(buffer, from: texture, to: output))
                buffer.commit()
                buffer.waitUntilCompleted()
                XCTAssertEqual(buffer.status, .completed)
                return try XCTUnwrap(LoomShaders.readBack(output)?.dataProvider?.data) as Data
            }
        }
        let target = LoomTabIconInk()
        let square = try pixels(target, radius: 0)
        let round = try pixels(target, radius: 18)
        for i in 0..<2 { XCTAssertNotEqual(square[i], round[i]) }
        XCTAssertEqual(round, try pixels(LoomTabIconInk(), radius: 18))
        icon.bounds.origin = CGPoint(x: 9, y: 4)
        let shifted = try pixels(target, radius: 18)
        XCTAssertNotEqual(shifted, round)
        XCTAssertEqual(shifted, try pixels(LoomTabIconInk(), radius: 18))
        let motion = CABasicAnimation(keyPath: "opacity")
        motion.duration = 100
        child.add(motion, forKey: "fade")
        child.backgroundColor = CGColor(gray: 1, alpha: 0.25)
        XCTAssertNotEqual(try pixels(target, radius: 18), shifted)
        child.removeAnimation(forKey: "fade")
        child.backgroundColor = CGColor(gray: 1, alpha: 1)
        XCTAssertEqual(try pixels(target, radius: 18), shifted)
    }

    func testTheBarDrawsItsRestingIconsAndNeverLosesThem() throws {
        LoomMetalGlass.stills = false
        for reorder in [false, true] {
            let view = try elasticTabs(icons: true, reorder: reorder)
            for _ in 0..<4 { spin() }
            let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self)), items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
            let overlay = try XCTUnwrap(items.superlayer?.sublayers?.drop { $0 !== items }.dropFirst().first as? LoomMetalGlassLayer)
            let icons = try (0..<4).map { try XCTUnwrap(element(view, id: "tabs.icon.\($0)")?.renderObject as? CALayer) }
            func bar() -> CALayer? { (plugin.group?.renderObject as? LoomLayer)?.surface?.metalGlass?.group?.output }
            func color(_ index: Int) throws -> [Int]? {
                let point = items.convert(CGPoint(x: icons[index].bounds.midX, y: icons[index].bounds.midY), from: icons[index])
                for layer in [overlay as CALayer, bar()].compactMap({ $0 }) where layer.contents != nil {
                    let picture = try bytes(layer.contents), p = layer.convert(point, from: items), scale = layer.contentsScale
                    let x = Int(p.x * scale), y = Int(p.y * scale)
                    guard x >= 0, y >= 0, x < picture.width, y < picture.height else { continue }
                    let i = (y * picture.width + x) * 4
                    if picture.data[i + 3] > 0 { return picture.data[i..<i + 3].map(Int.init) }
                }
                return nil
            }
            func checkRest(_ step: String) throws {
                let selected = try XCTUnwrap(color(0), step), other = try XCTUnwrap(color(2), step)
                XCTAssertTrue(icons.allSatisfy { $0.mask is LoomInkedIconMask }, step)
                XCTAssertGreaterThan(selected[2] - selected[0], 100, step)
                XCTAssertLessThan((other.max() ?? 255) - (other.min() ?? 0), 40, step)
                XCTAssertLessThan(other.max() ?? 255, 110, step)
            }
            func checkShown(_ step: String) throws {
                guard icons.allSatisfy({ $0.mask is LoomInkedIconMask }) else { return }
                let layer = overlay.contents == nil ? try XCTUnwrap(bar(), step) : overlay
                let picture = try bytes(layer.contents), row = picture.height / 2 * picture.width * 4
                var runs = 0, length = 0
                for x in 0..<picture.width {
                    let i = row + x * 4, color = picture.data[i..<i + 3].map(Int.init)
                    let marked = picture.data[i + 3] > 200 && ((color.max() ?? 255) < 150 || color[2] - color[0] > 80)
                    length = marked ? length + 1 : 0
                    if length == 12 { runs += 1 }
                }
                XCTAssertEqual(runs, 4, step)
            }
            try checkRest("rest")
            plugin.beginSelection(at: CGPoint(x: 249, y: 24), timestamp: 1)
            for step in 0..<12 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
                try checkShown("press \(step)")
            }
            if reorder {
                for x in [240.0, 210, 200] {
                    plugin.updateSelection(at: CGPoint(x: x, y: 24), timestamp: 100)
                    spin()
                    try checkShown("move \(x)")
                }
                plugin.endSelection(at: CGPoint(x: 249, y: 24))
            } else {
                plugin.cancelSelection(animated: true)
            }
            for step in 0..<12 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
                try checkShown("release \(step)")
            }
            for _ in 0..<8 { spin() }
            try checkRest("rest again")
            view.removeFromSuperview()
            (plugin.group?.renderObject as? LoomLayer)?.surface?.metalGlass?.icons?.show([])
            XCTAssertTrue(icons.allSatisfy { $0.mask == nil })
        }
    }

    func testARestingBarFollowsAnIconThatChangesAndThenStopsDrawing() throws {
        LoomMetalGlass.stills = false
        let view = try elasticTabs(icons: true, selects: true)
        for _ in 0..<4 { spin() }
        let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self)), items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
        let group = try XCTUnwrap((plugin.group?.renderObject as? LoomLayer)?.surface?.metalGlass?.group)
        let icon = try XCTUnwrap(element(view, id: "tabs.icon.2")?.renderObject as? CALayer), drawing = CALayer()
        func frame(_ part: CGRect) throws -> CGImage {
            let context = try XCTUnwrap(CGContext(data: nil, width: 40, height: 40, bitsPerComponent: 8, bytesPerRow: 0, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.setFillColor(CGColor(gray: 0, alpha: 1))
            context.fill(part)
            return try XCTUnwrap(context.makeImage())
        }
        func dark(_ x: CGFloat) throws -> Bool {
            let picture = try bytes(group.output.contents), scale = group.output.contentsScale
            let p = group.output.convert(CGPoint(x: x, y: icon.bounds.midY), from: icon)
            return picture.data[(Int(p.y * scale) * picture.width + Int(p.x * scale)) * 4] < 120
        }
        LoomLayerTransaction.begin(animated: false)
        icon.sublayers?.forEach { $0.removeFromSuperlayer() }
        icon.addSublayer(drawing)
        drawing.frame = icon.bounds
        LoomLayerTransaction.commit()
        for step in 0..<6 {
            let left = step % 2 == 0
            drawing.contents = try frame(CGRect(x: left ? 0 : 20, y: 0, width: 20, height: 40))
            for _ in 0..<2 { spin() }
            XCTAssertEqual(try dark(5), left, "step \(step)")
            XCTAssertEqual(try dark(15), !left, "step \(step)")
        }
        for _ in 0..<4 { spin() }
        let shown = group.output.contents as AnyObject?
        for _ in 0..<5 { spin() }
        XCTAssertTrue(shown === group.output.contents as AnyObject?)
    }

    func testANewTabTurnsBlueOnlyUnderTheMovingLens() throws {
        LoomMetalGlass.stills = false
        let view = try elasticTabs(icons: true, selects: true)
        for _ in 0..<4 { spin() }
        let plugin = try XCTUnwrap(view.plugin(LoomTabGroupPlugin.self)), items = try XCTUnwrap(element(view, id: "tabs.items")?.renderObject as? CALayer)
        let overlay = try XCTUnwrap(items.superlayer?.sublayers?.drop { $0 !== items }.dropFirst().first as? LoomMetalGlassLayer)
        func blue() throws -> [Int] {
            let bar = try XCTUnwrap((plugin.group?.renderObject as? LoomLayer)?.surface?.metalGlass?.group).output
            let layers = try [overlay as CALayer, bar].filter { $0.contents != nil }.map { ($0, try bytes($0.contents)) }
            return (0..<400).filter { x in
                for (layer, picture) in layers {
                    let p = layer.convert(CGPoint(x: CGFloat(x) + 0.5, y: 24), from: items), scale = layer.contentsScale
                    let column = Int(p.x * scale), row = Int(p.y * scale)
                    guard column >= 0, row >= 0, column < picture.width, row < picture.height else { continue }
                    let c = picture.data[((row * picture.width + column) * 4)..<((row * picture.width + column) * 4 + 4)].map(Int.init)
                    if c[3] > 0 { return c[2] - c[0] > 80 }
                }
                return false
            }
        }
        XCTAssertTrue(try blue().allSatisfy { $0 < 98 })
        for turn in 0..<6 {
            let goal = turn % 2 == 0 ? 3 : 0, point = CGPoint(x: 53 + 98 * goal, y: 24)
            plugin.beginSelection(at: point, timestamp: LoomTabGroup.now())
            plugin.endSelection(at: point)
            var seen: [Int] = [], moved = 0
            for step in 0..<400 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.003))
                let xs = try blue()
                guard let first = xs.first, let last = xs.last else { continue }
                XCTAssertLessThan(last - first, 150, "turn \(turn) step \(step) blue \(first)...\(last)")
                let tab = (first + last) / 2 / 100
                if seen.last != tab { seen.append(tab) }
                if overlay.contents != nil { moved += 1 } else if tab == goal { break }
            }
            XCTAssertGreaterThan(moved, 3)
            XCTAssertEqual(seen.first, 3 - goal)
            XCTAssertEqual(seen.last, goal)
            XCTAssertEqual(seen, goal == 3 ? seen.sorted() : seen.sorted(by: >))
            for _ in 0..<3 { spin() }
        }
    }

    func testIconColorsStopAtBlackBeforeTheyMix() {
        let ink = MetalGlassVibrant(matrix: GlassTabInk.neutral(dark: false), clamp: 0)
        XCTAssertEqual(ink.parameters(canvas: CGSize(width: 10, height: 10), scale: 2, gamma: 2.2)[74], 0)
        var floored = ink
        floored.floors = true
        XCTAssertEqual(floored.parameters(canvas: CGSize(width: 10, height: 10), scale: 2, gamma: 2.2)[74], 1)
    }

    func testTheFringesLeavePixelsAloneWhoseCenterIsOutsideTheLens() {
        let half = CGFloat(0.5)
        let lens = GlassTabLens(rect: CGRect(x: 10 + half * 0.6, y: 4, width: 90, height: 60 + half * 0.4), size: CGSize(width: 90, height: 60), optics: 1, progress: 1)
        XCTAssertEqual(GlassTabLens.wholePixels(lens.rect, scale: 2), [21, 8, 201, 128])
        XCTAssertEqual(lens.missedEdges(scale: 2, origin: [0, 0], size: [400, 200]), [[20, 7, 1, 122], [201, 7, 1, 122], [20, 7, 182, 1], [20, 128, 182, 1]])
        XCTAssertEqual(lens.missedEdges(scale: 2, origin: [21, 8], size: [180, 120]), [])
    }

    func testTheLensBendsOnlyWholePixelsInsideItself() {
        let tabs = GlassTabLens(rect: CGRect(x: 10, y: 4, width: 90, height: 60), size: CGSize(width: 90, height: 60), optics: 1, progress: 1)
        XCTAssertEqual(tabs.backdrop(canvas: [400, 80], scale: 2)?.parameters(scale: 2).last, 1)
        XCTAssertEqual(tabs.icons(canvas: [400, 80], scale: 2).first?.parameters(scale: 2).last, 0)
    }

    func testThePictureWithoutThePressKeepsTheRim() throws {
        guard LoomShaders.isAvailable, let pipelines = LoomMetalGlassPipelines.shared else { throw XCTSkip("Metal glass pipelines unavailable") }
        let plan = LoomMetalGlassGroup.Plan(try XCTUnwrap(GlassProgramBuilder.lensPlan(rect: CGRect(x: 20, y: 20, width: 93, height: 70), canvas: [200, 120], scale: 2)))
        let side = LoomMetalGlassPipelines.surfaceDescriptor(plan.width, plan.height)
        let backdrop = try XCTUnwrap(pipelines.device.makeTexture(descriptor: side))
        let gray = [UInt8](repeating: 120, count: plan.width * plan.height * 4)
        backdrop.replace(region: MTLRegionMake2D(0, 0, plan.width, plan.height), mipmapLevel: 0, withBytes: gray, bytesPerRow: plan.width * 4)
        for keepsRim in [true, false] {
            let unpressed = try XCTUnwrap(pipelines.device.makeTexture(descriptor: side))
            let whole = try XCTUnwrap(pipelines.render(plan, backdrop: backdrop, overlay: nil, keepComposite: true,
                                                       content: { pipelines.copy($0, from: $1, to: unpressed) }, rimmed: keepsRim ? { unpressed } : nil, finish: { _, _ in true }))
            XCTAssertEqual(try bytes(LoomShaders.readBack(whole)).data == bytes(LoomShaders.readBack(unpressed)).data, keepsRim)
        }
    }

    func testTheGlassPartsAddUpToTheWholeGlass() throws {
        let rect = CGRect(x: 20, y: 20, width: 93, height: 70), canvas = [400.0, 120.0]
        let plan = try XCTUnwrap(GlassProgramBuilder.lensPlan(rect: rect, canvas: canvas, scale: 2))
        func entries(_ parts: GlassProgramParts) -> [GlassProgramEntry] {
            let builder = GlassProgramBuilder(frame: .crop(plan))
            XCTAssertTrue(builder.glass(GlassProgramGlass(plan: plan, parts: parts)))
            return builder.steps.map(\.entry)
        }
        XCTAssertEqual(entries(.body) + entries(.fringe) + entries(.rim), entries(.whole))
        XCTAssertFalse(entries(.fringe).contains(.glassFrag))
        XCTAssertEqual(entries(.rim), [.rimFrag])
    }
}
