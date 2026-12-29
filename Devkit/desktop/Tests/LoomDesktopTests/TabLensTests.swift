@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
@testable import LoomCore
import XCTest

extension RustHostedPage {
    func tabLens(at time: Double) -> ThumbLens.Look? {
        guard var lens = observe([.string("tabLens"), .double(time)]), let frame = lens.rect(), let size = lens.size(),
              let optics = lens.double(), let lift = lens.double(), let moves = lens.byte() else { return nil }
        return (frame, size, optics, lift, moves == 1)
    }

    var hasLens: Bool { observe([.string("tabLens"), .double(0)])?.isAtEnd == false }

    func pickedLook(at time: Double) -> (frame: CGRect, optics: Double, lift: Double, showsLens: Bool)? {
        var values = [Double](repeating: 0, count: 7)
        guard let handle, loom_tab_pickup_copy(handle, time, &values, values.count) else { return nil }
        return (CGRect(x: values[0], y: values[1], width: values[2], height: values[3]), values[4], values[5], values[6] != 0)
    }
}

final class TabLensTests: XCTestCase {
    private let size = CGSize(width: 440, height: 100)
    private var time = 0.0

    private static let bar = """
    meta tabGroup = "tabs"
    meta tabGroupState = "group"
    state tabs = ["a", "b", "c", "d"]
    state group = ["selected": 1, "reorder": false, "hidden": false]
    state log = ""
    on tabSelect(index, dragged) {
        log = log + "s" + str(index) + (dragged ? "d" : "") + ";"
        group = [...group, "selected": index]
    }
    on tabRepeat(index) { log = log + "r" + str(index) + ";" }
    on tabReorder(from, to) { log = log + "m" + str(from) + str(to) + ";" }
    ZStack(alignment: .topLeading) {
        Rect().fill("#ffffff").frame(width: 440, height: 100)
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                for i in range(count(tabs)) key tabs[i] {
                    ZStack(alignment: .topLeading) {
                        ZStack { Rect().fill("#00c000").frame(width: 24, height: 24) }.frame(width: 24, height: 24).margin(leading: 37, top: 8).id("tabs.icon." + tabs[i])
                    }.frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).id("tabs.item." + tabs[i])
                }
            }.id("tabs.items").frame(width: 400, height: 48)
        }.id("tabs").frame(width: 400, height: 48).glass(radius: 24).margin(leading: 20, top: 26)
    }.fillWidth().fillHeight()
    """
    private static let plain = bar.replacingOccurrences(of: ".glass(radius: 24)", with: "")
    private static let inks = "meta tabGroupInk = \"text\"\nmeta tabGroupSelectedInk = \"accent\"\n"
    private static let elastic = "meta tabGroupElasticSelection = true\n"
    private static let elasticBar = inks + elastic + bar
    private static let rowless = elasticBar.replacingOccurrences(of: ".id(\"tabs.items\")", with: "")
    private static let fading = elasticBar.replacingOccurrences(of: ".id(\"tabs.item.\" + tabs[i])", with: ".id(\"tabs.item.\" + tabs[i]).transition(\"|fade/500/linear\")")
    static let leaving = fading.replacingOccurrences(of: "\"selected\": index]", with: "\"selected\": index]\n        tabs = [\"b\", \"c\", \"d\"]")
    private static let three = fading.replacingOccurrences(of: ", \"d\"]", with: "]")
    private static let leavingLast = three.replacingOccurrences(of: "\"selected\": index]", with: "\"selected\": 1]\n        tabs = [\"a\", \"b\"]")
    private static let pickedLast = three.replacingOccurrences(of: "\"reorder\": false", with: "\"reorder\": true")
        .replacingOccurrences(of: "str(to) + \";\" }", with: "str(to) + \";\"\n        tabs = [\"a\", \"c\"] }")
    static let departures = [leaving, leavingLast, pickedLast]
    static let comparisonBars = [bar, elasticBar, rowless, fading] + departures

    override func setUpWithError() throws {
        prepareDesktopText()
        keepGlass()
        GlassClock.override = nil
        hold(TabGroup.lensEnabled, { true }) { TabGroup.lensEnabled = $0 }
        (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency) = (.gpui, { true }, false)
    }

    private func group(_ selected: Int, reorder: Bool = false, hidden: Bool = false) -> Value { .record(["selected": .int(selected), "reorder": .bool(reorder), "hidden": .bool(hidden)]) }

    private func open(_ source: String = bar, _ state: Value? = nil, rightToLeft: Bool = false) throws -> Screen {
        GlassClock.override = { [unowned self] in time }
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: state.map { ["group": $0] } ?? [:], rightToLeft: rightToLeft)
        screen.clock.uptime = { 0 }
        screen.frame(size, scale: 2, time: time)
        return screen
    }

    private func look(_ screen: Screen) throws -> ThumbLens.Look {
        try XCTUnwrap(screen.hostedPage?.tabLens(at: time))
    }

    @discardableResult private func play(_ screen: Screen, _ seconds: Double, _ check: (ThumbLens.Look) -> Void = { _ in }) throws -> ThumbLens.Look {
        let start = time
        for step in 1 ... max(1, Int((seconds * 60).rounded())) {
            time = start + Double(step) / 60
            screen.frame(size, scale: 2, time: time)
            try check(look(screen))
        }
        return try look(screen)
    }

    private func item(_ index: Int, _ shift: Int = 0) -> CGPoint { CGPoint(x: 20 + 4 + 98 * index + 49 + shift, y: 50) }
    private func frame(_ screen: Screen, after pause: Double) { time += pause; screen.frame(size, scale: 2, time: time) }
    private func press(_ screen: Screen, _ p: CGPoint) { screen.down(p, button: 0, clicks: 1, modifiers: 0) }
    private func drag(_ screen: Screen, _ p: CGPoint) { screen.move(p, held: true) }
    private func release(_ screen: Screen, _ p: CGPoint) { screen.up(p, button: 0, clicks: 1, modifiers: 0) }
    private func log(_ screen: Screen) -> String { screen.runtime.value(of: "log")?.asString ?? "" }

    private func assertRests(_ screen: Screen, on index: Int, line: UInt = #line) throws {
        let look = try look(screen)
        XCTAssertEqual(look.frame, slot(index), line: line)
        XCTAssertLessThanOrEqual(look.optics, 0.001, line: line)
        XCTAssertFalse(look.moves, line: line)
        XCTAssertEqual(screen.hostedPage?.isMoving, false, "a bar at rest asks for no frames", line: line)
    }

    func testTheLensNeedsTheWishOfTheAppAndGlassThatWorks() throws {
        let cases: [(name: String, wish: Bool, wanted: GlassBackend, supported: Bool, reduced: Bool)] = [
            ("all agree", true, .gpui, true, false), ("the app does not want it", false, .gpui, true, false), ("the person switched glass off", true, .flat, true, false),
            ("the renderer has no glass", true, .gpui, false, false), ("the system reduces transparency", true, .gpui, true, true),
        ]
        for (name, wish, wanted, supported, reduced) in cases {
            TabGroup.lensEnabled = { wish }
            (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency) = (wanted, { supported }, reduced)
            let screen = try open()
            press(screen, item(1))
            XCTAssertEqual(screen.hostedPage?.hasLens, name == "all agree", name)
            XCTAssertEqual(screen.hostedPage?.tabLens(at: 0) != nil, name == "all agree", name)
        }
    }

    func testAPressLiftsTheLensAndAReleaseDropsItWhereItLands() throws {
        let screen = try open()
        try assertRests(screen, on: 1)
        press(screen, item(1))
        let early = try play(screen, 0.05)
        XCTAssertEqual(screen.hostedPage?.isMoving, true)
        XCTAssertGreaterThan(early.lift, 0)
        XCTAssertLessThan(early.lift, 1)
        XCTAssertGreaterThan(early.frame.width, slot(1).width)
        let lifted = try play(screen, 3)
        XCTAssertEqual(lifted.frame, slot(1).insetBy(dx: -8, dy: -8))
        XCTAssertEqual([lifted.optics, lifted.lift], [1, 1])
        XCTAssertEqual(screen.hostedPage?.isMoving, false, "a held lens that stands still asks for no frames")
        release(screen, item(1))
        let landing = try play(screen, 0.1)
        XCTAssertGreaterThan(landing.optics, landing.lift, "the glass stays longer than the size")
        try play(screen, 3)
        try assertRests(screen, on: 1)
        XCTAssertEqual(log(screen), "r1;")
    }

    func testOnlyALensOverARowWaitsBeforeItDrops() throws {
        for (source, waits) in [(Self.bar, true), (Self.bar.replacingOccurrences(of: ".id(\"tabs.items\")", with: ""), false)] {
            time = 0
            let screen = try open(source)
            press(screen, item(1))
            try play(screen, 0.05)
            release(screen, item(1))
            XCTAssertEqual(try play(screen, 0.15).lift > 0.2, waits)
        }
    }

    func testTheLensFollowsTheDragAndLandsOnTheNearestTab() throws {
        let screen = try open()
        press(screen, item(0))
        try play(screen, 1)
        drag(screen, item(0, 60))
        try play(screen, 3)
        XCTAssertEqual(try look(screen).frame, slot(0).offsetBy(dx: 60, dy: 0).insetBy(dx: -8, dy: -8))
        drag(screen, item(3, 90))
        try play(screen, 3)
        XCTAssertEqual(try look(screen).frame, slot(3).insetBy(dx: -8, dy: -8), "the lens ends with the bar")
        drag(screen, item(2, -20))
        release(screen, item(2, -20))
        XCTAssertEqual(log(screen), "s2d;")
        try play(screen, 3)
        try assertRests(screen, on: 2)
    }

    func testALensOnItsWayToAPressedTabIsSquashed() throws {
        let screen = try open()
        press(screen, item(3))
        var flattest = 1.0
        try play(screen, 3) { flattest = min(flattest, Double($0.frame.height / $0.size.height)) }
        XCTAssertLessThan(flattest, 0.97)
        XCTAssertEqual(try look(screen).frame, slot(3).insetBy(dx: -8, dy: -8))
    }

    func testATabChosenByTheAppIsReachedWithoutALift() throws {
        let screen = try open()
        screen.runtime.set("group", group(3))
        var seen: [CGFloat] = []
        try play(screen, 3) {
            XCTAssertEqual([$0.optics, $0.lift], [0, 0])
            seen.append($0.frame.minX)
        }
        XCTAssertTrue(seen.contains { $0 > slot(1).minX + 20 && $0 < slot(3).minX - 20 })
        try assertRests(screen, on: 3)
        try assertRests(open(rightToLeft: true), on: 2)
    }

    func testReducedMotionMovesTheLensAtOnceAndNeverLiftsIt() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open(Self.elastic + Self.bar)
        press(screen, item(2))
        try play(screen, 0.02)
        try assertRests(screen, on: 2)
        XCTAssertTrue(screen.painter.externalGlassPresses.isEmpty)
        release(screen, item(2))
        screen.runtime.set("group", group(0))
        try play(screen, 0.02)
        try assertRests(screen, on: 0)
    }

    func testAPickedTabCarriesALensOfItsOwn() throws {
        let screen = try open(Self.bar, group(1, reorder: true)), tabs = try XCTUnwrap(screen.hostedPage)
        press(screen, item(0))
        try play(screen, 1)
        XCTAssertNil(tabs.pickedLook(at: time))
        drag(screen, item(1, 30))
        try play(screen, 1)
        var picked = try XCTUnwrap(tabs.pickedLook(at: time))
        XCTAssertEqual(picked.frame, slot(1).offsetBy(dx: 30, dy: 0).insetBy(dx: -8, dy: -8))
        XCTAssertEqual([picked.optics, picked.lift], [1, 1])
        XCTAssertFalse(picked.showsLens)
        XCTAssertEqual(try XCTUnwrap(tabs.tabMarker()).pill, 0, "the lens of the selected tab waits until the picked one has landed")
        XCTAssertNil(screen.painter.wake)
        release(screen, item(1, 30))
        XCTAssertEqual(log(screen), "m01;")
        try play(screen, 0.05)
        picked = try XCTUnwrap(tabs.pickedLook(at: time))
        XCTAssertLessThan(picked.lift, 1)
        XCTAssertLessThan(picked.frame.width, 98 + 16)
        try play(screen, 3)
        XCTAssertNil(tabs.pickedLook(at: time))
        XCTAssertEqual(try XCTUnwrap(tabs.tabMarker()).pill, 1)
        try assertRests(screen, on: 1)
    }

    func testAnotherAnswerOfTheAppEndsThePressAndChangesTheMarker() throws {
        for wish in [true, false] {
            TabGroup.lensEnabled = { wish }
            let screen = try open(Self.elastic + Self.bar), tabs = try XCTUnwrap(screen.hostedPage)
            press(screen, item(2))
            frame(screen, after: 0.5)
            XCTAssertTrue(tabs.hasTab)
            TabGroup.lensEnabled = { !wish }
            frame(screen, after: 0.5)
            XCTAssertEqual(tabs.observe([.string("tabLens"), .double(time)])?.isAtEnd, wish)
            XCTAssertFalse(tabs.hasTab)
            let marker = try XCTUnwrap(tabs.tabMarker())
            XCTAssertEqual(marker.frame, slot(1))
            XCTAssertEqual(marker.plates.map(\.opacity), [0, 0])
            XCTAssertEqual(tabs.observe([.string("tabPose"), .string("tabs.item.c")])?.isAtEnd, true)
            var stretch = try XCTUnwrap(tabs.observe([.string("tabStretch")]))
            XCTAssertEqual((0..<4).map { _ in stretch.double() }, [1, 1, 0, 0])
            release(screen, item(2))
            XCTAssertEqual(log(screen), "")
            TabGroup.lensEnabled = { wish }
            press(screen, item(2))
            XCTAssertEqual(tabs.observe([.string("tabLens"), .double(time)])?.isAtEnd, !wish, "a press asks again")
        }
    }

    private func interaction(_ screen: Screen) throws -> (target: LoomGlassStretch?, glow: Bool?, picked: Bool) {
        var reply = try XCTUnwrap(screen.hostedPage?.observe([.string("tabInteraction")]))
        let flags = try XCTUnwrap(reply.byte()), glow = flags & 3
        let target = reply.isAtEnd ? nil : try LoomGlassStretch(scaleX: XCTUnwrap(reply.double()), scaleY: XCTUnwrap(reply.double()), tx: XCTUnwrap(reply.double()), ty: XCTUnwrap(reply.double()))
        return (target, glow == 0 ? nil : glow == 2, flags & 4 != 0)
    }

    func testAnElasticBarStretchesWithTheFingerAndSpringsBack() throws {
        for hasLens in [true, false] {
            TabGroup.lensEnabled = { hasLens }
            let screen = try open(Self.elastic + Self.bar), _ = try XCTUnwrap(screen.element(withId: "tabs"))
            func pulled(_ shift: Double) -> LoomGlassStretch {
                let start = CGPoint(x: 4 + 49, y: 24), point = CGPoint(x: 4 + 49 + shift, y: 24), bar = CGSize(width: 400, height: 48)
                return hasLens ? LoomGlassTouchPlan.barStretch(size: bar, start: start, point: point) : LoomGlassTouchPlan.stretch(size: bar, tracking: true, delta: CGPoint(x: shift, y: 0))
            }
            press(screen, item(0))
            XCTAssertEqual(try interaction(screen).target, pulled(0))
            frame(screen, after: 0.2)
            XCTAssertNotNil(screen.hostedPage?.nextWake)
            drag(screen, item(0, -40))
            XCTAssertEqual(try interaction(screen).target, pulled(hasLens ? 0 : -40), "a glass bar first lifts, then follows")
            frame(screen, after: 0.6)
            drag(screen, item(0, -41))
            XCTAssertEqual(try interaction(screen).target, pulled(-41))
            XCTAssertEqual(try interaction(screen).glow, hasLens ? true : nil)
            release(screen, item(0, -41))
            XCTAssertEqual(try interaction(screen).target, .identity)
            frame(screen, after: 3); frame(screen, after: 0)
            XCTAssertNil(try interaction(screen).target)
            XCTAssertNil(try interaction(screen).glow)
            XCTAssertNil(screen.hostedPage?.nextWake)
        }
        let still = try open(); press(still, item(0))
        XCTAssertNil(try interaction(still).target, "only a bar that asks for it stretches")
    }

    func testTheBarUsesTheSpringsOfItsLens() throws {
        for hasLens in [true, false] {
            TabGroup.lensEnabled = { hasLens }
            let screen = try open(Self.elastic + Self.bar), _ = try XCTUnwrap(screen.element(withId: "tabs")), tabs = try XCTUnwrap(screen.hostedPage)
            func timing() throws -> LoomCurve? {
                var r = try XCTUnwrap(tabs.observe([.string("tabSpring")]))
                guard !r.isAtEnd else { return nil }
                return try LoomCurve(kind: .spring(mass: XCTUnwrap(r.double()), stiffness: XCTUnwrap(r.double()), damping: XCTUnwrap(r.double()), springDuration: XCTUnwrap(r.double())), duration: XCTUnwrap(r.double()), delay: XCTUnwrap(r.double()))
            }
            press(screen, item(0))
            XCTAssertEqual(try timing(), (hasLens ? LoomGlassPressSpringParameters.barLiftOn : .liftOn).curve)
            frame(screen, after: 0.6)
            drag(screen, item(0, -40))
            XCTAssertEqual(try timing(), hasLens ? LoomGlassPressSpringParameters.barLiftOn.curve : nil)
            release(screen, item(0, -40))
            XCTAssertEqual(try timing(), (hasLens ? LoomGlassPressSpringParameters.barLiftOff : .liftOff).curve)
        }
    }

    func testASecondPressLiftsTheBarFromWhereItIs() throws {
        let screen = try open(Self.elastic + Self.bar), tabs = try XCTUnwrap(screen.hostedPage)
        func scale() throws -> Double { var read = tabs.observe([.string("tabStretch")]); return try XCTUnwrap(read?.double()) }
        press(screen, item(0))
        try play(screen, 0.3)
        release(screen, item(0))
        try play(screen, 0.05)
        let shown = try scale()
        XCTAssertGreaterThan(shown, 1.01)
        press(screen, item(2))
        screen.frame(size, scale: 2, time: time)
        XCTAssertEqual(try scale(), shown, accuracy: 1e-9)
    }

    func testAnElasticBarStretchesWithoutGlassToo() throws {
        for hasLens in [true, false] {
            TabGroup.lensEnabled = { hasLens }
            let screen = try open(Self.elastic + Self.plain), _ = try XCTUnwrap(screen.element(withId: "tabs"))
            press(screen, item(0)); frame(screen, after: 1)
            var stretch = screen.hostedPage?.observe([.string("tabStretch")])
            XCTAssertGreaterThan(try XCTUnwrap(stretch?.double()), 1)
        }
    }

    func testAnElasticBarLetsGoWhenATabIsPicked() throws {
        let screen = try open(Self.elastic + Self.bar, group(1, reorder: true)), _ = try XCTUnwrap(screen.element(withId: "tabs"))
        press(screen, item(0)); try play(screen, 1)
        XCTAssertNotNil(try interaction(screen).target)
        drag(screen, item(1)); try play(screen, 3)
        XCTAssertEqual(try interaction(screen).picked, true)
        XCTAssertNil(try interaction(screen).target)
        XCTAssertNil(try interaction(screen).glow)
    }

    func testAPressThatTurnsTheLensOnLiftsItToo() throws {
        TabGroup.lensEnabled = { false }
        let screen = try open()
        TabGroup.lensEnabled = { true }
        press(screen, item(1))
        let early = try play(screen, 0.05)
        XCTAssertGreaterThan(early.lift, 0)
        XCTAssertLessThan(early.lift, 1)
        let lifted = try play(screen, 3)
        XCTAssertEqual([lifted.optics, lifted.lift], [1, 1])
    }

    func testTheLensLeansOutOfAnElasticBar() throws {
        let screen = try open(Self.elastic + Self.bar)
        press(screen, item(3))
        try play(screen, 1)
        drag(screen, item(3, 200))
        let look = try play(screen, 3)
        XCTAssertGreaterThan(look.frame.minX, slot(3).minX - 8)
        XCTAssertLessThan(look.frame.minX, slot(3).minX)
        release(screen, item(3, 200))
        try play(screen, 3)
        try assertRests(screen, on: 3)
    }

    func testABarThatIsHiddenOrGoneLetsTheIconsOfItsTabsGo() throws {
        let source = Self.inks + Self.bar.replacingOccurrences(of: "state log = \"\"", with: "state log = \"\"\nstate gone = false").replacingOccurrences(of: ".id(\"tabs\")", with: ".id(gone ? \"\" : \"tabs\")")
        for (name, value) in [("group", group(1, hidden: true)), ("gone", .bool(true))] {
            let screen = try open(source)
            weak var icon: Element?
            icon = screen.element(withId: "tabs.icon.a")
            XCTAssertNotNil(icon, name)
            screen.runtime.set(name, value)
            screen.runtime.set("tabs", .list([]))
            frame(screen, after: 1)
            XCTAssertNil(icon, name)
        }
    }

    func testTabsMayOverlap() throws {
        let layout = LoomTabGroupLayout(size: CGSize(width: 400, height: 48), count: 4, scale: 2, overlap: 10)
        XCTAssertNotEqual(layout.itemFrames[2], slot(2))
        for wish in [true, false] {
            TabGroup.lensEnabled = { wish }
            let screen = try open("meta tabGroupOverlap = 10\n" + Self.bar, group(2))
            XCTAssertEqual(screen.hostedPage?.tabMarker()?.frame, layout.itemFrames[2])
            XCTAssertEqual(screen.hostedPage?.tabLens(at: 0)?.frame, wish ? layout.itemFrames[2] : nil)
        }
    }

    private func shot(_ source: String, dark: Bool = false, _ steps: [Options.Step] = []) throws -> TestPNG.Picture {
        try XCTSkipUnless(loom_glass_supported())
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        if dark { screen.wear(try Palette(file: nil, name: "Night")) }
        return try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--scale", "2"], steps: steps)))
    }

    private func settled(_ step: Options.Step) -> [Options.Step] { [step] + (0 ..< 180).map { _ in .wait(1.0 / 60) } }
    private func pressing(_ index: Int) -> [Options.Step] { settled(.mouse(1, item(index).x, 50)) }
    private func width(_ picture: TestPNG.Picture, around x: Double, _ belongs: ((r: Int, g: Int, b: Int)) -> Bool) -> Int {
        (Int(x * 2) - 60 ..< Int(x * 2) + 60).filter { belongs(picture.rgb($0, 100)) }.count
    }
    private func isGreen(_ p: (r: Int, g: Int, b: Int)) -> Bool { p.g > 150 && p.r < 90 && p.b < 90 }
    private func height(_ picture: TestPNG.Picture, at x: Double, _ belongs: ((r: Int, g: Int, b: Int)) -> Bool) -> Int {
        (0 ..< 200).filter { belongs(picture.rgb(Int(x * 2), $0)) }.count
    }

    func testWithoutTheLensTheBarLooksAsWithoutGlass() throws {
        let steps: [[Options.Step]] = [[], pressing(1), pressing(1) + settled(.mouse(3, 200, 50))]
        for dark in [false, true] {
            for (index, steps) in steps.enumerated() {
                TabGroup.lensEnabled = { false }
                let flat = try shot(Self.plain, dark: dark, steps)
                GlassSetting.requested = .flat
                XCTAssertEqual(flat.rgba, try shot(Self.plain, dark: dark, steps).rgba)
                TabGroup.lensEnabled = { true }
                XCTAssertEqual(flat.rgba, try shot(Self.plain, dark: dark, steps).rgba, "a person without glass never sees the lens")
                GlassSetting.requested = .gpui
                XCTAssertEqual(flat.rgba == (try shot(Self.plain, dark: dark, steps).rgba), index == 0, "a resting lens in a bar without glass is the flat marker")
            }
        }
    }

    func testAGlassBarMarksTheSelectedTabAtRest() throws {
        for dark in [false, true] {
            let rest = try shot(Self.bar, dark: dark), marked = rest.rgb(Int(2 * item(1, -35).x), 100), beside = rest.rgb(Int(2 * item(2, -35).x), 100)
            XCTAssertLessThan(marked.g, beside.g - 8, dark ? "dark" : "light")
        }
    }

    func testTheLensOfABarThatStretchesStaysGlass() throws {
        let source = Self.elastic + Self.bar, held = try shot(source, pressing(1)), dragged = try shot(source, pressing(1) + settled(.mouse(3, item(1, 4).x, 50)))
        XCTAssertGreaterThan(width(held, around: item(1).x, isGreen), 54)
        XCTAssertEqual(Double(width(dragged, around: item(1).x, isGreen)), Double(width(held, around: item(1).x, isGreen)), accuracy: 3)
    }

    func testTheLensEnlargesTheIconBelowItAndKeepsItsColors() throws {
        for source in [Self.bar, Self.plain] {
            let rest = try shot(source), pressed = try shot(source, pressing(1))
            XCTAssertEqual(width(rest, around: item(1).x, isGreen), 48)
            XCTAssertEqual(Double(width(pressed, around: item(1).x, isGreen)), 48 * 1.16, accuracy: 3)
            XCTAssertEqual(width(pressed, around: item(2).x, isGreen), 48, "only the tab under the lens grows")
        }
    }

    func testALiftedLensBendsWhatLiesBelowItAndHasAnOutlineAndAColoredRim() throws {
        let page = "Rect().fill(\"#ffffff\").frame(width: 440, height: 100)", stripe = "\nRect().fill(\"#000000\").frame(width: 6, height: 100).margin(leading: 220)"
        let source = Self.plain.replacingOccurrences(of: page, with: page + stripe).replacingOccurrences(of: "\"reorder\": false", with: "\"reorder\": true").replacingOccurrences(of: "#00c000", with: "#00c00080")
        let left = Int(2 * item(1, -57).x), right = Int(2 * item(1, 57).x)
        for (name, steps) in [("the selected tab", pressing(1)), ("a picked tab", pressing(0) + settled(.mouse(3, item(1).x, 50)))] {
            let lens = try shot(source, steps), rim = lens.rgb(left + 1, 96)
            XCTAssertLessThan(lens.rgb(right, 100).g, 200, "\(name): the outline")
            XCTAssertGreaterThan(lens.rgb(right - 8, 100).g, 200, "\(name): the stripe moves away from the end of the lens")
            XCTAssertGreaterThan(rim.r, rim.b + 30, "\(name): the rim")
            XCTAssertEqual(Double(lens.rgb(Int(2 * item(1).x), 100).r), 127, accuracy: 10, "\(name): an icon that lets light through is drawn once")
        }
    }

    func testTabsThatStandInTheGroupItselfLieAboveTheLens() throws {
        let source = Self.bar.replacingOccurrences(of: ".id(\"tabs.items\")", with: ""), rest = try shot(source), pressed = try shot(source, pressing(1))
        for picture in [rest, pressed] { XCTAssertEqual(width(picture, around: item(1).x, isGreen), 48) }
        let above = Int(2 * item(1).x) + (48 * pressed.width)
        XCTAssertNotEqual(Array(pressed.rgba[4 * above ..< 4 * above + 3]), Array(rest.rgba[4 * above ..< 4 * above + 3]), "the lens reaches over the bar")
    }

    func testInABarThatFadesTheMarkerIsFlat() throws {
        let source = Self.plain.replacingOccurrences(of: ".id(\"tabs\")", with: ".id(\"tabs\").opacity(0.5)").replacingOccurrences(of: "\"reorder\": false", with: "\"reorder\": true")
        for (name, steps) in [("the selected tab", pressing(1)), ("a picked tab", pressing(0) + settled(.mouse(3, item(1).x, 50)))] {
            let marked = try shot(source, steps)
            for (x, y) in [(item(1, 30).x, 30.0), (item(1, -30).x, 50), (item(1, 30).x, 70)] {
                let p = marked.rgb(Int(2 * x), Int(2 * y))
                XCTAssertEqual(Double(p.r), 255 * (1 - 0.08 * 0.5), accuracy: 2, name)
                XCTAssertEqual([p.g, p.b], [p.r, p.r], name)
            }
        }
    }

    func testCopiesOfABarAreDrawnUnderTheLensToo() throws {
        let row = ".id(\"tabs.items\")", size = ".frame(width: 400, height: 48)"
        for (name, source, element) in [("a bar", Self.plain, ".id(\"tabs\")"), ("a bar without a row", Self.plain.replacingOccurrences(of: row, with: ""), ".id(\"tabs\")"), ("a row", Self.plain, row)] {
            for steps in element == row ? [[]] : [[], pressing(1)] {
                let picture = try shot(source.replacingOccurrences(of: element + size, with: element + size + ".replicate(count: 2, y: 40)"), steps)
                for y in [100, 180] { XCTAssertTrue(isGreen(picture.rgb(Int(2 * item(2).x), y)), "\(name) at \(y)") }
            }
        }
    }

    func testTheLensColorsTheIconsWithTheInksOfTheDocument() throws {
        let source = Self.inks + Self.bar
        for dark in [false, true] {
            let isBlue = { (p: (r: Int, g: Int, b: Int)) in p.b > 170 && p.b > p.r + 60 }
            let isNeutral = { (p: (r: Int, g: Int, b: Int)) in max(p.r, p.g, p.b) - min(p.r, p.g, p.b) < 12 && (dark ? p.g > 215 : p.g < 45) }
            let rest = try shot(source, dark: dark), pressed = try shot(source, dark: dark, pressing(1)), between = try shot(source, dark: dark, pressing(1) + settled(.mouse(3, item(1, 49).x, 50)))
            XCTAssertEqual(width(rest, around: item(1).x, isBlue), 48)
            XCTAssertEqual(width(rest, around: item(2).x, isNeutral), 48)
            XCTAssertEqual(Double(width(pressed, around: item(1).x, isBlue)), 48 * 1.16, accuracy: 3)
            XCTAssertEqual(width(pressed, around: item(2).x, isNeutral), 48)
            XCTAssertGreaterThan(width(between, around: item(1).x, isBlue), 10)
            XCTAssertGreaterThan(width(between, around: item(2).x, isBlue), 10)
            XCTAssertEqual(width(between, around: item(3).x, isNeutral), 48)
            let edge = Int(2 * (item(1, 49).x - 57)), middle = between.rgb(Int(2 * item(1, 8).x), 88)
            for x in edge + 6 ..< Int(2 * item(1, 8).x) {
                let p = between.rgb(x, 88)
                XCTAssertLessThan(max(abs(p.r - middle.r), abs(p.g - middle.g), abs(p.b - middle.b)), 12, "the icon beside the lens shines into it at \(x): \(p), \(middle)")
            }
        }
    }

    func testTheInkLiesWhereTheTabDrawsItsIcon() throws {
        let icon = "ZStack { Rect().fill(\"#00c000\").frame(width: 24, height: 24) }.frame(width: 24, height: 24).margin(leading: 37, top: 8)"
        let sources = [
            "a picture with padding": Self.bar.replacingOccurrences(of: icon, with: "Image(\"\").frame(width: 24, height: 24).padding(leading: 6, top: 4).margin(leading: 31, top: 4)"),
            "a tab with an offset": Self.bar.replacingOccurrences(of: ".id(\"tabs.item.\"", with: ".offset(y: 6).id(\"tabs.item.\""),
        ]
        for (name, source) in sources {
            XCTAssertNotEqual(source, Self.bar, name)
            let screen = try open(Self.inks + source), page = try XCTUnwrap(screen.hostedPage)
            let icons = ["a", "b", "c", "d"].compactMap { screen.element(withId: "tabs.icon." + $0) }
            XCTAssertEqual(icons.count, 4, name)
            for icon in icons {
                var frame = try XCTUnwrap(page.observe([.string("rect"), .string(icon.style.id), .bool(true)]))
                let drawn = screen.layer(icon).apply(.zero), inked = icon.layerFrame(in: try XCTUnwrap(frame.rect())).origin
                XCTAssertEqual(inked.x, drawn.x, accuracy: 0.01, name)
                XCTAssertEqual(inked.y, drawn.y, accuracy: 0.01, name)
            }
        }
    }

    func testTheInkSlidesWithItsTab() throws {
        let icon = "ZStack { Rect().fill(\"#00c000\")", mark = "Rect().fill(\"#ff00ff\").frame(width: 4, height: 24).margin(leading: 65, top: 8)\n"
        let source = Self.inks + Self.bar.replacingOccurrences(of: "on tabRepeat", with: "on drop() { withAnimation(20) { tabs = [\"b\", \"c\", \"d\"] } }\non tabRepeat").replacingOccurrences(of: icon, with: mark + icon)
        let end = { (picture: TestPNG.Picture) in
            (0 ..< 880).last {
                let p = picture.rgb($0, 100)
                return p.r > 200 && p.g < 90 && p.b > 200
            }
        }
        let picture = try shot(source, [.handle("drop", []), .wait(10)]), last = try XCTUnwrap(end(picture))
        XCTAssertGreaterThan(last, try XCTUnwrap(end(shot(source, [.handle("drop", []), .wait(30)]))) + 20, "the last tab is on its way")
        let ink = (last - 70 ..< last - 8).filter {
            let p = picture.rgb($0, 100)
            return max(p.r, p.g, p.b) < 60
        }
        XCTAssertEqual(Double(ink.count), 48, accuracy: 2, "the icon lies beside the mark of its tab")
    }

    func testTheColorOfTheSelectedTabHasTheShapeOfTheBentIcon() throws {
        let steps = pressing(1) + settled(.mouse(3, item(1, 49).x, 50)), icons = try shot(Self.bar, steps), colored = try shot(Self.inks + Self.bar, steps)
        var missed = 0
        for x in Int(2 * item(1, -8).x) + 10 ..< Int(2 * item(1, 106).x) - 10 {
            for y in 40 ..< 160 where isGreen(icons.rgb(x, y)) && colored.rgb(x, y).b < colored.rgb(x, y).r + 40 { missed += 1 }
        }
        XCTAssertLessThan(missed, 20)
    }

    func testTheLightUnderTheFingerInAnElasticBarFallsOnTheIconsBesideTheLens() throws {
        let calm = try shot(Self.inks + Self.bar, pressing(1)), lit = try shot(Self.elastic + Self.inks + Self.bar, pressing(1)), icon = Int(2 * item(2).x)
        XCTAssertGreaterThan(lit.rgb(icon, 100).g, calm.rgb(icon, 100).g + 8)
    }

    func testAPickedTabKeepsTheIconsInTheirOwnColors() throws {
        let source = Self.inks + Self.bar.replacingOccurrences(of: "\"reorder\": false", with: "\"reorder\": true")
        let picked = try shot(source, pressing(0) + settled(.mouse(3, item(0, 40).x, 50)))
        for tab in [item(0, 40), item(1), item(2)] { XCTAssertGreaterThan(width(picked, around: tab.x, isGreen), 40) }
        XCTAssertEqual(height(picked, at: item(0, 40).x, isGreen), 48, "the picked lens does not bend its own tab")
    }
}
