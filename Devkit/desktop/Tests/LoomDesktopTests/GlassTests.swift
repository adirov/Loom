@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class GlassTests: DesktopTextTestCase {
    private var programs: [[UInt8]] = []

    override func setUp() {
        time = 0
        programs = []
        GlassSetting.requested = .gpui
        GlassSetting.supported = { true }
        GlassClock.override = { [unowned self] in time }
    }

    override func tearDown() {
        GlassSetting.requested = nil
        GlassSetting.supported = { true }
        GlassClock.override = nil
    }

    private func screen(_ source: String, size: CGSize = CGSize(width: 400, height: 300), rightToLeft: Bool = false) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft)
        screen.painter.glass.keyWindow = { true }
        screen.painter.glass.send = { [unowned self] in
            programs.append($0)
            return true
        }
        screen.painter.glassLabels.rasterize = { text, scale, at, _ in
            let width = text.count * 7
            return GlassLabel(x: Int(Double(at.x) * scale), y: Int(Double(at.y) * scale) - 10, width: width, height: 12, advance: Double(width) / scale,
                              coverage: [UInt8](repeating: 255, count: width * 12))
        }
        draw(screen, size)
        return screen
    }

    private func draw(_ screen: Screen, _ size: CGSize = CGSize(width: 400, height: 300)) {
        screen.frame(size, scale: 1, time: time)
    }

    private func bounds(_ program: [UInt8]) -> CGRect {
        func float(_ at: Int) -> Double {
            Double(Float(bitPattern: (0..<4).reduce(UInt32(0)) { $0 | UInt32(program[at + $1]) << UInt32($1 * 8) }))
        }
        return CGRect(x: float(4), y: float(8), width: float(12), height: float(16))
    }

    private func word(_ program: [UInt8], _ at: Int) -> UInt32 {
        (0..<4).reduce(UInt32(0)) { $0 | UInt32(program[at + $1]) << UInt32($1 * 8) }
    }

    private func box(_ x: Int, _ y: Int, _ w: Int = 60, _ h: Int = 40, _ modifier: String = ".glass(radius: 10)") -> String {
        "ZStack {}.frame(width: \(w), height: \(h))\(modifier).offset(x: \(x), y: \(y))"
    }

    private func page(_ body: String) -> String {
        "ZStack(alignment: .topLeading) {\n\(body)\n}.frame(width: 400, height: 300)"
    }

    func testGlassOptionAndSettingChooseTheBackend() throws {
        XCTAssertEqual(try Options(["screen.loom", "--glass", "flat"]).glass, .flat)
        XCTAssertNil(try Options(["screen.loom"]).glass)
        XCTAssertThrowsError(try Options(["screen.loom", "--glass", "metal"]))
        GlassSetting.requested = .flat
        XCTAssertEqual(GlassSetting.active, .flat)
        XCTAssertEqual(GlassSetting.summary, "glass: flat")
        GlassSetting.requested = .gpui
        GlassSetting.supported = { false }
        XCTAssertEqual(GlassSetting.active, .flat)
        XCTAssertEqual(GlassSetting.summary, "glass: flat, this renderer has no effects for gpui")
    }

    func testMouseStepsKeepTheButtonBetweenThem() throws {
        let options = try Options(["screen.loom", "--mouse-down", "1,2", "--mouse-drag", "3,4", "--mouse-up", "5,6"])
        let kinds = options.steps.compactMap { step -> UInt32? in
            if case let .mouse(kind, _, _) = step { return kind }
            return nil
        }
        XCTAssertEqual(kinds, [1, 3, 2])
    }

    func testSegmentsAreGlassWithoutAModifier() throws {
        func drawn(_ modifier: String, x: Int = 20, y: Int = 30) throws -> [[UInt8]] {
            programs = []
            _ = try screen(page("Segments(titles: [\"One\", \"Two\"], selected: 0)\(modifier).offset(x: \(x), y: \(y))"))
            return programs
        }
        let plain = try drawn("")
        XCTAssertEqual(plain.count, 1)
        XCTAssertEqual(plain, try drawn(".glass()"))
        XCTAssertNotEqual(plain, try drawn(".glass(appearance: \"dark\")"))
        XCTAssertEqual(try drawn(".width(200).padding(h: 20, v: 8)", x: 0, y: 22), try drawn(".width(160)"))
        XCTAssertEqual(try drawn(".rotation(10)"), [])
        GlassSetting.requested = .flat
        XCTAssertEqual(try drawn(""), [])
    }

    func testModifiersBecomeTheLook() throws {
        let palette = try Palette(file: nil, name: "Day")
        func look(_ modifier: String) throws -> GlassLook? {
            let screen = try screen("Rect().frame(width: 40, height: 40)\(modifier)")
            return GlassLook.of(screen.hit(CGPoint(x: 200, y: 150)) { $0.kind == .rect }!.element, palette, keyWindow: true, pressed: true)
        }
        let plain = try XCTUnwrap(look(".glass()"))
        XCTAssertEqual([plain.radius, plain.dark ? 1 : 0, plain.clear ? 1 : 0, plain.interacting ? 1 : 0], [16, 0, 0, 0])
        XCTAssertNil(plain.tint)
        let full = try XCTUnwrap(look(#".glass(radius: 7, style: "clear", appearance: "dark", tint: [1, 0, 0, 1], tintAlpha: 0.5, clip: true, interactive: true)"#))
        XCTAssertEqual(full.radius, 7)
        XCTAssertTrue(full.dark && full.clear && full.clip && full.interacting)
        XCTAssertEqual(full.tint, [1, 0, 0, 0.5])
        XCTAssertNil(try look(""))
    }

    func testPlainGlassTakesTheHostsBaseTintAsOnTheMac() throws {
        var palette = try Palette(file: nil, name: "Night")
        palette.baseGlassTint = { $0 == "light" ? Ink(1, 1, 1) : Ink(0, 0, 1) }
        func tint(_ options: String) throws -> [Double]? {
            let screen = try screen("Rect().frame(width: 40, height: 40).glass(\(options))")
            return try XCTUnwrap(GlassLook.of(screen.hit(CGPoint(x: 200, y: 150)) { $0.kind == .rect }!.element, palette, keyWindow: true, pressed: false)).tint
        }
        XCTAssertEqual(try tint(""), [0, 0, 1, 0.3])
        XCTAssertEqual(try tint("tintAlpha: 0.65"), [0, 0, 1, 0.65])
        XCTAssertEqual(try tint("appearance: \"light\""), [1, 1, 1, 0.3])
        XCTAssertEqual(try tint("tint: [1, 0, 0, 1]"), [1, 0, 0, 1])
        XCTAssertNil(try tint("style: \"clear\""))
        XCTAssertEqual(GlassPanel(["material": "glass", "tintAlpha": 1.0], palette).fill, Ink(0, 0, 1, 0.94))
        XCTAssertEqual(GlassPanel(["material": "glass", "tint": "#ff0000"], palette).fill, Ink(1, 0, 0, 0.94))
    }

    func testGlassPaintsInDocumentOrderAndAGroupIsOneProgramAtItsContainer() throws {
        _ = try screen(page("""
        \(box(10, 10))
        ZStack(alignment: .topLeading) {
            \(box(150, 100))
            \(box(215, 100))
        }.frame(width: 400, height: 300).glassGroup(spacing: 12)
        \(box(20, 240))
        """))
        XCTAssertEqual(programs.count, 3)
        let areas = programs.map(bounds)
        XCTAssertLessThan(areas[0].midY, 100)
        XCTAssertTrue(areas[1].contains(CGPoint(x: 180, y: 120)) && areas[1].contains(CGPoint(x: 245, y: 120)))
        XCTAssertGreaterThan(areas[2].midY, 200)
        XCTAssertTrue(programs.allSatisfy { word($0, 0) == GlassProgram.magic })
    }

    private func passes(spacing: Int, _ body: String) throws -> [CGRect] {
        programs = []
        _ = try screen("""
        ZStack(alignment: .topLeading) {
            \(body)
        }.frame(width: 400, height: 300).glassGroup(spacing: \(spacing))
        """)
        return programs.map(bounds)
    }

    func testGlassOnGlassInAGroupWithoutSpacingStaysAboveItInItsOwnPass() throws {
        let pile = """
        \(box(10, 10, 150, 100))
        \(box(130, 90))
        \(box(240, 190, 150, 100))
        """
        XCTAssertEqual(try passes(spacing: 4, pile).count, 1)
        let areas = try passes(spacing: 0, pile)
        XCTAssertEqual(areas.count, 2)
        XCTAssertTrue(areas[0].contains(CGPoint(x: 30, y: 30)) && areas[0].contains(CGPoint(x: 370, y: 270)))
        XCTAssertTrue(areas[1].contains(CGPoint(x: 160, y: 110)))
        XCTAssertFalse(areas[1].contains(CGPoint(x: 30, y: 30)) || areas[1].contains(CGPoint(x: 370, y: 270)))
    }

    func testAPassWithoutSpacingHoldsOnlyClearGlassOfOneLook() throws {
        XCTAssertEqual(try passes(spacing: 0, box(20, 20) + "\n" + box(200, 20)).count, 1)
        XCTAssertEqual(try passes(spacing: 0, box(20, 20) + "\n" + box(200, 20, 60, 40, ".glass(radius: 10, tint: [1, 0, 0, 1])")).count, 2)
        XCTAssertEqual(try passes(spacing: 0, box(20, 20) + "\n" + box(200, 20, 120, 90)).count, 2)
        let rect = "Rect().fill(\"#FF0000\").frame(width: 100, height: 60).offset(x: 180, y: 10)"
        XCTAssertEqual(try passes(spacing: 0, [box(20, 20), rect, box(200, 20)].joined(separator: "\n")).count, 2)
        XCTAssertEqual(try passes(spacing: 0, [box(20, 20), box(200, 20), rect].joined(separator: "\n")).count, 1)
    }

    func testGlassAndTheViewsBetweenItStandWhereTheirPathsPutThem() throws {
        let rect = "Rect().fill(\"#FF0000\").frame(width: 100, height: 60).offset(x: 180, y: 500).scrollPath(offset: 0, at: [0, 100], x: [180, 180], y: [500, 10])"
        let screen = try screen(page("""
        ScrollView { Rect().frame(width: 10, height: 900) }.frame(width: 400, height: 300).id("scroll")
        ZStack(alignment: .topLeading) { \([box(20, 20), rect, box(200, 20)].joined(separator: "\n")) }.frame(width: 400, height: 300).glassGroup(spacing: 0)
        \(box(20, 240)).scrollPath(offset: 0, at: [0, 100], x: [20, 300], y: [240, 150], scale: [1, 0.5])
        """))
        XCTAssertEqual(programs.count, 2)
        let rest = bounds(programs[1])
        programs = []
        try XCTUnwrap(screen.element(withId: "scroll")).scrollOffset.y = 100
        draw(screen)
        XCTAssertEqual(programs.count, 3)
        let moved = try bounds(XCTUnwrap(programs.last))
        XCTAssertEqual([moved.midX, moved.midY], [315, 160])
        XCTAssertEqual(moved.width, rest.width / 2, accuracy: 6)
    }

    func testStillGlassIsBuiltOnceAndAsksForNoFrame() throws {
        let screen = try screen(page(box(100, 80, 200, 120)))
        XCTAssertEqual(screen.painter.glass.builds, 1)
        XCTAssertNil(screen.painter.wake)
        time = 1
        draw(screen)
        time = 2
        draw(screen)
        XCTAssertEqual(screen.painter.glass.builds, 1)
        XCTAssertEqual(screen.painter.glass.paints, 3)
        XCTAssertEqual(programs[0], programs[2])
        XCTAssertNil(screen.painter.wake)
    }

    func testScrollingMovesGlassAndRebuildsIt() throws {
        let screen = try screen("""
        ScrollView {
            VStack(spacing: 0) {
                ZStack {}.frame(width: 100, height: 60).glass().margin(top: 100)
                Rect().frame(width: 10, height: 900)
            }
        }.frame(width: 400, height: 300)
        """)
        let before = bounds(programs[0])
        screen.scroll(CGPoint(x: 200, y: 150), dx: 0, dy: -40, precise: true)
        draw(screen)
        XCTAssertEqual(screen.painter.glass.builds, 2)
        XCTAssertEqual(bounds(programs.last!).minY, before.minY - 40, accuracy: 2)
    }

    func testFlatSettingOtherTransformsAndOffscreenDrawNoEffect() throws {
        GlassSetting.requested = .flat
        _ = try screen(page(box(100, 80)))
        XCTAssertTrue(programs.isEmpty)
        GlassSetting.requested = .gpui
        for turned in ["rotation(20)", "scale(x: 1.5, y: 1)", "scale(x: -1, y: 1)"] {
            XCTAssertEqual(try screen(page(box(100, 80, 60, 40, ".glass().\(turned)"))).painter.flatPanels, 1, turned)
        }
        XCTAssertTrue(programs.isEmpty)
        _ = try screen(page(box(900, 900)))
        XCTAssertTrue(programs.isEmpty)
    }

    private func centered(_ glass: String, _ modifiers: String = "") -> String {
        "ZStack { ZStack { \(glass) }.frame(width: 200, height: 160)\(modifiers) }.frame(width: 400, height: 300)"
    }

    private func assertGrown(_ area: CGRect, _ rest: CGRect, by zoom: CGFloat, _ message: String, line: UInt = #line) {
        XCTAssertEqual(area.width, rest.width * zoom, accuracy: 6, message, line: line)
        XCTAssertEqual(area.height, rest.height * zoom, accuracy: 6, message, line: line)
        XCTAssertEqual(area.midX, 200, accuracy: 3, message, line: line)
        XCTAssertEqual(area.midY, 150, accuracy: 3, message, line: line)
    }

    func testGlassGrowsWithEveryScaleAboveIt() throws {
        let glass = "ZStack {}.frame(width: 80, height: 40).glass(radius: 10)", star = "Rect(\"M30 0 L60 60 L0 60 Z\").frame(width: 60, height: 60).glass()"
        for content in [glass, star, "ZStack { \(glass) }.frame(width: 100, height: 60).glassGroup(spacing: 4)", "ZStack { \(glass) }.frame(width: 100, height: 60).glassGroup()"] {
            _ = try screen(centered(content))
            let rest = bounds(programs.last!)
            for (inner, outer) in [(1, 0.5), (1, 1.4), (1.5, 0.8)] as [(CGFloat, CGFloat)] {
                programs = []
                let screen = try screen(centered("ZStack { \(content) }.frame(width: 120, height: 80).scale(\(inner))", ".scale(\(outer))"))
                XCTAssertEqual([programs.count, screen.painter.flatPanels], [1, 0], "\(content) \(inner) \(outer)")
                assertGrown(bounds(programs[0]), rest, by: inner * outer, "\(content) \(inner) \(outer)")
            }
        }
    }

    func testGlassIsDrawnFromTheFirstToTheLastFrameOfAScale() throws {
        let glass = "ZStack {}.frame(width: 80, height: 40).glass(radius: 10)"
        _ = try screen(centered(glass))
        let still = try XCTUnwrap(programs.last), rest = bounds(still)
        let screen = try screen("state run = 0\n" + centered(glass, ".keyframes(scale: [0.5, 1.4, 1], times: [0, 0.5, 1], duration: 1, curve: \"linear\", restart: run)"))
        _ = paint(screen, at: 1)
        screen.runtime.set("run", .int(1))
        _ = paint(screen, at: 2)
        for (moment, zoom) in [(2, 0.5), (2.25, 0.95), (2.5, 1.4), (2.75, 1.2)] as [(Double, CGFloat)] {
            let areas = paint(screen, at: moment)
            XCTAssertEqual([areas.count, screen.painter.flatPanels], [1, 0], "\(moment)")
            assertGrown(try XCTUnwrap(areas.first), rest, by: zoom, "\(moment)")
        }
        _ = paint(screen, at: 4)
        XCTAssertEqual(programs, [still])
        XCTAssertNil(screen.painter.wake)
    }

    func testGlassControlsKeepTheirLookInAScaledView() throws {
        let segments = #"Segments(titles: ["One", "Two"], selected: 0, glassSize: "xl").frame(width: 160, height: 40)"#
        _ = try screen(centered(segments))
        let rest = bounds(programs.last!)
        programs = []
        let scaled = try screen(centered(segments, ".scale(1.5)"))
        XCTAssertEqual([programs.count, scaled.painter.segmented.count], [1, 1])
        assertGrown(bounds(programs[0]), rest, by: 1.5, segments)

        let toggle = "state on = false\n" + centered("Toggle(isOn: $on).frame(width: 44, height: 24)", ".scale(1.5)")
        programs = []
        let held = try screen(toggle)
        XCTAssertTrue(programs.isEmpty)
        held.down(CGPoint(x: 185, y: 150), button: 0, clicks: 1, modifiers: 0)
        _ = paint(held, at: 0)
        XCTAssertEqual(paint(held, at: 0.5).count, 1)
        XCTAssertGreaterThan(bounds(programs[0]).height, 24 * 1.5)
    }

    func testARendererWithoutEffectsOrARefusedProgramDrawsTheFlatPanel() throws {
        let source = page("""
        \(box(10, 10))
        ZStack(alignment: .topLeading) {
            \(box(150, 100))
            \(box(215, 100))
        }.frame(width: 400, height: 300).glassGroup(spacing: 12)
        """)
        var effects = false
        GlassSetting.supported = { effects }
        let screen = try screen(source)
        XCTAssertTrue(programs.isEmpty)
        XCTAssertEqual(screen.painter.flatPanels, 3)
        effects = true
        draw(screen)
        XCTAssertEqual(programs.count, 2)
        XCTAssertEqual(screen.painter.flatPanels, 0)
        screen.painter.glass.send = { _ in false }
        draw(screen)
        XCTAssertEqual(screen.painter.flatPanels, 3)
    }

    func testAChangedAnswerFromTheRendererLaysTheSegmentsOutAgain() throws {
        var effects = true
        GlassSetting.supported = { effects }
        let screen = try screen("""
        VStack { Segments(titles: ["One", "Two"], selected: 0, glassSize: "xl") }.frame(width: 400, height: 50)
        """, size: CGSize(width: 400, height: 50))
        let size = CGSize(width: 400, height: 50)
        func width() throws -> CGFloat { try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 25)) { $0.kind == .segments }?.element).frame.width }
        let glass = try width()
        effects = false
        draw(screen, size)
        let flat = try width()
        XCTAssertNotEqual(glass, flat)
        effects = true
        draw(screen, size)
        XCTAssertEqual(try width(), glass)
    }

    func testInteractiveGlassWithAPressScaleOnlySwells() throws {
        let plain = try screen(page(box(100, 80, 100, 50, ".glass(interactive: true).onTap { emit(\"tap\") }")))
        let scaled = try screen(page(box(100, 80, 100, 50, ".glass(interactive: true).pressScale(0.5).onTap { emit(\"tap\") }")))
        var widths: [[CGFloat]] = []
        for screen in [plain, scaled] {
            time = 0
            programs = []
            screen.down(CGPoint(x: 150, y: 105), button: 0, clicks: 1, modifiers: 0)
            widths.append([0.05, 0.15, 0.4, 2].map {
                time = $0
                draw(screen)
                return bounds(programs.last!).width
            })
            XCTAssertNil(screen.painter.presses.target)
        }
        XCTAssertEqual(widths[0], widths[1])
    }

    func testAPressScaledViewScalesItsGlassAndKeepsIt() throws {
        let screen = try screen(page(box(100, 80, 100, 50, ".glass().pressScale(0.5).onTap { emit(\"tap\") }")))
        let rest = bounds(programs[0])
        screen.down(CGPoint(x: 150, y: 105), button: 0, clicks: 1, modifiers: 0)
        time = 1
        draw(screen)
        XCTAssertEqual(screen.painter.flatPanels, 0)
        XCTAssertLessThan(bounds(programs.last!).width, rest.width)
        XCTAssertEqual(bounds(programs.last!).midX, rest.midX, accuracy: 2)
    }

    func testAPressWhoseReleaseIsLostLetsGoOfTheGlassControls() throws {
        let (screen, taps, centres) = try segments()
        let size = CGSize(width: 400, height: 50)
        for lost in 0..<2 {
            screen.down(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: centres[2], y: 18), held: true)
            if lost == 0 {
                screen.move(CGPoint(x: centres[2], y: 18), held: false)
            } else {
                screen.down(CGPoint(x: 5, y: 45), button: 0, clicks: 1, modifiers: 0)
            }
            XCTAssertNil(screen.segmenting)
            screen.up(CGPoint(x: centres[2], y: 18), button: 0, clicks: 1, modifiers: 0)
            time += 5
            draw(screen, size)
            draw(screen, size)
            XCTAssertNil(screen.painter.wake)
        }
        XCTAssertEqual(taps(), [])
    }

    func testAnotherButtonDoesNotReleaseAGlassSegment() throws {
        let (screen, taps, centres) = try segments()
        screen.down(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
        screen.up(CGPoint(x: centres[1], y: 18), button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(taps(), [])
        screen.up(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(taps(), ["1"])
    }

    func testPathGlassKeepsAFlatPanelAloneAndInAGroup() throws {
        let path = "M30 0 L60 60 L0 60 Z"
        let source = page("""
        Rect("\(path)").frame(width: 60, height: 60).glass().offset(x: 20, y: 20)
        ZStack(alignment: .topLeading) {
            Rect("\(path)").frame(width: 60, height: 60).glass().offset(x: 150, y: 100)
            \(box(208, 120))
        }.frame(width: 400, height: 300).glassGroup(spacing: 10)
        """)
        var effects = false
        GlassSetting.supported = { effects }
        let screen = try screen(source)
        XCTAssertEqual(screen.painter.flatPanels, 3)
        effects = true
        draw(screen)
        XCTAssertEqual(screen.painter.flatPanels, 0)
        screen.painter.glass.send = { _ in false }
        draw(screen)
        XCTAssertEqual(screen.painter.flatPanels, 3)
    }

    func testHoveringGlassSegmentsReachesTheControlAndThenRests() throws {
        let (screen, taps, centres) = try segments()
        let size = CGSize(width: 400, height: 50)
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 18)) { $0.kind == .segments }?.element)
        let control = try XCTUnwrap(screen.painter.glassControl(element))
        screen.move(CGPoint(x: centres[2], y: 18), held: false)
        XCTAssertFalse(control.hover(at: control.origin.applying(.init(translationX: control.model.layout.pillFrames[2].midX, y: 10))))
        screen.move(CGPoint(x: 5, y: 45), held: false)
        XCTAssertTrue(control.hover(at: control.origin.applying(.init(translationX: control.model.layout.pillFrames[0].midX, y: 10))))
        screen.move(CGPoint(x: 5, y: 45), held: false)
        time = 5
        draw(screen, size)
        draw(screen, size)
        XCTAssertNil(screen.painter.wake)
        XCTAssertEqual(taps(), [])
    }

    func testAScreenReaderPressPicksAGlassSegment() throws {
        let (screen, taps, _) = try segments()
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 18)) { $0.kind == .segments }?.element)
        let node = try XCTUnwrap(screen.accessNodes().first { $0.role == .radioButton && $0.label == "Three" })
        XCTAssertEqual(node.element === element, true)
        screen.perform(node, .press, value: .nan, text: "")
        XCTAssertEqual(taps(), ["2"])
    }

    func testPathAndPathGroupsBecomePrograms() throws {
        let path = "M30 0 L60 60 L0 60 Z"
        _ = try screen(page("Rect(\"\(path)\").frame(width: 60, height: 60).glass().offset(x: 50, y: 50)"))
        _ = try screen(page("""
        ZStack(alignment: .topLeading) {
            Rect("\(path)").frame(width: 60, height: 60).glass().offset(x: 50, y: 50)
            \(box(108, 70))
        }.frame(width: 400, height: 300).glassGroup(spacing: 10)
        """))
        XCTAssertEqual(programs.count, 2)
        XCTAssertGreaterThan(programs[1].count, programs[0].count)
    }

    private func grouped(_ content: String) throws -> [CGRect] {
        programs = []
        _ = try screen(page("""
        ZStack(alignment: .topLeading) {
            \(box(150, 100))
            \(content)
        }.frame(width: 400, height: 300).glassGroup(spacing: 12)
        """))
        return programs.map(bounds)
    }

    func testGlassInsideAChangedViewStaysOutOfTheGroup() throws {
        let holder = "ZStack(alignment: .topLeading) { \(box(215, 100)) }.frame(width: 400, height: 300)"
        XCTAssertEqual(try grouped(holder).count, 1)
        XCTAssertEqual(try grouped(holder + ".offset(x: 2)").count, 1)
        for change in ["clip()", "opacity(0.5)", "border(\"#FF0000\", width: 1)", "background(\"#FF0000\")", "hoverColor(\"#FF0000\")", "shadow(4)"] {
            XCTAssertEqual(try grouped("\(holder).\(change)").count, 2, change)
        }
        XCTAssertEqual(try grouped("ScrollView { \(box(215, 100)) }.frame(width: 400, height: 300)").count, 2)
    }

    func testChangedGlassStaysOutOfTheGroup() throws {
        XCTAssertEqual(try grouped(box(215, 100)).count, 1)
        for glass in [".glass(radius: 10, clip: true)", ".glass(radius: 10).border(\"#FF0000\", width: 1)", ".glass(radius: 10).shadow(4)", ".glass(radius: 10).pressColor(\"#FF0000\")"] {
            XCTAssertEqual(try grouped(box(215, 100, 60, 40, glass)).count, 2, glass)
        }
    }

    func testGlassOnAnInteractiveGlassIsDrawnAboveIt() throws {
        func card(_ glass: String) -> String {
            "ZStack(alignment: .topLeading) { \(box(10, 10, 30, 20)) }.frame(width: 100, height: 80)\(glass).offset(x: 215, y: 100)"
        }
        XCTAssertEqual(try grouped(card(".glass(radius: 10)")).count, 1)
        let areas = try grouped(card(".glass(radius: 10, interactive: true)"))
        XCTAssertEqual(areas.count, 2)
        XCTAssertTrue(areas[0].contains(CGPoint(x: 180, y: 120)))
        XCTAssertLessThan(try XCTUnwrap(areas.last).width, areas[0].width)
    }

    func testCoverageFillsTheInsideOfAnOutline() throws {
        let square: [[(x: Double, y: Double)]] = [[(1, 1), (3, 1), (3, 3), (1, 3)]]
        let coverage = try XCTUnwrap(GlassPath.coverage(square, rect: CGRect(x: 0, y: 0, width: 4, height: 4), scale: 1, width: 4, height: 4))
        XCTAssertEqual(coverage, [0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0])
    }

    func testOnlyAnEnabledPressedViewSwellsItsGlass() throws {
        let glass = ".glass(interactive: true)", tap = ".onTap { emit(\"tap\") }", fill = "Rect().fillWidth().fillHeight()"
        func swells(_ content: String, _ modifiers: String) throws -> Bool {
            let screen = try screen(page("ZStack { \(content) }.frame(width: 100, height: 50)\(modifiers).offset(x: 100, y: 80)"))
            screen.down(CGPoint(x: 150, y: 105), button: 0, clicks: 1, modifiers: 0)
            return !screen.painter.swells.isEmpty
        }
        XCTAssertTrue(try swells("Text(\"Label\")", glass + tap))
        XCTAssertTrue(try swells("Text(\"Label\")", ".glass(interactive: true, look: \"baked\")" + tap))
        XCTAssertTrue(try swells(fill + tap, glass))
        XCTAssertFalse(try swells("Text(\"Label\")", glass + tap + ".disabled(true)"))
        XCTAssertFalse(try swells(fill + tap, glass + ".disabled(true)"))
        XCTAssertFalse(try swells("Text(\"Label\")", glass))
        XCTAssertFalse(try swells("Text(\"Label\").selectable()", glass + tap))
        XCTAssertFalse(try swells("Segments(titles: [\"One\", \"Two\"], selected: 0).fillWidth()", glass + tap))
        XCTAssertFalse(try swells(fill + glass, tap))
    }

    func testInteractivePressSwellsThenSettles() throws {
        let screen = try screen(page(box(100, 80, 100, 50, ".glass(interactive: true).onTap { emit(\"tap\") }")))
        let rest = bounds(programs[0])
        screen.down(CGPoint(x: 150, y: 105), button: 0, clicks: 1, modifiers: 0)
        time = 0.1
        draw(screen)
        XCTAssertNotNil(screen.painter.wake)
        XCTAssertGreaterThanOrEqual(bounds(programs.last!).width, rest.width)
        XCTAssertNotEqual(programs.last!, programs[0])
        time = 3
        draw(screen)
        XCTAssertNil(screen.painter.wake)
        screen.up(CGPoint(x: 150, y: 105), button: 0, clicks: 1, modifiers: 0)
        time = 3.05
        draw(screen)
        XCTAssertNotNil(screen.painter.wake)
        time = 8
        draw(screen)
        draw(screen)
        XCTAssertNil(screen.painter.wake)
        XCTAssertTrue(screen.painter.swells.isEmpty)
        XCTAssertEqual(bounds(programs.last!), rest)
    }

    private func paint(_ screen: Screen, at next: Double, _ size: CGSize = CGSize(width: 400, height: 300), apart: Bool = false) -> [CGRect] {
        time = next
        programs = []
        draw(screen, size)
        if apart { screen.painter.paintLifted(on: Canvas()) }
        return programs.map(bounds)
    }

    private func animating(_ grouped: Bool) throws -> [CGRect] {
        time = 0
        let screen = try screen("""
        state on = false
        ZStack(alignment: .topLeading) {
            ZStack {}.frame(width: on ? 160 : 60, height: 40).glass(radius: 10).offset(x: on ? 100 : 20, y: 40).animation(duration: 1, curve: "linear")
        }.frame(width: 400, height: 300)\(grouped ? ".glassGroup(spacing: 4)" : "")
        """)
        let start = paint(screen, at: 1)
        screen.runtime.set("on", .bool(true))
        _ = paint(screen, at: 2)
        let middle = paint(screen, at: 2.5), end = paint(screen, at: 4)
        XCTAssertEqual([start.count, middle.count, end.count], [1, 1, 1])
        return [start[0], middle[0], end[0]]
    }

    private func still(_ width: Int, _ x: Int) throws -> CGRect {
        time = 0
        let screen = try screen(page("ZStack {}.frame(width: \(width), height: 40).glass(radius: 10).offset(x: \(x), y: 40)"))
        return paint(screen, at: 1)[0]
    }

    func testAnAnimatedFrameMovesItsGlass() throws {
        let frames = try animating(false)
        XCTAssertEqual(frames, [try still(60, 20), try still(110, 60), try still(160, 100)])
    }

    func testAGroupMemberAnimatesAsTheDrawingDoes() throws {
        XCTAssertEqual(try animating(true), try animating(false))
    }

    func testAFadingGroupMemberLeavesTheGroupUntilItIsOpaque() throws {
        let screen = try screen("""
        state on = false
        ZStack(alignment: .topLeading) {
            \(box(20, 20))
            ZStack {}.frame(width: 60, height: 40).glass(radius: 10).opacity(on ? 0.2 : 1).offset(x: 90, y: 20).animation(duration: 1, curve: "linear")
        }.frame(width: 400, height: 300).glassGroup(spacing: 4)
        """)
        XCTAssertEqual(paint(screen, at: 1).count, 1)
        screen.runtime.set("on", .bool(true))
        _ = paint(screen, at: 2)
        XCTAssertEqual(paint(screen, at: 2.5).count, 2)
    }

    func testAGroupMemberThatEntersOrLeavesHasItsOwnGlassUntilItRests() throws {
        let screen = try screen("""
        state on = false
        ZStack(alignment: .topLeading) {
            \(box(20, 20))
            if on { \(box(90, 20)).transition("fade/1/linear|fade/1/linear") }
        }.frame(width: 400, height: 300).glassGroup(spacing: 4)
        """)
        XCTAssertEqual(paint(screen, at: 1).count, 1)
        screen.runtime.set("on", .bool(true))
        _ = paint(screen, at: 2)
        XCTAssertEqual(paint(screen, at: 2.5).count, 2)
        XCTAssertEqual(paint(screen, at: 4).count, 1)
        screen.runtime.set("on", .bool(false))
        _ = paint(screen, at: 5)
        XCTAssertEqual(paint(screen, at: 5.5).count, 2)
        XCTAssertEqual(paint(screen, at: 7).count, 1)
    }

    private func swipeList(_ grouped: Bool) throws -> (Screen, CGRect, CGRect) {
        time = 0
        let screen = try screen("""
        VStack(spacing: 0) {
            ZStack {
                ZStack {}.frame(width: 80, height: 30).glass(radius: 8)
            }.frame(width: 400, height: 50)\(grouped ? ".glassGroup(spacing: 4)" : "").id("row").reveal(trailing: [["id": "pin", "title": "Pin"]]) { emit("swipe", action) }
            Spacer()
        }
        """)
        screen.clock.uptime = { [unowned self] in time }
        let rest = paint(screen, at: 1)
        XCTAssertEqual(rest.count, 1)
        for step in 1...10 {
            time = 1 + Double(step) * 0.05
            _ = screen.scroll(CGPoint(x: 200, y: 25), dx: -6, dy: 0, precise: true)
        }
        let swiped = paint(screen, at: 1.6)
        XCTAssertEqual(swiped.count, 1)
        return (screen, rest[0], try XCTUnwrap(swiped.first))
    }

    func testGlassInASwipedRowFollowsTheSwipe() throws {
        hold(Screen.reportsLift, true) { Screen.reportsLift = $0 }
        let (_, rest, swiped) = try swipeList(false)
        XCTAssertLessThan(swiped.minX, rest.minX - 20)
        XCTAssertEqual(swiped.minY, rest.minY)
        let grouped = try swipeList(true)
        XCTAssertEqual([grouped.1, grouped.2], [rest, swiped])
    }

    private func reorderList(_ grouped: Bool, _ content: String = "ZStack {}.frame(width: 80, height: 30).glass(radius: 8)", hold: Bool = false) throws -> Screen {
        time = 0
        let screen = try screen("""
        state rows = ["a", "b", "c"]
        state tab = 0
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                for row in rows key row {
                    ZStack { \(content) }.frame(width: 400, height: 50).id(row)
                }.onMove\(hold ? "(hold: true)" : "") { emit("move", from, to) }
            }.frame(width: 400, height: 150).clip()\(grouped ? ".glassGroup(spacing: 4)" : "")
            Spacer()
        }.frame(width: 400, height: 300)
        """)
        screen.clock.uptime = { [unowned self] in time }
        draw(screen)
        return screen
    }

    func testGlassInALiftedRowIsDrawnLastWhereTheRowIs() throws {
        for (grouped, apart) in [(false, false), (true, false), (false, true)] {
            let screen = try reorderList(grouped)
            let rest = paint(screen, at: 1)
            screen.down(CGPoint(x: 30, y: 75), button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: 30, y: 180), held: true)
            XCTAssertEqual(screen.reorder?.drag.phase, .dragging)
            screen.painter.holdsContent = apart
            let lifted = paint(screen, at: 2, apart: apart)
            if !grouped { XCTAssertEqual(try XCTUnwrap(lifted.last).minY, rest[1].minY + 105, accuracy: 1) }
            XCTAssertEqual(try XCTUnwrap(lifted.last).midY, 180, accuracy: 3, "grouped \(grouped)")
            XCTAssertEqual(lifted.count, grouped ? 2 : 3)
        }
    }

    func testARowThatLiftsOrSwipesTakesOverTheGlassPress() throws {
        let interactive = "ZStack {}.frame(width: 80, height: 30).glass(radius: 8, interactive: true).onTap { emit(\"tap\") }"
        let screen = try reorderList(false, interactive)
        screen.down(CGPoint(x: 200, y: 25), button: 0, clicks: 1, modifiers: 0)
        let held = try XCTUnwrap(screen.painter.swells.values.first)
        XCTAssertTrue(held.press.pressed)
        screen.move(CGPoint(x: 200, y: 120), held: true)
        XCTAssertEqual(screen.reorder?.drag.phase, .dragging)
        XCTAssertFalse(held.press.pressed)

        let lift = Screen.reportsLift
        Screen.reportsLift = true
        defer { Screen.reportsLift = lift }
        let (swiping, _, _) = try swipeList(false)
        _ = swiping.lift()
        let (other, row) = try segmentRow(".reveal(trailing: [[\"id\": \"pin\", \"title\": \"Pin\"]]) { emit(\"swipe\", action) }")
        other.down(CGPoint(x: row[0], y: 25), button: 0, clicks: 1, modifiers: 0)
        other.move(CGPoint(x: row[1], y: 25), held: true)
        for step in 1...10 {
            time = 1 + Double(step) * 0.05
            _ = other.scroll(CGPoint(x: 200, y: 45), dx: -6, dy: 0, precise: true)
        }
        other.up(CGPoint(x: row[1], y: 25), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(picked, [])
    }

    private var picked: [String] = []

    private func segmentRow(_ modifier: String) throws -> (Screen, [CGFloat]) {
        time = 0
        picked = []
        let screen = try screen("""
        state pick = 0
        VStack(spacing: 0) {
            ZStack {
                Segments(titles: ["One", "Two"], binding: $pick, glassSize: "xl").onTap { emit("pick", pick) }
            }.frame(width: 400, height: 50).id("row")\(modifier)
            Spacer()
        }
        """)
        screen.clock.uptime = { [unowned self] in time }
        screen.hear { [unowned self] name, _ in picked.append(name) }
        draw(screen)
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 25)) { $0.kind == .segments }?.element)
        let origin = screen.window(element).apply(.zero)
        return (screen, screen.segmentFrames(of: element).map { origin.x + $0.midX })
    }

    func testAHeldGlassSegmentDoesNotLiftItsRow() throws {
        time = 0
        let screen = try reorderList(false, #"Segments(titles: ["One", "Two"], binding: $tab, glassSize: "xl")"#, hold: true)
        screen.down(CGPoint(x: 200, y: 25), button: 0, clicks: 1, modifiers: 0)
        XCTAssertNil(screen.reorder)
        screen.up(CGPoint(x: 200, y: 25), button: 0, clicks: 1, modifiers: 0)
        XCTAssertNil(screen.reorder)
    }

    func testGlassBehindChangingTextIsNotRebuilt() throws {
        let screen = try screen("""
        state n = 128
        ZStack { Text("\\(n)").counter().frame(width: 100, height: 40).glass(radius: 10) }
        """)
        _ = paint(screen, at: 1)
        let builds = screen.painter.glass.builds
        screen.runtime.set("n", .int(129))
        XCTAssertEqual(paint(screen, at: 2).count, 1)
        XCTAssertEqual(paint(screen, at: 2.2).count, 1)
        XCTAssertGreaterThan(screen.painter.contentSteps, 0)
        XCTAssertEqual(screen.painter.glass.builds, builds)
    }

    private func segments() throws -> (Screen, () -> [String], [CGFloat]) {
        let screen = try screen("""
        state tab = 0
        state gone = ""
        VStack {
            if gone != "removed" {
                Segments(titles: gone == "empty" ? [] : ["One", "Two", "Three"], binding: $tab, glassSize: "xl").onTap { emit("tap", tab) }
                    .hidden(gone == "hidden").disabled(gone == "disabled").busy(gone == "busy")
            }
            Rect().frame(width: 10, height: 10).onTap { tab = 2 }
        }.frame(width: 400, height: 50)
        """, size: CGSize(width: 400, height: 50))
        var seen: [String] = []
        screen.hear { _, args in seen.append(args.map(\.text).joined()) }
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 18)) { $0.kind == .segments }?.element)
        let control = try XCTUnwrap(screen.painter.glassControl(element))
        let left = screen.window(element).apply(control.origin).x
        return (screen, { seen }, control.model.layout.pillFrames.map { left + $0.midX })
    }

    func testGlassSegmentsAskForAFrameWhenThePointerReachesAnotherTitle() throws {
        let (screen, _, centres) = try segments()
        for (x, asks) in [(centres[1], true), (centres[1] + 1, false), (centres[2], true), (centres[2] + 1, false)] {
            time += 10
            draw(screen, CGSize(width: 400, height: 50))
            screen.move(CGPoint(x: x, y: 18), held: false)
            XCTAssertEqual(screen.awaitsFrame, asks, "\(x)")
        }
    }

    func testGlassSegmentsPickOnReleaseAndFollowADrag() throws {
        let (screen, taps, centres) = try segments()
        screen.down(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(taps(), [])
        screen.up(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(taps(), ["1"])
        time = 2
        draw(screen, CGSize(width: 400, height: 50))
        screen.down(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
        for step in 1...6 {
            time += 0.05
            screen.move(CGPoint(x: centres[1] + (centres[2] - centres[1]) * CGFloat(step) / 6, y: 18), held: true)
            draw(screen, CGSize(width: 400, height: 50))
        }
        XCTAssertNotNil(screen.painter.wake)
        screen.up(CGPoint(x: centres[2], y: 18), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(taps(), ["1", "2"])
        time = 10
        draw(screen, CGSize(width: 400, height: 50))
        draw(screen, CGSize(width: 400, height: 50))
        XCTAssertNil(screen.painter.wake)
        let builds = screen.painter.glass.builds
        time = 11
        draw(screen, CGSize(width: 400, height: 50))
        XCTAssertEqual(screen.painter.glass.builds, builds)
    }

    func testGlassSegmentsThatVanishOrStopDuringAPressPickNothing() throws {
        let size = CGSize(width: 400, height: 50)
        for gone in ["", "removed", "hidden", "disabled", "busy", "empty"] {
            time = 0
            let (screen, taps, centres) = try segments()
            screen.down(CGPoint(x: centres[0], y: 18), button: 0, clicks: 1, modifiers: 0)
            XCTAssertNotNil(screen.segmenting)
            screen.move(CGPoint(x: centres[1], y: 18), held: true)
            screen.show(["gone": .string(gone)])
            time = 0.1
            draw(screen, size)
            XCTAssertEqual(screen.segmenting == nil, !gone.isEmpty, gone)
            XCTAssertEqual(screen.painter.segmented.values.first?.model.pressing ?? false, gone.isEmpty, gone)
            screen.up(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(taps(), gone.isEmpty ? ["1"] : [], gone)
            XCTAssertEqual(screen.runtime.value(of: "tab"), .int(gone.isEmpty ? 1 : 0), gone)
            XCTAssertNil(screen.segmenting)
            XCTAssertNotEqual(screen.painter.segmented.values.first?.model.pressing, true, gone)
            screen.show(["gone": .string("")])
            for next in [3.0, 6] {
                time = next
                draw(screen, size)
            }
            screen.click(CGPoint(x: centres[2], y: 18))
            XCTAssertEqual(taps().last, "2", gone)
        }
    }

    func testHoverFindsTheTitlesOfAGlassControlInAWiderFrame() throws {
        let screen = try screen("""
        Segments(titles: ["One", "Two", "Three"], selected: 0, glassSize: "xl").frame(width: 400, height: 50)
        """, size: CGSize(width: 400, height: 50))
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 25)) { $0.kind == .segments }?.element)
        let control = try XCTUnwrap(screen.painter.glassControl(element))
        XCTAssertGreaterThan(control.origin.x, 0)
        XCTAssertEqual(control.model.layout.pillFrames.map { control.hover(at: CGPoint(x: control.origin.x + $0.midX, y: 25)) }, [true, true, true])
    }

    func testHeldGlassSegmentsSurviveTheScrollOfTheirLazyList() throws {
        let size = CGSize(width: 400, height: 50)
        let screen = try screen("""
        state tab = 0
        ScrollView { List(spacing: 0) { for row in range(200) key row {
            if row == 0 { Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").onTap { emit("tap", tab) } } else { Rect().frame(width: 400, height: 40) }
        } } }.fillWidth().fillHeight()
        """, size: size)
        var picked: [String] = []
        screen.hear { _, args in picked.append(args.map(\.text).joined()) }
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 18)) { $0.kind == .segments }?.element)
        let control = try XCTUnwrap(screen.painter.glassControl(element)), left = screen.window(element).apply(control.origin).x
        let centres = control.model.layout.pillFrames.map { CGPoint(x: left + $0.midX, y: 18) }
        screen.down(centres[0], button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(screen.segmenting === element)
        for dy in [-4000.0, 4000] {
            screen.scroll(centres[0], dx: 0, dy: dy, precise: true)
            for _ in 0..<2 {
                time += 0.1
                draw(screen, size)
            }
        }
        screen.move(centres[1], held: true)
        screen.up(centres[1], button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(picked, ["1"])
    }

    func testGlassSegmentsInAScreenThatWentAwayPickNothing() throws {
        let size = CGSize(width: 400, height: 50)
        for gone in ["", "removed", "hidden"] {
            time = 0
            let (child, taps, centres) = try segments()
            let window = try screen("""
            state gone = ""
            VStack { if gone != "removed" { Media("screen:child").frame(width: 400, height: 50).hidden(gone == "hidden") } }.frame(width: 400, height: 50)
            """, size: size)
            window.embedded = { $0 == "screen:child" ? child : nil }
            draw(window, size)
            window.down(CGPoint(x: centres[0], y: 18), button: 0, clicks: 1, modifiers: 0)
            XCTAssertNotNil(child.segmenting)
            window.show(["gone": .string(gone)])
            time = 0.1
            draw(window, size)
            XCTAssertEqual(child.segmenting == nil, !gone.isEmpty, gone)
            window.move(CGPoint(x: centres[1], y: 18), held: true)
            window.up(CGPoint(x: centres[1], y: 18), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(taps(), gone.isEmpty ? ["1"] : [], gone)
        }
    }

    func testABindingChangeMovesTheGlassSelection() throws {
        let (screen, _, _) = try segments()
        time = 1
        screen.change(0) { $0.set("tab", .int(2)) }
        draw(screen, CGSize(width: 400, height: 50))
        XCTAssertNotNil(screen.painter.wake)
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 18)) { $0.kind == .segments }?.element)
        XCTAssertEqual(screen.painter.glassControl(element)?.model.selected, 2)
    }

    func testGlassSegmentsShowTheSegmentTheDocumentPicksOnRelease() throws {
        try pickThird(action: "tab = newValue == 2 ? 1 : newValue", times: 2, shows: 1)
    }

    func testGlassSegmentsGoBackWhenTheDocumentRefusesAPick() throws {
        try pickThird(action: "tab = newValue == 2 ? tab : newValue", times: 1, shows: 0)
    }

    func testGlassSegmentsShowASelectionMadeWhileThePointerIsDown() throws {
        let (screen, _, _) = try segments()
        let size = CGSize(width: 400, height: 50)
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 18)) { $0.kind == .segments }?.element)
        let control = try XCTUnwrap(screen.painter.glassControl(element))
        control.press(at: CGPoint(x: control.origin.x + control.model.layout.pillFrames[1].midX, y: 18))
        time = 1
        screen.change(0) { $0.set("tab", .int(2)) }
        draw(screen, size)
        control.cancel()
        for moment in [1.1, 3] {
            time = moment
            draw(screen, size)
        }
        XCTAssertEqual(control.model.state(at: time).rect, control.model.layout.pillFrames[2])
    }

    private func pickThird(action: String, times: Int, shows expected: Int) throws {
        let size = CGSize(width: 400, height: 50)
        let screen = try screen("""
        state tab = 0
        Segments(titles: ["One", "Two", "Three"], selected: tab, glassSize: "xl").onChange { \(action) }.frame(width: 400, height: 50)
        """, size: size)
        let element = try XCTUnwrap(screen.hit(CGPoint(x: 200, y: 25)) { $0.kind == .segments }?.element)
        let control = try XCTUnwrap(screen.painter.glassControl(element))
        let third = CGPoint(x: screen.window(element).apply(control.origin).x + control.model.layout.pillFrames[2].midX, y: 25)
        for pick in 1...times {
            screen.down(third, button: 0, clicks: 1, modifiers: 0)
            time += 1
            draw(screen, size)
            screen.up(third, button: 0, clicks: 1, modifiers: 0)
            for pause in [0.01, 2] {
                time += pause
                draw(screen, size)
            }
            XCTAssertEqual(screen.runtime.value(of: "tab")?.asInt, expected, "pick \(pick)")
            XCTAssertEqual(control.model.selected, expected, "pick \(pick)")
            XCTAssertEqual(control.model.state(at: time).rect, control.model.layout.pillFrames[expected], "pick \(pick)")
        }
    }

    func testToggleLiftsALensWhileHeldAndDragSwitchesIt() throws {
        let screen = try screen("""
        state on = false
        Toggle(isOn: $on).frame(width: 44, height: 24).onTap { emit("tap", on) }
        """, size: CGSize(width: 44, height: 24))
        let size = CGSize(width: 44, height: 24)
        let toggle = try XCTUnwrap(screen.hit(CGPoint(x: 22, y: 12)) { $0.kind == .toggle }?.element)
        XCTAssertTrue(programs.isEmpty)
        screen.down(CGPoint(x: 10, y: 12), button: 0, clicks: 1, modifiers: 0)
        time = 0.3
        draw(screen, size)
        XCTAssertEqual(programs.count, 1)
        screen.move(CGPoint(x: 30, y: 12), held: true)
        screen.up(CGPoint(x: 30, y: 12), button: 0, clicks: 1, modifiers: 0)
        draw(screen, size)
        time = 5
        draw(screen, size)
        draw(screen, size)
        XCTAssertNil(screen.painter.wake)
        XCTAssertEqual(screen.painter.look(toggle).slide?.lens.isInstalled, false)
        var seen = ""
        screen.emitted = {
            seen = $1.map(\.text).joined()
            return true
        }
        screen.click(CGPoint(x: 30, y: 12))
        XCTAssertEqual(seen, "false")
    }

    func testTheLensOfASwitchSlidesAndEscapePutsItBackAtOnce() throws {
        let size = CGSize(width: 144, height: 84)
        let screen = try screen("state on = false\nHStack { Toggle(isOn: $on).frame(width: 44, height: 24) }.padding(h: 50, v: 30)", size: size)
        let toggle = try XCTUnwrap(screen.hit(CGPoint(x: 72, y: 42)) { $0.kind == .toggle }?.element)
        func place() throws -> Double { try XCTUnwrap(screen.painter.look(toggle).slide).place }
        func lens(at moment: Double) throws -> Double {
            time = moment
            draw(screen, size)
            return Double(bounds(try XCTUnwrap(programs.last)).midX)
        }
        screen.down(CGPoint(x: 60, y: 42), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try lens(at: 0.5), 65, accuracy: 1)
        screen.move(CGPoint(x: 80, y: 42), held: true)
        XCTAssertEqual(try lens(at: 0.5), 67, accuracy: 1)
        XCTAssertEqual(try lens(at: 0.6), try 67 + 14 * place(), accuracy: 1)
        XCTAssertEqual(try place(), 0.5, accuracy: 0.3)
        XCTAssertEqual(try lens(at: 2), 81, accuracy: 1)
        XCTAssertTrue(screen.takes("escape", modifiers: 0))
        draw(screen, size)
        XCTAssertEqual(screen.painter.look(toggle).slide?.lens.isInstalled, false)
        XCTAssertEqual(try place(), 0)
        XCTAssertNil(screen.painter.wake)
        screen.up(CGPoint(x: 80, y: 42), button: 0, clicks: 1, modifiers: 0)
        for key in ["tab", "space"] {
            if !screen.takes(key, modifiers: 0) { screen.key(key, modifiers: 0) }
        }
        draw(screen, size)
        XCTAssertEqual(try place(), 0)
        time = 2.1
        draw(screen, size)
        XCTAssertEqual(try place(), 0.5, accuracy: 0.3)
        XCTAssertEqual(screen.painter.look(toggle).slide?.lens.isInstalled, false)
    }

    func testTheLensOfASwitchIsMirroredFromRightToLeft() throws {
        let size = CGSize(width: 200, height: 84), source = "state on = false\nHStack { Toggle(isOn: $on).frame(width: 44, height: 24); Spacer() }.padding(h: 50, v: 30)"
        func lenses(rightToLeft: Bool) throws -> [CGRect] {
            (time, programs) = (0, [])
            let screen = try screen(source, size: size, rightToLeft: rightToLeft)
            func x(_ left: CGFloat) -> CGFloat { rightToLeft ? size.width - left : left }
            func lens(at moment: Double) throws -> CGRect {
                time = moment
                draw(screen, size)
                return bounds(try XCTUnwrap(programs.last))
            }
            screen.down(CGPoint(x: x(60), y: 42), button: 0, clicks: 1, modifiers: 0)
            let held = try lens(at: 0.5)
            screen.move(CGPoint(x: x(80), y: 42), held: true)
            return [held, try lens(at: 0.5), try lens(at: 2)]
        }
        let left = try lenses(rightToLeft: false), right = try lenses(rightToLeft: true)
        XCTAssertEqual(left[0].midX, 65, accuracy: 1)
        for (a, b) in zip(left, right) {
            XCTAssertEqual(b.midX, size.width - a.midX, accuracy: 1)
            XCTAssertEqual(b.midY, a.midY, accuracy: 0.01)
            XCTAssertEqual(b.size.width, a.size.width, accuracy: 1)
        }
    }

    func testTheThumbOfASwitchFadesInUnderItsLens() throws {
        defer { Desktop.draw = nil }
        let size = CGSize(width: 44, height: 24)
        let screen = try screen("Toggle(value: false).onChange { emit(\"on\", newValue) }", size: size)
        func shot(at moment: Double) throws -> Data {
            time = moment
            Desktop.draw = { _ in
                PressFades.areInstant = false
                screen.frame(size, scale: 1, time: moment)
            }
            return try pictureData(screen)
        }
        let rest = try shot(at: 0)
        screen.down(CGPoint(x: 10, y: 12), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 15, y: 12), held: true)
        _ = try shot(at: 1)
        let held = try shot(at: 2)
        XCTAssertNotEqual(held, rest)
        screen.up(CGPoint(x: 15, y: 12), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try shot(at: 2), held)
        let middle = try shot(at: 2.1)
        XCTAssertNotEqual(middle, held)
        XCTAssertNotEqual(middle, rest)
        XCTAssertEqual(try shot(at: 5), rest)
    }

    func testAHeldStepSliderMovesItsLensWithThePointer() throws {
        let size = CGSize(width: 400, height: 70)
        func lens() throws -> CGRect { bounds(try XCTUnwrap(programs.last)) }
        for rightToLeft in [false, true] {
            (time, programs) = (0, [])
            let screen = try screen("""
            state step = 0
            StepSlider(value: step, steps: ["1h", "1d", "1w", "Never"]).padding(h: 14, v: 12).fillWidth().onChange { step = newValue }
            """, size: size, rightToLeft: rightToLeft)
            screen.clock.uptime = { 0 }
            draw(screen, size)
            XCTAssertTrue(programs.isEmpty)
            screen.down(CGPoint(x: 220, y: 47), button: 0, clicks: 1, modifiers: 0)
            time = 0.5
            draw(screen, size)
            XCTAssertEqual(try lens().midX, 220, accuracy: 2)
            XCTAssertGreaterThanOrEqual(try lens().width, LoomStepSliderGeometry.liftedThumbSize.width)
            screen.move(CGPoint(x: 300, y: 47), held: true)
            draw(screen, size)
            XCTAssertEqual(try lens().midX, 300, accuracy: 2)
            screen.up(CGPoint(x: 300, y: 47), button: 0, clicks: 1, modifiers: 0)
            time = 5
            draw(screen, size)
            XCTAssertTrue(screen.painter.stepThumbs.isEmpty)
        }
    }

    func testAPressAroundADraggedGlassToggleEnds() throws {
        let size = CGSize(width: 44, height: 24)
        let screen = try screen("""
        state on = false
        VStack { Toggle(isOn: $on).frame(width: 44, height: 24).onChange { emit("on", newValue) } }.onPress { emit("press", pressed) }
        """, size: size)
        var events: [String] = []
        screen.hear { name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        screen.down(CGPoint(x: 10, y: 12), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 30, y: 12), held: true)
        screen.up(CGPoint(x: 30, y: 12), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, ["press true", "press false", "on true"])
    }

    func testGlassInAScrolledRowSlidesWithItAndStaysUnderTheAnchor() throws {
        for (container, group) in [("List", ""), ("List", ".glassGroup()"), ("VStack", ".glassGroup(spacing: 4)"), ("VStack", ".glassGroup()")] {
            for (anchor, row, offset, items, slides) in [("(anchor: .bottom)", 28, nil, Array(1...31), true), ("(anchor: .bottom)", 28, nil, Array(-200...30), false), ("", 8, 100, [91, 92] + Array(1...30), false)] as [(String, Int, CGFloat?, [Int], Bool)] where container == "List" || offset == nil {
                let screen = try screen("""
                meta structuralAnimation = 1
                state items = \(Array(1...30))
                ZStack(alignment: .topLeading) { ScrollView\(anchor) { \(container)(spacing: 0) { for item in items key item { ZStack(alignment: .topLeading) { if item == \(row) { ZStack {}.frame(width: 40, height: 16).glass(radius: 4) } }.frame(height: 20).fillWidth() } } }.fillWidth().frame(height: 100).margin(top: 100)\(group) }.frame(width: 400, height: 300)
                """)
                if let offset { screen.runtime.root.children[0].scrollOffset.y = offset }
                func place(_ now: Double) throws -> CGFloat {
                    (time, programs) = (now, [])
                    draw(screen)
                    XCTAssertEqual(programs.count, 1, "\(anchor)\(group)")
                    return bounds(try XCTUnwrap(programs.first)).minY
                }
                let y = try place(0.5), message = "\(container)\(anchor)\(group) \(items.count)"
                screen.runtime.set("items", .list(items.map { .int($0) }))
                XCTAssertEqual(try place(1), y, accuracy: 0.1, message)
                XCTAssertEqual(try place(1.5), slides ? y - 20 * LoomCurve(kind: .timing("easeOut"), duration: 1, delay: 0).progress(at: 0.5) : y, accuracy: 1, message)
                XCTAssertEqual(try place(2), slides ? y - 20 : y, accuracy: 0.1, message)
            }
        }
    }
}
