import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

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

    private func element(_ view: LoomView, id: String) -> Element? { view.runtime.root.descendant(id: id) }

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
        let layer = try XCTUnwrap(view.glassLayer(id: "glass"))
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
            XCTAssertEqual(LoomMetalGlassSpace.shown(under: try XCTUnwrap(view.attachmentLayers(id: "glass").first)).name, expected.name)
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
        let layer = try XCTUnwrap(view.glassLayer(id: "glass"))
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
        let output = try XCTUnwrap(view.glassLayer(id: "tabs")?.surface?.metalGlass?.group).output
        let resting = try bytes(output.contents).width
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(NSPoint(x: 100, y: 124), to: nil), modifierFlags: [], timestamp: 0,
                                             windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        var time = CACurrentMediaTime() + 1
        view.rustPage?.clock = { time }
        view.mouseDown(with: try mouse(.leftMouseDown))
        time += 3
        view.rustPage?.sync(.motion)
        spin()
        XCTAssertGreaterThan(try bytes(output.contents).width, resting)
        let glass = try XCTUnwrap(view.glassLayer(id: "tabs")?.surface?.metalGlass)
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
            return try XCTUnwrap(view.glassLayer(id: "glass")?.surface?.metalGlass).look.tint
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

    private func elasticTabs(icons: Bool = false, selects: Bool = false, reorder: Bool = false, fill: String = "#808080", flips: Bool = false, selectedInk: String = "accent") throws -> LoomView {
        let shape = flips ? ##"Rect().fill("#000000").frame(width: 10, height: 20).margin(leading: i == 2 && flip ? 10 : 0)"## : "Rect().fill(\"\(fill)\").frame(width: 20, height: 20)"
        let icon = "ZStack(alignment: .topLeading) { \(shape) }.frame(width: 20, height: 20).margin(leading: 39, top: 10).background(\"#00000000\").id(\"tabs.icon.\" + str(i))"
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
        \(icons ? "meta tabGroupInk = \"text\"\nmeta tabGroupSelectedInk = \"\(selectedInk)\"" : "")
        state flip = false
        state group = ["selected": 0, "reorder": \(reorder), "hidden": false]
        \(selects ? "on tabSelect(index, dragged) { group = [\"selected\": index, \"reorder\": false, \"hidden\": false] }" : "")
        """, height: 200)
        show(view)
        view.updateNow()
        spin()
        return view
    }

    private func mouse(_ view: LoomView, _ type: NSEvent.EventType, _ x: CGFloat) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(NSPoint(x: x, y: 124), to: nil), modifierFlags: [], timestamp: 0, windowNumber: view.window?.windowNumber ?? 0,
                                         context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
    }

    private func mounted(_ view: LoomView) -> MountedTabs { MountedTabs(view: view, ids: (0 ..< 4).map { "tabs.item.\($0)" }) }

    private func barRow(_ view: LoomView) throws -> [[Int]] {
        let picture = try bytes(XCTUnwrap(view.snapshotImage(scale: 2))), row = picture.height * 124 / 200 * picture.width * 4
        return (0..<picture.width).map { x in picture.data[(row + x * 4)..<(row + x * 4 + 4)].map(Int.init) }
    }

    private func isBetweenTheInks(_ pixel: [Int]) -> Bool {
        pixel[3] == 255 && abs(pixel[0] * 204 - pixel[2] * 36) < 1500 && abs(pixel[1] * 204 - pixel[2] * 129) < 1500
    }

    func testAnElasticBarRecolorsTheIconsUnderTheLensAndMovesInWholePoints() throws {
        let view = try elasticTabs(icons: true), tabs = mounted(view)
        view.mouseDown(with: try mouse(view, .leftMouseDown, 53))
        view.mouseDragged(with: try mouse(view, .leftMouseDragged, 60))
        let held = try XCTUnwrap(tabs.marker)
        view.mouseDragged(with: try mouse(view, .leftMouseDragged, 60.4))
        XCTAssertEqual(tabs.marker, held)
        view.mouseDragged(with: try mouse(view, .leftMouseDragged, 61))
        XCTAssertNotEqual(tabs.marker, held)
        let row = try barRow(view)
        XCTAssertEqual(row[106], [36, 129, 204, 255])
        for x in [151, 249, 347] { XCTAssertEqual(row[x * 2], [0, 0, 0, 255]) }
        view.cancelPressForReorder()
        for _ in 0..<6 { spin() }
        let rest = try barRow(view)
        XCTAssertEqual(rest[106], [36, 129, 204, 255])
        for x in [151, 249, 347] { XCTAssertEqual(rest[x * 2], [0, 0, 0, 255]) }
    }

    func testATranslucentSelectedInkIsAloneUnderTheLens() throws {
        let view = try elasticTabs(icons: true, fill: "#80808080", selectedInk: "#2481cc80")
        for _ in 0..<4 { spin() }
        let row = try barRow(view)
        func check(_ x: Int, _ ink: [Double], _ alpha: Double) {
            let before = row[(x - 17) * 2], after = row[(x + 17) * 2], found = row[x * 2]
            XCTAssertEqual(found[3], 255, "x \(x)")
            for part in 0..<3 {
                XCTAssertLessThanOrEqual(abs(before[part] - after[part]), 2, "x \(x) \(before) \(after)")
                let back = Double(before[part] + after[part]) / 2, wanted = ink[part] * alpha + back * (1 - alpha)
                XCTAssertLessThanOrEqual(abs(Double(found[part]) - wanted), 2, "x \(x) \(found) \(before)")
            }
        }
        check(53, [36, 129, 204], 0.25)
        for x in [151, 249, 347] { check(x, [0, 0, 0], 0.5) }
    }

    func testANewTabTurnsBlueOnlyUnderTheMovingLens() throws {
        LoomMetalGlass.stills = false
        let view = try elasticTabs(icons: true, selects: true), tabs = mounted(view)
        for _ in 0..<4 { spin() }
        func blue() throws -> [Int] {
            let row = try barRow(view)
            for icon in 0..<4 {
                for x in (46 + 98 * icon)..<(60 + 98 * icon) { XCTAssertTrue(isBetweenTheInks(row[x * 2 + 1]), "x \(x) \(row[x * 2 + 1])") }
            }
            return (0..<400).filter { row[$0 * 2 + 1][3] > 0 && row[$0 * 2 + 1][2] - row[$0 * 2 + 1][0] > 80 }
        }
        XCTAssertEqual(try blue(), Array(43..<63))
        for turn in 0..<6 {
            let goal = turn % 2 == 0 ? 3 : 0, x = CGFloat(53 + 98 * goal)
            view.mouseDown(with: try mouse(view, .leftMouseDown, x))
            view.mouseUp(with: try mouse(view, .leftMouseUp, x))
            var seen: [Int] = [], moved = 0, last = tabs.marker
            for step in 0..<400 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.003))
                let xs = try blue(), marker = tabs.marker
                defer { last = marker }
                guard let first = xs.first, let end = xs.last else { continue }
                XCTAssertLessThan(end - first, 150, "turn \(turn) step \(step) blue \(first)...\(end)")
                let tab = (first + end) / 2 / 100
                if seen.last != tab { seen.append(tab) }
                if marker != last { moved += 1 } else if tab == goal { break }
            }
            XCTAssertGreaterThan(moved, 3)
            XCTAssertEqual(seen.first, 3 - goal)
            XCTAssertEqual(seen.last, goal)
            XCTAssertEqual(seen, goal == 3 ? seen.sorted() : seen.sorted(by: >))
            for _ in 0..<3 { spin() }
            XCTAssertEqual(try blue(), Array((43 + 98 * goal)..<(63 + 98 * goal)), "turn \(turn)")
        }
    }

    func testTheLiftedLensDrawsTheTabsInsideItAboveThem() throws {
        for glass in [false, true] {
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
            }.id("tabs").frame(width: 400, height: 48)\(glass ? ".glass(radius: 24)" : ".background(\"#00000000\")").margin(leading: 0, top: 100).accessibility("Tabs", role: "tabGroup")
            """
            let view = try view(tabs, state: "meta tabGroup = \"tabs\"\nmeta tabGroupState = \"group\"\nstate group = [\"selected\": 0, \"reorder\": false, \"hidden\": false]", height: 200)
            show(view)
            view.updateNow()
            spin()
            let shown = mounted(view)
            func pixel(_ x: CGFloat, _ y: CGFloat) throws -> [Int] {
                let picture = try bytes(XCTUnwrap(view.snapshotImage(scale: 2))), i = (Int(y * 2) * picture.width + Int(x * 2)) * 4
                return picture.data[i..<i + 4].map(Int.init)
            }
            let above = try pixel(53, 98), below = try pixel(53, 150), beside = try pixel(120, 98), edge = try pixel(43 - 0.5, 124)
            XCTAssertLessThan(edge[0] - edge[1], 10)
            view.mouseDown(with: try mouse(view, .leftMouseDown, 53))
            for _ in 0..<4 { spin() }
            XCTAssertTrue(shown.isHeld)
            XCTAssertGreaterThan(above[0] - (try pixel(53, 98))[0], 10)
            XCTAssertGreaterThan(below[0] - (try pixel(53, 150))[0], 10)
            XCTAssertEqual(try pixel(120, 98), beside)
            XCTAssertEqual(try pixel(53, 124), [255, 0, 0, 255])
            let grown = try pixel(43 - 0.5, 124)
            XCTAssertGreaterThan(grown[0] - grown[1], 60)
            XCTAssertEqual(try pixel(15, 124)[3], 255)
            let layers = shown.layers
            let marker = try XCTUnwrap(layers.firstIndex { $0.cornerRadius > 0 && $0.backgroundColor != nil && shown.frame($0).minY < 100 && shown.frame($0).maxY > 148 })
            let icon = try XCTUnwrap(layers.firstIndex { $0.backgroundColor != nil && shown.frame($0) == CGRect(x: 43, y: 114, width: 20, height: 20) })
            XCTAssertLessThan(marker, icon)
            XCTAssertTrue(layers.allSatisfy { $0.zPosition <= 0 })
            if glass { XCTAssertLessThan(try XCTUnwrap(layers.firstIndex { $0 is LoomMetalGlassLayer }), marker) }
            view.mouseUp(with: try mouse(view, .leftMouseUp, 53))
            for _ in 0..<6 { spin() }
            XCTAssertEqual(try pixel(53, 98), above)
            XCTAssertEqual(try pixel(53, 150), below)
            XCTAssertEqual(try pixel(43 - 0.5, 124), edge)
            view.removeFromSuperview()
        }
    }

    func testTheIconUnderTheLensUsesTheColorsOfTheScreen() throws {
        LoomMetalGlass.stills = false
        let before = LoomMetalGlass.workingSpace
        defer { LoomMetalGlass.workingSpace = before }
        let wide = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3)), plain: [CGFloat] = [36 / 255, 129 / 255, 204 / 255]
        let color = try XCTUnwrap(CGColor(colorSpace: LoomRasterSpace.sRGB, components: plain + [1])?.converted(to: wide, intent: .relativeColorimetric, options: nil)?.components)
        XCTAssertGreaterThan(abs(color[0] - plain[0]), 0.05)
        for space in [LoomRasterSpace.sRGB, wide] {
            LoomMetalGlass.workingSpace = space
            let view = try elasticTabs(icons: true, fill: "#ff0000"), shown = mounted(view)
            view.mouseDown(with: try mouse(view, .leftMouseDown, 53))
            for _ in 0..<6 { spin() }
            XCTAssertTrue(shown.isHeld)
            let icon = try XCTUnwrap(shown.layers.last { $0.backgroundColor != nil && shown.frame($0).size == CGSize(width: 20, height: 20) && shown.frame($0).contains(CGPoint(x: 53, y: 124)) })
            let drawn = try XCTUnwrap(icon.backgroundColor?.converted(to: wide, intent: .relativeColorimetric, options: nil)?.components)
            for i in 0..<3 { XCTAssertEqual(drawn[i], color[i], accuracy: 0.03) }
            XCTAssertEqual(try barRow(view)[106], [36, 129, 204, 255])
            view.cancelPressForReorder()
            view.removeFromSuperview()
        }
    }

    func testARestingBarFollowsAnIconThatChangesAndThenStopsDrawing() throws {
        LoomMetalGlass.stills = false
        let view = try elasticTabs(icons: true, selects: true, flips: true)
        for _ in 0..<4 { spin() }
        let root = try XCTUnwrap(view.layer), glass = try XCTUnwrap(mounted(view).layers.first { $0 is LoomMetalGlassLayer })
        func dark(_ x: Int) throws -> Bool { try barRow(view)[x * 2][0] < 120 }
        for step in 0..<6 {
            let left = step % 2 == 1
            view.runtime.set("flip", .bool(!left))
            view.updateNow()
            for _ in 0..<2 { spin() }
            XCTAssertEqual(try dark(244), left, "step \(step)")
            XCTAssertEqual(try dark(254), !left, "step \(step)")
        }
        for _ in 0..<4 { spin() }
        let shown = glass.contents as AnyObject?, redraws = RedrawCounter(root), draws = LoomShaders.drawCount, counters = view.renderCounters
        for _ in 0..<5 {
            spin()
            redraws.sample(root)
        }
        XCTAssertTrue(shown === glass.contents as AnyObject?)
        XCTAssertEqual(redraws.count, 0)
        XCTAssertEqual(LoomShaders.drawCount, draws)
        XCTAssertEqual(view.renderCounters, counters)
    }

    func testAPressThatTurnsTheLensOnLiftsItLikeEveryOtherPress() throws {
        var frames: [CGRect] = [], springs: [[Double]?] = []
        for enabled in [true, false] {
            LoomTabGroup.lensEnabled = { enabled }
            let view = try elasticTabs(), tabs = mounted(view)
            LoomTabGroup.lensEnabled = { true }
            view.rustPage?.surfaceChanged()
            spin()
            var time = CACurrentMediaTime() + 1
            view.rustPage?.clock = { time }
            view.mouseDown(with: try mouse(view, .leftMouseDown, 151))
            springs.append(tabs.spring)
            view.mouseDragged(with: try mouse(view, .leftMouseDragged, 151))
            time += 3
            view.rustPage?.sync(.motion)
            XCTAssertTrue(tabs.isHeld)
            frames.append(try XCTUnwrap(tabs.marker))
            view.cancelPressForReorder()
        }
        let lift = LoomGlassPressSpringParameters.barLiftOn
        XCTAssertEqual(frames[0], frames[1])
        XCTAssertEqual(springs, [[lift.mass, lift.stiffness, lift.damping].map { Double($0) }, [lift.mass, lift.stiffness, lift.damping].map { Double($0) }])
    }

    func testTheHighlightIsNotDrawnTwiceWhenThePressStarts() throws {
        LoomMetalGlass.stills = false
        for (from, to) in [(53.0, 53.0), (53.0, 347.0)] {
            let view = try elasticTabs()
            for _ in 0..<3 { spin() }
            func red(_ x: Double) throws -> Int { try barRow(view)[Int(x * 2)][0] }
            let rest = try red(from), bar = try red(200)
            XCTAssertGreaterThan(abs(rest - bar), 10)
            view.mouseDown(with: try mouse(view, .leftMouseDown, CGFloat(to)))
            XCTAssertTrue(mounted(view).isHeld)
            let first = try red(from)
            XCTAssertLessThan(abs(first - bar), abs(rest - bar) + 6)
            view.cancelPressForReorder()
        }
    }

    func testTheHighlightReturnsAfterATabIsMoved() throws {
        LoomMetalGlass.stills = false
        let view = try elasticTabs(reorder: true), tabs = mounted(view)
        func highlight() throws -> CGRect? {
            let row = try barRow(view), bar = row[780][0]
            let marked = row.indices.filter { abs(row[$0][0] - bar) > 10 }
            guard let first = marked.first, let last = marked.last else { return nil }
            return CGRect(x: CGFloat(first) / 2, y: 0, width: CGFloat(last + 1 - first) / 2, height: 1)
        }
        let resting = try XCTUnwrap(highlight())
        view.mouseDown(with: try mouse(view, .leftMouseDown, 249))
        for _ in 0..<4 { spin() }
        for x in [240.0, 210, 200] {
            view.mouseDragged(with: try mouse(view, .leftMouseDragged, CGFloat(x)))
            spin()
        }
        XCTAssertTrue(tabs.isPicked)
        XCTAssertFalse(try highlight().map { $0.intersects(resting) } ?? false)
        view.mouseUp(with: try mouse(view, .leftMouseUp, 249))
        for _ in 0..<8 { spin() }
        let returned = try XCTUnwrap(highlight())
        XCTAssertEqual(returned.minX, resting.minX, accuracy: 0.01)
        XCTAssertEqual(returned.width, resting.width, accuracy: 0.01)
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
            func checkShown(_ step: String) throws {
                var runs = 0, length = 0
                for pixel in try barRow(view) {
                    let color = Array(pixel.prefix(3))
                    let marked = pixel[3] > 200 && ((color.max() ?? 255) < 150 || color[2] - color[0] > 80)
                    length = marked ? length + 1 : 0
                    if length == 12 { runs += 1 }
                }
                XCTAssertEqual(runs, 4, step)
            }
            func checkRest(_ step: String) throws {
                let row = try barRow(view), shown = mounted(view)
                let icons = shown.layers.filter { $0.backgroundColor != nil && shown.frame($0).size == CGSize(width: 20, height: 20) }
                XCTAssertEqual(icons.count, 12, step)
                XCTAssertEqual(icons.filter { ($0.backgroundColor?.alpha ?? 0) > 0 }.count, 8, step)
                XCTAssertTrue(icons.allSatisfy { $0.mask == nil && !$0.isHidden && $0.opacity == 1 }, step)
                XCTAssertEqual(row[106], [36, 129, 204, 255], step)
                for x in [151, 249, 347] { XCTAssertEqual(row[x * 2], [0, 0, 0, 255], step) }
            }
            try checkRest("rest")
            try checkShown("rest")
            view.mouseDown(with: try mouse(view, .leftMouseDown, 249))
            for step in 0..<12 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
                try checkShown("press \(step)")
            }
            if reorder {
                for x in [240.0, 210, 200] {
                    view.mouseDragged(with: try mouse(view, .leftMouseDragged, CGFloat(x)))
                    spin()
                    try checkShown("move \(x)")
                }
                view.mouseUp(with: try mouse(view, .leftMouseUp, 249))
            } else {
                view.cancelPressForReorder()
            }
            for step in 0..<12 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
                try checkShown("release \(step)")
            }
            for _ in 0..<8 { spin() }
            try checkShown("rest again")
            try checkRest("rest again")
            view.removeFromSuperview()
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
