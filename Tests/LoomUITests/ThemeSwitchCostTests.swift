import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ThemeSwitchCostTests: LoomUITestCase {
    private let source = """
    state on = true
    ScrollView {
        VStack(spacing: 8) {
            Text("Title").font(.headline)
            Text("Read the [terms](https://example.com) and **agree**").markdown()
            Text { Span("plain "); Span("red").color(.red); Span(" link").link("u"); Span(" code").code() }
            Text("Tinted").color(.accent).padding(6).background(.surface).border(.separator, 1).cornerRadius(6)
            Divider()
            Rect().frame(width: 40, height: 20).fill(.accent)
            Rect().frame(width: 40, height: 20).background("#ff0000")
            Image("checkmark").color(.accent).frame(width: 16, height: 16)
            Toggle(isOn: $on)
            List {
                for i in range(12) {
                    HStack(spacing: 10) {
                        Circle().frame(width: 30, height: 30).fill(.accent)
                        VStack(spacing: 2, alignment: .leading) { Text("Row \\(i)").font(.headline); Text("[more](u) about \\(i)").markdown().color(.secondary) }
                        Spacer()
                    }.padding(8)
                }
            }.background(.card)
        }.padding(12)
    }.background(.background)
    """

    private func makeView(_ theme: LoomTheme, height: CGFloat = 900, source: String? = nil) throws -> LoomView {
        let doc = try Document(data: LoomCompiler.compile(source ?? self.source).encoded())
        return shown(LoomView(document: doc, context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 360, height: height)))
    }

    private func makeHiddenView() throws -> (LoomView, NSView) {
        let view = try makeView(.light), host = try XCTUnwrap(view.window), parent = NSView(frame: view.frame)
        host.contentView = parent
        parent.addSubview(view)
        parent.isHidden = true
        return (view, parent)
    }

    private func snapshot(_ view: LoomView) -> [UInt8] {
        view.updateNow()
        CATransaction.flush()
        return [UInt8](try! picture(of: view.layer!, view.bounds))
    }

    private func pixelsOver(_ tolerance: Int, _ a: [UInt8], _ b: [UInt8]) -> Int {
        XCTAssertEqual(a.count, b.count)
        var count = 0
        var i = 0
        while i + 3 < min(a.count, b.count) {
            if abs(Int(a[i]) - Int(b[i])) > tolerance || abs(Int(a[i + 1]) - Int(b[i + 1])) > tolerance || abs(Int(a[i + 2]) - Int(b[i + 2])) > tolerance || abs(Int(a[i + 3]) - Int(b[i + 3])) > tolerance { count += 1 }
            i += 4
        }
        return count
    }

    func testAColourOnlySwitchDoesNoLayoutShapingDetachOrRender() throws {
        let view = try makeView(.light)
        let measures = view.layoutMeasures, shapings = view.textShapings, renders = view.renderPasses, detaches = view.layerDetaches
        let bound = view.themeBindingCount
        XCTAssertGreaterThan(bound, 0)
        view.theme = .dark
        XCTAssertEqual(view.layoutMeasures, measures, "no layout pass")
        XCTAssertEqual(view.textShapings, shapings, "no text shaping")
        XCTAssertEqual(view.renderPasses, renders, "no render walk")
        XCTAssertEqual(view.layerDetaches, detaches, "no detach")
        XCTAssertEqual(view.themeStats.recolored, 1)
        XCTAssertEqual(view.themeStats.full, 0)
        XCTAssertEqual(view.themeStats.contextRefreshes, 0)
        XCTAssertEqual(view.themeStats.boundLayers, bound, "exactly the bound layers are touched")
        XCTAssertEqual(view.themeStats.reshaped, 0)
    }

    func testOnlyLayersBoundToTokensAreRecorded() throws {
        let doc = try Document(data: LoomCompiler.compile("VStack { Rect().frame(width: 40, height: 20).background(\"#ff0000\"); HStack { Spacer() }.frame(height: 10) }").encoded())
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        view.backgroundToken = "background"
        view.updateNow()
        XCTAssertEqual(view.themeBindingCount, 0, "a literal colour and a plain stack bind nothing")
        view.theme = .dark
        XCTAssertEqual(view.themeStats.boundProperties, 0)
        XCTAssertEqual(view.layer?.sublayers?.first?.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testTheSamePaletteIsANoOp() throws {
        let view = try makeView(.light)
        view.theme = .dark
        let touched = view.themeStats.boundProperties
        let renders = view.renderPasses
        var copy = LoomTheme.dark
        copy.images = { _ in nil }
        view.theme = copy
        view.theme = .dark
        XCTAssertEqual(view.themeStats.skipped, 2)
        XCTAssertEqual(view.themeStats.boundProperties, touched)
        XCTAssertEqual(view.renderPasses, renders)
    }

    func testTheSwitchedScreenLooksLikeAFreshOpenInTheNewTheme() throws {
        let switched = try makeView(.light)
        switched.theme = .dark
        let fresh = try makeView(.dark)
        XCTAssertEqual(pixelsOver(2, snapshot(switched), snapshot(fresh)), 0)
        switched.theme = .light
        XCTAssertEqual(pixelsOver(2, snapshot(switched), snapshot(try makeView(.light))), 0)
    }

    func testRowsCreatedAfterTheSwitchUseTheNewTheme() throws {
        let switched = try makeView(.light, height: 260)
        switched.theme = .dark
        let fresh = try makeView(.dark, height: 260)
        for view in [switched, fresh] {
            guard let scroll = view.firstScroll() else { return XCTFail("no scroll") }
            for _ in 0..<10 { view.scroll(scroll, by: 40) }
            view.updateNow()
        }
        XCTAssertEqual(pixelsOver(2, snapshot(switched), snapshot(fresh)), 0)
    }

    func testAFontChangeTakesTheFullPath() throws {
        let view = try makeView(.light)
        var bigger = LoomTheme.dark
        bigger.fontSizes["body"] = (15, "regular")
        let renders = view.renderPasses, detaches = view.layerDetaches
        view.theme = bigger
        XCTAssertEqual(view.themeStats.full, 1)
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertGreaterThan(view.layerDetaches, detaches)
    }

    func testRichTextKeepsItsLinesAndRedrawsInTheNewInks() throws {
        let system = TextSystem(theme: .light)
        let key = TextKey(text: "", font: FontSpec(), lineLimit: 0, align: .start, strike: false, underline: false, spans: .list([.record(["text": "a "]), .record(["text": "red", "color": .string("red")]), .record(["text": " link", "link": .string("u")])]))
        guard let box = system.layout(key, width: 300, generation: nil) else { return XCTFail("no box") }
        XCTAssertFalse(box.inks.isEmpty)
        let lines = box.lines
        let version = box.inkVersion
        box.recolor(.dark)
        XCTAssertTrue(box.lines.elementsEqual(lines, by: ===), "the shaped lines are kept")
        XCTAssertNotEqual(box.inkVersion, version)
        let resolved = box.inks.map { LoomTheme.dark.color($0.ref, default: $0.fallback) }
        let fresh = TextSystem(theme: .dark).layout(key, width: 300, generation: nil)!
        func draw(_ b: TextBox) -> [UInt8] {
            let ctx = CGContext(data: nil, width: 200, height: 40, bitsPerComponent: 8, bytesPerRow: 800, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            b.draw(in: ctx, color: LoomTheme.dark.color(nil, default: "text"), height: 40)
            return Array(UnsafeBufferPointer(start: ctx.data!.assumingMemoryBound(to: UInt8.self), count: 200 * 40 * 4))
        }
        XCTAssertFalse(resolved.isEmpty)
        XCTAssertEqual(draw(box), draw(fresh))
    }

    func testNativeControlsAreUpdatedNotRecreated() throws {
        var made: [ThemeRecordingControl] = []
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.nativeControls = [.toggle]
        context.makeNativeControl = { _, _ in let f = ThemeRecordingControl(); made.append(f); return f }
        let doc = try Document(data: LoomCompiler.compile("state on = true\nVStack { Toggle(isOn: $on) }").encoded())
        let view = LoomView(document: doc, context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        shown(view)
        XCTAssertEqual(made.count, 1)
        var dark = context
        dark.theme = .dark
        view.update(theme: dark)
        XCTAssertEqual(made.count, 1, "the native view is kept")
        XCTAssertEqual(made.first?.themes.last, true)
        XCTAssertEqual(view.themeStats.recolored, 1)
    }

    func testBindingsFollowLayerReuse() throws {
        let view = try makeView(.light, height: 260)
        guard let scroll = view.firstScroll() else { return XCTFail("no scroll") }
        for _ in 0..<20 { view.scroll(scroll, by: 40) }
        view.updateNow()
        let live = view.themeBindingCount
        view.theme = .dark
        XCTAssertEqual(view.themeStats.boundLayers, live, "layers recycled while scrolling are no longer bound")
    }

    func testRowsRemovedWithAnimationAreNoLongerBound() throws {
        let doc = try Document(data: LoomCompiler.compile("""
        state count = 8
        VStack(spacing: 0) { for i in range(count) key i { HStack { Text("Row \\(i)").color(.accent); Spacer() }.background(.card).border(.separator, 1).frame(height: 30) } }
        """).encoded())
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 300))
        keepWindow(view)
        view.structuralAnimation = 0.25
        view.updateNow()
        let before = view.themeBindingCount
        view.runtime.set("count", .int(2))
        view.updateNow()
        XCTAssertLessThan(view.themeBindingCount, before, "retired rows drop their bindings")
        let live = view.themeBindingCount
        view.theme = .dark
        XCTAssertEqual(view.themeStats.boundLayers, live)
        for _ in 0..<3 { RunLoop.main.run(until: Date().addingTimeInterval(0.15)) }
    }

    func testScrollingKeepsRegistrationsWithThePooledLayers() throws {
        let view = try makeView(.light, height: 220, source: """
        ScrollView {
            List {
                for i in range(400) {
                    HStack {
                        Text("Row \\(i)").color(.text)
                        Circle().frame(width: 24, height: 24).fill(.accent)
                        Spacer()
                    }.frame(height: 40).background(.card)
                }
            }
        }
        """)
        let scroll = try XCTUnwrap(view.firstScroll())
        for _ in 0..<80 { view.scroll(scroll, by: 60) }
        view.updateNow()
        let slots = view.renderer.themeBindings
        let live = view.themeBindingCount
        XCTAssertGreaterThan(live, 0)
        XCTAssertLessThan(slots.count, live * 3)
        for _ in 0..<80 { view.scroll(scroll, by: 60) }
        view.updateNow()
        XCTAssertGreaterThanOrEqual(view.renderer.themeBindings.count, slots.count)
        for (slot, layer) in view.renderer.themeBindings.enumerated() {
            if let layer { XCTAssertEqual(layer.themeSlot, Int32(slot)) }
            if slot < slots.count { XCTAssertTrue(layer === slots[slot]) }
        }
        let kept = view.themeBindingCount
        view.theme = .dark
        XCTAssertEqual(view.themeStats.boundLayers, kept)
    }

    func testLiteralPaintClearsThemeBitsOnAnExistingLayer() throws {
        let view = try makeView(.light, source: """
        state color = "accent"
        VStack {
            Rect().frame(width: 20, height: 20).background(color).id("first")
            Rect().frame(width: 20, height: 20).background(.surface).id("second")
        }
        """)
        XCTAssertEqual(view.themeBindingCount, 2)
        let layer = try XCTUnwrap(view.renderer.themeBindings.compactMap { $0 }.first { $0.owner?.style.id == "first" })
        let slot = layer.themeSlot
        view.runtime.set("color", .string("#ff0000"))
        view.updateNow()
        XCTAssertEqual(view.themeBindingCount, 1)
        XCTAssertTrue(layer.themeBits.isEmpty)
        view.theme = .dark
        XCTAssertEqual(view.themeStats.boundLayers, 1)
        XCTAssertEqual(layer.backgroundColor, LoomTheme.rgb(0xff0000))
        view.runtime.set("color", .string("accent"))
        view.updateNow()
        XCTAssertEqual(view.themeBindingCount, 2)
        XCTAssertEqual(layer.themeSlot, slot)
        XCTAssertEqual(layer.backgroundColor, LoomTheme.dark.colors["accent"])
    }

    func testHiddenThemeBurstSettlesBeforeReveal() throws {
        let (view, parent) = try makeHiddenView()
        view.theme = .dark
        view.theme = .light
        view.theme = .dark
        XCTAssertTrue(view.theme.isDark)
        XCTAssertEqual(view.themeStats.recolored, 0)
        XCTAssertEqual(view.content.backgroundColor, LoomTheme.light.colors["background"])
        awaitMain()
        XCTAssertEqual(view.themeStats.recolored, 1)
        parent.isHidden = false
        XCTAssertEqual(view.themeStats.recolored, 1)
        let fresh = try makeView(.dark)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(fresh)), 0)
    }

    func testHiddenPresentationUpdatesDeferOneForcedThemePass() throws {
        let (view, parent) = try makeHiddenView()
        let full = view.themeStats.full
        let passes = view.renderPasses
        view.performPresentationUpdate {
            view.theme = .dark
            view.updateNow()
        }
        view.performPresentationUpdate { view.theme = .light }
        view.performPresentationUpdate { view.theme = .dark }
        XCTAssertTrue(view.theme.isDark)
        XCTAssertEqual(view.themeStats.full, full)
        XCTAssertEqual(view.renderPasses, passes)
        XCTAssertEqual(view.content.backgroundColor, LoomTheme.light.colors["background"])
        awaitMain()
        XCTAssertEqual(view.themeStats.full, full + 1)
        XCTAssertEqual(view.renderPasses, passes + 1)
        XCTAssertEqual(view.themeStats.recolored, 0)
        parent.isHidden = false
        XCTAssertEqual(view.themeStats.full, full + 1)
        let fresh = try makeView(.dark)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(fresh)), 0)
    }

    func testUnhidingAppliesAPendingPresentationThemeAsAForcedPass() throws {
        let (view, parent) = try makeHiddenView()
        let full = view.themeStats.full
        view.performPresentationUpdate { view.theme = .dark }
        XCTAssertEqual(view.themeStats.full, full)
        parent.isHidden = false
        XCTAssertEqual(view.themeStats.full, full + 1)
        XCTAssertEqual(view.themeStats.recolored, 0)
        XCTAssertEqual(view.content.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testVisiblePresentationUpdateAppliesItsForcedThemePassAtOnce() throws {
        let view = try makeView(.light)
        let full = view.themeStats.full
        view.performPresentationUpdate { view.theme = .dark }
        XCTAssertEqual(view.themeStats.full, full + 1)
        XCTAssertEqual(view.themeStats.recolored, 0)
        XCTAssertEqual(view.content.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testAForcedColourSwitchKeepsLayersAndShapedText() throws {
        let view = try makeView(.light)
        let shapings = view.textShapings, detaches = view.layerDetaches, full = view.themeStats.full
        view.performPresentationUpdate { view.theme = .dark }
        XCTAssertEqual(view.themeStats.full, full + 1)
        XCTAssertEqual(view.textShapings, shapings)
        XCTAssertEqual(view.layerDetaches, detaches)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(.dark))), 0)
        view.replaceTheme(.light)
        XCTAssertEqual(view.textShapings, shapings)
        XCTAssertEqual(view.layerDetaches, detaches)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(.light))), 0)
    }

    func testAForcedSwitchDrawsTheImagesOfTheNewTheme() throws {
        func theme(_ base: LoomTheme, _ color: CGColor) -> LoomTheme {
            var theme = base
            theme.images = { _ in
                let context = CGContext(data: nil, width: 20, height: 20, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
                context.setFillColor(color)
                context.fill(CGRect(x: 0, y: 0, width: 20, height: 20))
                return context.makeImage()
            }
            return theme
        }
        let source = "VStack { Image(\"badge\").frame(width: 40, height: 40); Text(\"Title\") }.background(.background)"
        let first = theme(.light, LoomTheme.rgb(0xff0000)), second = theme(.dark, LoomTheme.rgb(0x00ff00)), third = theme(.dark, LoomTheme.rgb(0x0000ff))
        let view = try makeView(first, source: source)
        view.performPresentationUpdate { view.theme = second }
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(second, source: source))), 0)
        view.replaceTheme(third)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(third, source: source))), 0)
    }

    func testANewContextStillRebuildsItsLayers() throws {
        let view = try makeView(.light)
        let detaches = view.layerDetaches
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        XCTAssertGreaterThan(view.layerDetaches, detaches)
        let refreshed = view.layerDetaches
        view.performPresentationUpdate {
            view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
            view.theme = .light
        }
        XCTAssertGreaterThan(view.layerDetaches, refreshed)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(.light))), 0)
    }

    func testAForcedColourSwitchDoesNotStopAScroll() throws {
        let view = try makeView(.light, height: 200)
        var clock = 100.0
        view.layerScrollMotion.glide.now = { clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(scroll, velocity: 1200))
        let offset = scroll.scrollOffset.y
        view.performPresentationUpdate { view.theme = .dark }
        XCTAssertTrue(view.layerScrollMotion.glide.owned)
        for _ in 0..<6 {
            clock += 1.0 / 120
            view.layerScrollMotion.tick(1.0 / 120)
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, offset)
    }

    func testDetachedThemeBurstAppliesOnImmediateReattachment() throws {
        let view = try makeView(.light)
        let host = try XCTUnwrap(view.window)
        let canvas = NSView(frame: view.frame)
        host.contentView = canvas
        canvas.addSubview(view)
        view.removeFromSuperview()
        XCTAssertNil(view.window)
        view.theme = .dark
        view.theme = .light
        canvas.addSubview(view)
        XCTAssertEqual(view.themeStats.recolored, 0)

        view.removeFromSuperview()
        var larger = LoomTheme.dark
        larger.fontSizes["body"] = (18, "regular")
        view.theme = .dark
        view.theme = larger
        XCTAssertEqual(view.themeStats.full, 0)
        canvas.addSubview(view)
        XCTAssertEqual(view.themeStats.recolored, 0)
        XCTAssertEqual(view.themeStats.full, 1)
        XCTAssertEqual(view.textSystem.theme.fontSizes["body"]?.0, 18)
        let shown = try makeView(.light)
        shown.theme = larger
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(shown)), 0)
    }

    func testUnhidingAnAncestorAppliesOnlyTheLatestTheme() throws {
        let (view, parent) = try makeHiddenView()
        view.theme = .dark
        view.theme = .light
        view.theme = .dark
        parent.isHidden = false
        XCTAssertEqual(view.content.backgroundColor, LoomTheme.dark.colors["background"])
        XCTAssertEqual(view.themeStats.recolored, 1)
        awaitMain()
        XCTAssertEqual(view.themeStats.recolored, 1)
    }

    func testRevealUsesLatestThemeForPendingContent() throws {
        let view = try makeView(.light, source: """
        state show = false
        VStack {
            if show {
                Rect().frame(width: 40, height: 40).fill(.accent).id("new")
            }
        }
        """)
        view.isHidden = true
        view.theme = .dark
        view.theme = .light
        view.theme = .dark
        view.runtime.set("show", .bool(true))
        view.isHidden = false
        let layer = try XCTUnwrap(view.element(id: "new")?.renderObject as? CALayer)
        XCTAssertEqual(layer.backgroundColor, LoomTheme.dark.colors["accent"])
        XCTAssertEqual(view.themeStats.recolored, 1)
    }

    func testHiddenContextRefreshAppliesImmediatelyAndSupersedesPendingTheme() throws {
        let view = try makeView(.light)
        view.isHidden = true
        view.theme = .dark
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
        XCTAssertEqual(view.themeStats.full, 1)
        XCTAssertFalse(view.theme.isDark)
        view.isHidden = false
        XCTAssertEqual(view.themeStats.recolored, 0)
    }

    func testQueuedThemeDoesNotKeepDetachedViewAlive() throws {
        let doc = try Document(data: LoomCompiler.compile("Text(\"Title\")").encoded())
        weak var weakView: LoomView?
        autoreleasepool {
            let view = LoomView(document: doc)
            weakView = view
            view.isHidden = true
            view.theme = .dark
            XCTAssertEqual(view.themeStats.recolored, 0)
        }
        XCTAssertNil(weakView)
    }
}
