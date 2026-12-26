@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ScrollBarTests: ScreenTestCase {
    private static let rows = """
    VStack(spacing: 0) {
        for row in range(25) key row {
            Rect().frame(width: 200, height: 40).onTap { emit("tap", row) }.onHover { emit("hover", row, hovering) }.onPress { emit("press", row) }.onDrag { emit("drag", row) }
        }.onMove { emit("move", from, to) }
    }
    """

    private func list(_ modifiers: String = "") -> String { "ScrollView { \(Self.rows) }.fillWidth().fillHeight()\(modifiers)" }

    private func scroll(_ screen: Screen) throws -> Element {
        try XCTUnwrap(screen.hit(CGPoint(x: 100, y: 100)) { $0.kind == .scroll }?.element)
    }

    private func press(_ screen: Screen, _ x: Double, _ y: Double, modifiers: UInt32 = 0) { screen.down(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: modifiers) }
    private func drag(_ screen: Screen, _ x: Double, _ y: Double) { screen.move(CGPoint(x: x, y: y), held: true) }
    private func hover(_ screen: Screen, _ x: Double, _ y: Double) { screen.move(CGPoint(x: x, y: y), held: false) }
    private func release(_ screen: Screen, _ x: Double, _ y: Double) { screen.up(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }

    private func step(_ screen: Screen, _ seconds: Double = 1) {
        time += seconds
        screen.frame(size, scale: 1, time: time)
    }

    func testTheBarShowsWhileThePointerIsAtTheEdge() throws {
        let screen = try open(list()), scroll = try scroll(screen)
        hover(screen, 187, 100)
        XCTAssertNil(screen.bar.shown)
        XCTAssertEqual(events, ["hover 2 true"])
        hover(screen, 189, 100)
        step(screen, 10)
        XCTAssertTrue(screen.bar.shown === scroll)
        XCTAssertEqual(events, ["hover 2 true", "hover 2 false"])
        hover(screen, 100, 100)
        XCTAssertNil(screen.bar.shown)
        hover(screen, 195, 100)
        screen.exit()
        XCTAssertNil(screen.bar.shown)
    }

    func testTheKnobScrollsInProportionAlsoOutsideTheTrack() throws {
        let screen = try open(list()), scroll = try scroll(screen)
        XCTAssertEqual(ScrollBar.Track(scroll)?.knob, CGRect(x: 195, y: 0, width: 3, height: 40))
        press(screen, 195, 10)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        drag(screen, 195, 90)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
        step(screen)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
        drag(screen, 20, 50)
        XCTAssertEqual(scroll.scrollOffset.y, 200, accuracy: 0.01)
        screen.exit()
        drag(screen, 400, 900)
        XCTAssertEqual(scroll.scrollOffset.y, 800, accuracy: 0.01)
        XCTAssertTrue(screen.bar.shown === scroll)
        drag(screen, 100, 90)
        release(screen, 100, 90)
        XCTAssertNil(screen.bar.shown)
        XCTAssertEqual(events, ["hover 12 true"])
        drag(screen, 100, 160)
        step(screen)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
    }

    func testAClickOnTheTrackPagesTowardsThePointer() throws {
        let screen = try open(list()), scroll = try scroll(screen)
        for offset in [176, 352] {
            press(screen, 195, 190)
            drag(screen, 195, 100)
            release(screen, 195, 190)
            step(screen)
            XCTAssertEqual(scroll.scrollOffset.y, CGFloat(offset))
        }
        for offset in [176, 0, 0] {
            press(screen, 195, 1)
            release(screen, 195, 1)
            step(screen)
            XCTAssertEqual(scroll.scrollOffset.y, CGFloat(offset))
        }
        press(screen, 195, 100, modifiers: 4)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
        XCTAssertEqual(events, [])
    }

    func testAClickOnTheTrackGlidesOnePage() throws {
        let screen = try open(list()), scroll = try scroll(screen)
        press(screen, 195, 190)
        release(screen, 195, 190)
        var offsets: [CGFloat] = []
        for _ in 0..<12 {
            step(screen, 0.05)
            offsets.append(scroll.scrollOffset.y)
        }
        XCTAssertTrue(offsets.contains { $0 > 0 && $0 < 176 }, "\(offsets)")
        XCTAssertEqual(offsets.last, 176)
        press(screen, 195, 190)
        release(screen, 195, 190)
        step(screen, 0.05)
        press(screen, 195, 190)
        release(screen, 195, 190)
        for _ in 0..<12 { step(screen, 0.05) }
        XCTAssertEqual(scroll.scrollOffset.y, 528)
    }

    func testAHiddenBarLeavesTheWholeWidthToTheRows() throws {
        for source in [list(".scrollIndicators(false)"), "ScrollView { Rect().frame(width: 200, height: 40).onTap { emit(\"tap\", 0) } }.fillWidth().fillHeight()"] {
            let screen = try open(source)
            hover(screen, 195, 20)
            XCTAssertNil(screen.bar.shown)
            press(screen, 195, 20)
            release(screen, 195, 20)
            XCTAssertEqual(events.last, "tap 0")
        }
    }

    func testInsetsShortenTheTrack() throws {
        let screen = try open(list(".scrollerInsets(top: 60, bottom: 36)")), scroll = try scroll(screen)
        XCTAssertEqual(ScrollBar.Track(scroll)?.knob, CGRect(x: 195, y: 60, width: 3, height: 24))
        press(screen, 195, 20)
        release(screen, 195, 20)
        XCTAssertEqual(events.last, "tap 0")
        press(screen, 195, 72)
        drag(screen, 195, 112)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
    }

    func testTheBarStaysOnTheRightInARightToLeftScreen() throws {
        let screen = try open(list(), rightToLeft: true), scroll = try scroll(screen)
        press(screen, 5, 20)
        release(screen, 5, 20)
        XCTAssertEqual(events.last, "tap 0")
        press(screen, 195, 10)
        drag(screen, 195, 90)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
    }

    func testTheKnobStaysUnderThePointerWhileALazyListGrows() throws {
        let screen = try open("""
        ScrollView { List(spacing: 0) { for row in range(400) key row { Rect().frame(width: 200, height: row < 40 ? 20 : 20 + row % 7 * 15) } } }.fillWidth().fillHeight()
        """)
        let scroll = try scroll(screen), before = scroll.contentSize.height
        press(screen, 195, 8)
        let start = try XCTUnwrap(ScrollBar.Track(scroll)), grab = (8 - start.knob.minY) / start.knob.height
        for y in stride(from: 20.0, through: 180, by: 20) {
            drag(screen, 195, y)
            for _ in 0..<4 { step(screen, 0.02) }
            let knob = try XCTUnwrap(ScrollBar.Track(scroll)).knob
            XCTAssertEqual(knob.minY + knob.height * grab, CGFloat(y), accuracy: 0.5)
        }
        XCTAssertNotEqual(scroll.contentSize.height, before)
        drag(screen, 195, 300)
        for _ in 0..<4 { step(screen, 0.02) }
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset, accuracy: 0.5)
    }

    func testALostButtonOrAMissingViewEndsTheDrag() throws {
        let screen = try open("state shown = true\nif shown { \(list()) } else { Rect().fillWidth().fillHeight().onTap { emit(\"below\") } }")
        let scroll = try scroll(screen)
        press(screen, 195, 10)
        drag(screen, 195, 90)
        hover(screen, 100, 90)
        XCTAssertFalse(screen.bar.isPressed)
        drag(screen, 195, 160)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
        release(screen, 195, 160)
        press(screen, 195, 90)
        XCTAssertNotNil(screen.bar.held)
        screen.show(["shown": .bool(false)])
        step(screen)
        XCTAssertNil(screen.bar.held)
        drag(screen, 195, 20)
        release(screen, 195, 20)
        XCTAssertEqual(scroll.scrollOffset.y, 400, accuracy: 0.01)
        XCTAssertFalse(events.contains("below"))
        press(screen, 195, 20)
        release(screen, 195, 20)
        XCTAssertEqual(events.last, "below")
    }

    func testAScrollAfterAPauseShowsTheIndicator() throws {
        let screen = try open(list()), scroll = try scroll(screen)
        var now = 0.0
        screen.clock.uptime = { now }
        func frame() {
            screen.frame(size, scale: 1, time: now)
        }
        frame()
        XCTAssertEqual(screen.indicator(scroll), 0)
        let steps: [() -> Void] = [{ screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -20, precise: false) }, { screen.key("pagedown", modifiers: 0) }]
        for scrolls in steps {
            now += 5
            scrolls()
            frame()
            XCTAssertEqual(screen.indicator(scroll), 1)
            now += 1.15
            frame()
            XCTAssertEqual(screen.indicator(scroll), 0.5, accuracy: 0.001)
            now += 1
            frame()
            XCTAssertEqual(screen.indicator(scroll), 0)
        }
    }

    func testTheKnobShrinksWhileTheEdgeIsStretched() throws {
        let screen = try open(list()), scroll = try scroll(screen)
        screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: 40, precise: true)
        XCTAssertLessThan(scroll.scrollOffset.y, 0)
        let knob = try XCTUnwrap(ScrollBar.Track(scroll)).knob
        XCTAssertEqual(knob.height, 40 + scroll.scrollOffset.y, accuracy: 0.01)
        XCTAssertEqual(knob.minY, 0)
    }

    func testTheSkinShapesTheTrackAndKeepsDraggingOnIt() throws {
        hold(LoomScrollIndicator.style, .init(width: 8, radius: 2, inset: 4, day: nil, night: nil, top: 6, bottom: 7, hoverWidth: 10)) { LoomScrollIndicator.style = $0 }
        let screen = try open(list(".scrollerInsets(top: 10, bottom: 40).contentInsets(top: 30, bottom: 20)")), scroll = try scroll(screen)
        let track = try XCTUnwrap(ScrollBar.Track(scroll))
        XCTAssertEqual(track.top, 36)
        XCTAssertEqual(track.length, 117)
        XCTAssertEqual(track.knob.minY, 36)
        XCTAssertEqual(track.knob.minX, 188)
        XCTAssertEqual(track.knob.width, 8)
        XCTAssertEqual(track.rect(expanded: true).minX, 186)
        XCTAssertEqual(track.rect(expanded: true).width, 10)
        press(screen, 187, track.knob.midY)
        XCTAssertTrue(screen.bar.shown === scroll)
        drag(screen, 187, track.top + track.length / 2)
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset / 2, accuracy: 0.01)
        drag(screen, 187, track.top + track.length + 20)
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset, accuracy: 0.01)
        XCTAssertEqual(try XCTUnwrap(ScrollBar.Track(scroll)).knob.maxY, 153)
        release(screen, 187, 190)
        LoomScrollIndicator.style = nil
        let plain = try XCTUnwrap(ScrollBar.Track(scroll))
        XCTAssertEqual(plain.top, 10)
        XCTAssertEqual(plain.knob.minX, 195)
        XCTAssertEqual(plain.knob.width, 3)
        XCTAssertEqual(plain.knob.maxY, 160, accuracy: 0.000001)
        LoomScrollIndicator.style = .init(width: 14, radius: 2, inset: 4, day: nil, night: nil, hoverWidth: 5)
        let narrowHover = try XCTUnwrap(ScrollBar.Track(scroll))
        XCTAssertTrue(narrowHover.contains(CGPoint(x: 183, y: narrowHover.knob.midY)))
    }

    func testTheSkinSetsTheIndicatorClock() throws {
        hold(LoomScrollIndicator.style, .init(width: 8, radius: 2, inset: 4, day: nil, night: nil, hold: 0.4, fade: 0.6)) { LoomScrollIndicator.style = $0 }
        let screen = try open(list()), scroll = try scroll(screen)
        var now = 0.0
        screen.clock.uptime = { now }
        func frame(_ at: Double) {
            now = at
            screen.frame(size, scale: 1, time: now)
        }
        frame(10)
        screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -20, precise: false)
        frame(10)
        XCTAssertEqual(screen.indicator(scroll), 1)
        frame(10.3)
        XCTAssertEqual(screen.indicator(scroll), 1)
        frame(10.7)
        XCTAssertEqual(screen.indicator(scroll), 0.5, accuracy: 0.001)
        frame(11.1)
        XCTAssertEqual(screen.indicator(scroll), 0)
        hover(screen, 195, 100)
        frame(15)
        XCTAssertEqual(screen.indicator(scroll), 1)
    }

    private func indicatorPicture(_ theme: String, style: LoomScrollIndicator.Style?, expanded: Bool = false, age: Double = 0) throws -> TestPNG.Picture {
        let saved = LoomScrollIndicator.style
        defer { LoomScrollIndicator.style = saved }
        LoomScrollIndicator.style = style
        let stage = try PaintStage(list(), size, theme: theme)
        let root = stage.session.layout(in: size)
        var found: Element? = root.kind == .scroll ? root : nil
        root.forEachDescendant { if $0.kind == .scroll { found = $0 } }
        let scroll = try XCTUnwrap(found)
        if expanded { _ = stage.painter.bar.show(scroll) } else { stage.painter.scrolled = (scroll, 0) }
        return try XCTUnwrap(TestPNG.decode(try stage.shot(age)))
    }

    func testTheSkinPaintsDayAndNightColorsAndTheCornerRadius() throws {
        let day = LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)
        let night = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
        func style(_ radius: CGFloat) -> LoomScrollIndicator.Style {
            .init(width: 8, radius: radius, inset: 4, day: day, night: night, top: 6, hoverWidth: 10)
        }
        let square = try indicatorPicture("Day", style: style(0))
        let round = try indicatorPicture("Day", style: style(4))
        let dark = try indicatorPicture("Night", style: style(2))
        XCTAssertTrue(square.rgb(192, 16) == (255, 0, 0))
        XCTAssertTrue(round.rgb(192, 16) == (255, 0, 0))
        XCTAssertTrue(dark.rgb(192, 16) == (0, 0, 255))
        XCTAssertTrue(square.rgb(188, 6) == (255, 0, 0))
        XCTAssertFalse(round.rgb(188, 6) == (255, 0, 0))
        let wide = try indicatorPicture("Day", style: style(2), expanded: true)
        XCTAssertTrue(wide.rgb(186, 16) == (255, 0, 0))
        XCTAssertFalse(round.rgb(186, 16) == (255, 0, 0))
    }

    func testTheSkinUsesThePaletteForMissingColorsAndCombinesAlphaWithFade() throws {
        var style = LoomScrollIndicator.Style(width: 8, radius: 2, inset: 4, day: nil, night: nil, hold: 1, fade: 1)
        for theme in ["Day", "Night"] {
            let palette = try Palette(file: nil, name: theme)
            let text = palette.ink(.token("text"), "text").faded(0.35)
            let previousInk = LoomColor.loomSRGB(red: text.r, green: text.g, blue: text.b, alpha: text.a)
            let previous = LoomScrollIndicator.Style(width: LoomScroller.width, radius: LoomScroller.width / 2, inset: LoomScroller.inset, day: previousInk, night: previousInk)
            XCTAssertEqual(try indicatorPicture(theme, style: nil).rgba, try indicatorPicture(theme, style: previous).rgba)
            style.day = nil
            style.night = nil
            let fallback = try indicatorPicture(theme, style: style)
            let ink = palette.ink(.token("secondary"), "secondary").opaque(0.6)
            let color = LoomColor.loomSRGB(red: ink.r, green: ink.g, blue: ink.b, alpha: ink.a)
            if theme == "Day" { style.day = color } else { style.night = color }
            XCTAssertEqual(try indicatorPicture(theme, style: style).rgba, fallback.rgba)
        }
        style.day = .loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)
        let full = try indicatorPicture("Day", style: style)
        let fading = try indicatorPicture("Day", style: style, age: 1.5)
        style.day = .loomSRGB(red: 1, green: 0, blue: 0, alpha: 0.5)
        let translucent = try indicatorPicture("Day", style: style)
        XCTAssertEqual(fading.rgba, translucent.rgba)
        XCTAssertFalse(full.rgb(192, 16) == translucent.rgb(192, 16))
    }

    func testAViewAboveTheBarKeepsThePress() throws {
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            \(list())
            VStack(spacing: 0) { Rect().frame(width: 200, height: 40).onTap { emit("above") }; Spacer() }.fillWidth().fillHeight()
        }
        """)
        let scroll = try scroll(screen)
        press(screen, 195, 12)
        release(screen, 195, 12)
        XCTAssertEqual(events.last, "above")
        press(screen, 195, 150)
        XCTAssertEqual(scroll.scrollOffset.y, 176)
    }

    func testAPressElsewhereKeepsThePointerOverTheBar() throws {
        prepareDesktopText()
        let screen = try open("ScrollView { Text(\"\(String(repeating: "word ", count: 400))\").selectable() }.fillWidth().fillHeight()")
        let scroll = try scroll(screen)
        press(screen, 20, 10)
        drag(screen, 195, 60)
        XCTAssertNil(screen.bar.shown)
        XCTAssertNotNil(screen.selectedText)
        release(screen, 195, 60)
        let selected = screen.selectedText
        press(screen, 195, 12)
        drag(screen, 100, 60)
        release(screen, 100, 60)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 0)
        XCTAssertEqual(screen.selectedText, selected)
    }

    func testTheBarOfAnEmbeddedScreenAndTheOneAroundIt() throws {
        let window = try open("HStack(spacing: 0) { Media(\"screen:child\").frame(width: 100, height: 200); ScrollView { Media(\"screen:other\").frame(width: 100, height: 1000) }.frame(width: 100, height: 200) }")
        let child = try open("ScrollView { Rect().frame(width: 100, height: 1000).onTap { emit(\"tap\") } }.fillWidth().fillHeight()")
        let other = try open("Rect().fillWidth().fillHeight().onTap { emit(\"other\") }")
        window.embedded = { $0 == "screen:child" ? child : $0 == "screen:other" ? other : nil }
        step(window)
        press(window, 95, 10)
        drag(window, 150, 90)
        XCTAssertNotNil(child.bar.held)
        hover(window, 150, 90)
        XCTAssertNil(child.bar.held)
        press(window, 195, 10)
        drag(window, 50, 90)
        release(window, 50, 90)
        let outer = try XCTUnwrap(window.hit(CGPoint(x: 150, y: 100)) { $0.kind == .scroll }?.element)
        XCTAssertEqual(outer.scrollOffset.y, 400, accuracy: 0.01)
        XCTAssertEqual(events, [])
    }

    func testTheBarOfAnEmbeddedScreenKeepsTheFocusAroundIt() throws {
        let window = try open("""
        state note = ""
        VStack(spacing: 0) {
            TextField("Note", text: $note).frame(width: 200, height: 40).onFocus { emit("focus", focused) }
            Media("screen:child").frame(width: 200, height: 160)
        }
        """)
        let child = try open(list())
        window.embedded = { $0 == "screen:child" ? child : nil }
        step(window)
        press(window, 100, 20)
        release(window, 100, 20)
        press(window, 195, 60)
        drag(window, 195, 120)
        XCTAssertNotNil(child.bar.held)
        release(window, 195, 120)
        XCTAssertEqual(events, ["focus true"])
    }

    func testFilesDroppedOnTheBarReachTheScreenBelow() throws {
        let window = try open("ScrollView { Media(\"screen:child\").frame(width: 200, height: 1000) }.fillWidth().fillHeight()")
        let child = try open("Rect().fillWidth().fillHeight().onDrop { emit(\"drop\", files.count) }")
        window.embedded = { $0 == "screen:child" ? child : nil }
        step(window)
        window.files = ["/tmp/a.png"]
        XCTAssertTrue(window.dropFiles(at: CGPoint(x: 195, y: 100)))
        XCTAssertEqual(events, ["drop 1"])
    }

    func testProbeTheBarWidensOverTime() throws {
        let stage = try PaintStage(list(), size)
        stage.frame(0)
        let root = stage.session.runtime.root!
        var found: Element? = root.kind == .scroll ? root : nil
        root.forEachDescendant { if $0.kind == .scroll { found = $0 } }
        _ = stage.painter.bar.show(try XCTUnwrap(found))
        let early = try XCTUnwrap(TestPNG.decode(try stage.shot(0.01))), late = try XCTUnwrap(TestPNG.decode(try stage.shot(1)))
        XCTAssertFalse(early.rgb(191, 20) == late.rgb(191, 20), "\(early.rgb(191, 20)) \(late.rgb(191, 20)) \(late.rgb(100, 20))")
    }

    func testProbeTheBarHasTheColorOfTheMac() throws {
        for theme in ["Day", "Night"] {
            let ink = try Palette(file: nil, name: theme).ink(.token("secondary"), "secondary").opaque(0.6)
            let color = LoomColor.loomSRGB(red: ink.r, green: ink.g, blue: ink.b, alpha: ink.a)
            let mac = try indicatorPicture(theme, style: .init(width: LoomScroller.width, radius: LoomScroller.width / 2, inset: LoomScroller.inset, day: color, night: color))
            let plain = try indicatorPicture(theme, style: nil)
            XCTAssertTrue(plain.rgb(196, 20) == mac.rgb(196, 20), "\(theme) here \(plain.rgb(196, 20)) mac \(mac.rgb(196, 20))")
        }
    }

    func testProbeTheKnobOfAnotherListFadesToo() throws {
        let screen = try open("HStack(spacing: 0) { ScrollView { Rect().frame(width: 100, height: 900) }.id(\"a\").frame(width: 100, height: 200); ScrollView { Rect().frame(width: 100, height: 900) }.id(\"b\").frame(width: 100, height: 200) }")
        for x in [50.0, 150] { screen.scroll(CGPoint(x: x, y: 100), dx: 0, dy: -20, precise: false) }
        screen.frame(size, scale: 1, time: 0.1)
        for id in ["a", "b"] { XCTAssertGreaterThan(screen.indicator(try element(screen, id)), 0, id) }
    }

    func testProbeTheKnobSitsOnWholePixels() throws {
        func picture(_ offset: CGFloat) throws -> [UInt8] {
            let stage = try PaintStage("ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight()", size)
            stage.frame(0)
            let root = stage.session.runtime.root!
            var found: Element? = root.kind == .scroll ? root : nil
            root.forEachDescendant { if $0.kind == .scroll { found = $0 } }
            let scroll = try XCTUnwrap(found)
            scroll.scrollOffset.y = offset
            stage.painter.scrolled = (scroll, 0)
            return Array(try XCTUnwrap(TestPNG.decode(try stage.shot(0))).rgba)
        }
        XCTAssertTrue(try picture(33) == picture(35))
        XCTAssertFalse(try picture(35) == picture(60))
    }

    func testProbePageKeysMoveTheFirstListAndOnlyWithoutAFocusedControl() throws {
        let lists = "HStack(spacing: 0) { ScrollView { Rect().frame(width: 100, height: 900).onTap { emit(\"tap\") } }.id(\"a\").frame(width: 100, height: 200); ScrollView { Rect().frame(width: 100, height: 900) }.id(\"b\").frame(width: 100, height: 200) }"
        func offsets(_ prepare: (Screen) -> Void, _ key: String) throws -> [CGFloat] {
            let screen = try open(lists)
            prepare(screen)
            screen.key(key, modifiers: 0)
            for _ in 0..<4 { step(screen) }
            return [try element(screen, "a").scrollOffset.y, try element(screen, "b").scrollOffset.y]
        }
        XCTAssertEqual(try offsets({ self.hover($0, 150, 100) }, "pagedown"), [176, 0], "pointer over the second")
        XCTAssertEqual(try offsets({ $0.key("tab", modifiers: 0) }, "pagedown"), [0, 0], "with a focused control")
        XCTAssertEqual(try offsets({ _ in }, "down"), [0, 0], "arrow")
    }
}
