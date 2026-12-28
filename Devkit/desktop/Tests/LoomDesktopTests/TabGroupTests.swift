@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class TabGroupTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 440, height: 100) }
    override var holdsClock: Bool { true }
    private let lensEnabled = TabGroup.lensEnabled
    private static let bar = """
    meta tabGroup = "tabs"
    meta tabGroupState = "group"
    state tabs = ["a", "b", "c", "d"]
    state group = ["selected": 0, "reorder": false, "hidden": false]
    state shown = true
    state locked = false
    state waiting = false
    state log = ""
    on tabPreview(index, animated) { log = log + "p" + str(index) + (animated ? "a" : "") + ";" }
    on tabSelect(index, dragged) {
        log = log + "s" + str(index) + (dragged ? "d" : "") + ";"
        group = ["selected": index, "reorder": group.reorder, "hidden": group.hidden]
    }
    on tabRepeat(index) { log = log + "r" + str(index) + ";" }
    on tabReorder(from, to) {
        log = log + "m" + str(from) + str(to) + ";"
        emit("reorder", from, to)
    }
    ZStack(alignment: .topLeading) {
        if shown {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(count(tabs)) key tabs[i] {
                        Rect().frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).id("tabs.item." + tabs[i])
                    }
                }.id("tabs.items").frame(width: 400, height: 48)
            }.id("tabs").frame(width: 400, height: 48).margin(leading: 20, top: 10).disabled(locked).busy(waiting)
        }
    }.fillWidth().fillHeight()
    """

    override func setUp() { TabGroup.lensEnabled = { false } }
    override func tearDown() { TabGroup.lensEnabled = lensEnabled }

    private func open(_ source: String = bar, state: [String: Value] = [:], rightToLeft: Bool = false) throws -> Screen {
        let screen = try make(source, state, rightToLeft: rightToLeft)
        frame(screen, at: 0, local: false)
        return screen
    }

    private func group(_ selected: Int, reorder: Bool = false, hidden: Bool = false) -> Value {
        .record(LoomRecord(["selected": .int(selected), "reorder": .bool(reorder), "hidden": .bool(hidden)]))
    }

    private func wake(_ screen: Screen) -> Double? { screen.drawsRustPage ? screen.hostedPage?.nextWake : screen.painter.wake }

    private func shownMarker(_ screen: Screen, at time: Double) throws -> TabGroup.Marker { try XCTUnwrap(screen.drawsRustPage ? screen.hostedPage?.tabMarker() : screen.painter.tabs?.marker(at: time)) }

    private func marker(_ screen: Screen, at time: Double) throws -> CGRect {
        frame(screen, at: time, local: false)
        return try shownMarker(screen, at: time).frame
    }

    private func still(_ body: () throws -> Void) rethrows {
        let known = LoomStandardLibrary.reduceMotionOverride
        defer { LoomStandardLibrary.reduceMotionOverride = known }
        LoomStandardLibrary.reduceMotionOverride = true
        try body()
    }

    private func item(_ index: Int) -> CGPoint { CGPoint(x: 20 + 4 + 98 * index + 49, y: 34) }
    private func press(_ screen: Screen, _ p: CGPoint) { screen.down(p, button: 0, clicks: 1, modifiers: 0) }
    private func drag(_ screen: Screen, _ p: CGPoint) { screen.move(p, held: true) }
    private func release(_ screen: Screen, _ p: CGPoint) { screen.up(p, button: 0, clicks: 1, modifiers: 0) }
    private func log(_ screen: Screen) -> String { screen.runtime.value(of: "log")?.asString ?? "" }

    private func click(_ screen: Screen, _ p: CGPoint) { press(screen, p); release(screen, p) }

    func testTheMarkerRestsUnderTheSelectedTab() throws {
        for selected in 0..<4 {
            let screen = try open(state: ["group": group(selected)])
            XCTAssertEqual(try marker(screen, at: 1), slot(selected))
            XCTAssertNil(wake(screen))
        }
        XCTAssertEqual(try marker(open(state: ["group": group(9)]), at: 1), slot(3))
        XCTAssertEqual(try marker(open(state: ["group": group(-1)]), at: 1), slot(0))
        XCTAssertEqual(try marker(open(rightToLeft: true), at: 1), slot(3))
    }

    func testTheMarkerSlidesToTheTabThatTheDocumentSelects() throws {
        let screen = try open(), curve = LoomSlideMotion.curve(over: 0.4)
        screen.runtime.set("group", group(2))
        XCTAssertEqual(try marker(screen, at: 1), slot(0))
        XCTAssertNotNil(wake(screen))
        let there = curve.progress(at: 0.1)
        XCTAssertEqual(try marker(screen, at: 1.1).minX, 4 + 196 * there, accuracy: 1e-6)
        screen.runtime.set("group", group(1))
        XCTAssertEqual(try marker(screen, at: 1.1).minX, 4 + 196 * there, accuracy: 1e-6)
        XCTAssertEqual(try marker(screen, at: 1.6), slot(1))
        XCTAssertNil(wake(screen))
    }

    func testReducedMotionMovesTheMarkerAtOnce() throws {
        try still {
            let screen = try open()
            screen.runtime.set("group", group(3))
            XCTAssertEqual(try marker(screen, at: 1), slot(3))
            XCTAssertNil(wake(screen))
        }
    }

    func testANewTabMovesTheMarkerAtOnce() throws {
        let screen = try open(state: ["group": group(3)])
        screen.runtime.set("tabs", .list(["a", "b", "c", "d", "e"].map(Value.string)))
        XCTAssertEqual(try marker(screen, at: 1), LoomTabGroupLayout(size: CGSize(width: 400, height: 48), count: 5, scale: 2).itemFrames[3])
        XCTAssertNil(wake(screen))
        let gliding = try open("on fewer() { withAnimation(1) { tabs = [\"a\", \"b\"] } }\n" + Self.bar)
        _ = gliding.runtime.handle("fewer", [])
        XCTAssertEqual(try marker(gliding, at: 1), CGRect(x: 4, y: 4, width: 196, height: 40))
    }

    private var shifted: String { Self.bar.replacingOccurrences(of: "4 + i * 98", with: "i * 90").replacingOccurrences(of: "Rect().frame(width: 98", with: "Image(tabs[i]).frame(width: 80") }
    func testTabsBesideTheirSlotAreDrawnInIt() throws {
        frame(try open(shifted), at: 1, local: false)
        for (index, name) in ["a", "b", "c", "d"].enumerated() { XCTAssertEqual(drawn[name], CGRect(x: 20 + 4 + 98 * CGFloat(index) + 9, y: 14, width: 80, height: 40)) }
    }

    func testTabsStayInTheirSlotWhileTheirGroupFadesOut() throws {
        let screen = try open(shifted.replacingOccurrences(of: ".disabled(locked)", with: ".transition(\"|fade/1/linear\").disabled(locked)"))
        screen.runtime.set("shown", .bool(false))
        screen.frame(size, scale: 2, time: 1)
        frame(screen, at: 1.5, local: false)
        for (index, name) in ["a", "b", "c", "d"].enumerated() { XCTAssertEqual(drawn[name], CGRect(x: 20 + 4 + 98 * CGFloat(index) + 9, y: 14, width: 80, height: 40)) }
    }

    func testAGroupThatLeavesTakesItsMarkerAlong() throws {
        let screen = try open()
        screen.runtime.set("shown", .bool(false))
        screen.frame(size, scale: 2, time: 1)
        XCTAssertEqual(screen.drawsRustPage ? screen.hostedPage?.tabMarker() == nil : screen.painter.tabs?.isEmpty, true)
        screen.runtime.set("shown", .bool(true))
        screen.runtime.set("group", group(2))
        XCTAssertEqual(try marker(screen, at: 2), slot(2))
        XCTAssertNil(wake(screen))
        XCTAssertNil(try open(Self.bar.replacingOccurrences(of: "meta tabGroup = \"tabs\"\n", with: "")).painter.tabs)
    }

    func testAClickPreviewsThenSelects() throws {
        let screen = try open()
        click(screen, item(2))
        XCTAssertEqual(log(screen), "p2a;s2;p-1a;")
        XCTAssertEqual(try marker(screen, at: 1), slot(2))
        click(screen, item(2))
        XCTAssertEqual(log(screen), "p2a;s2;p-1a;p2a;r2;p-1a;")
        let mirrored = try open(rightToLeft: true)
        click(mirrored, item(0))
        XCTAssertEqual(log(mirrored), "p3a;s3;p-1a;")
    }

    func testAMoveUnderThreePointsStaysAClick() throws {
        let screen = try open()
        press(screen, item(1))
        drag(screen, CGPoint(x: item(1).x + 2, y: 34))
        release(screen, CGPoint(x: item(1).x + 2, y: 34))
        XCTAssertEqual(log(screen), "p1a;s1;p-1a;")
    }

    func testADragPreviewsEachTabAndSelectsTheNearest() throws {
        let screen = try open()
        press(screen, item(0))
        drag(screen, CGPoint(x: item(0).x + 49 + 1, y: 34))
        XCTAssertEqual(try marker(screen, at: 1), CGRect(x: 4 + 50, y: 4, width: 98, height: 40).insetBy(dx: -8, dy: -8))
        XCTAssertNil(wake(screen))
        drag(screen, item(2))
        drag(screen, item(2))
        release(screen, CGPoint(x: item(3).x, y: 99))
        XCTAssertEqual(log(screen), "p0a;p1;p2;p3;s3d;p-1a;")
        XCTAssertEqual(try marker(screen, at: 2), slot(3))
    }

    func testThePressedTabGrowsAndTheMarkerRises() throws {
        let screen = try open(Self.bar.replacingOccurrences(of: "Rect().frame(width: 98", with: "Image(tabs[i]).frame(width: 98"))
        let tab = slot(1).offsetBy(dx: 20, dy: 10), grown = tab.insetBy(dx: -98 * 0.075, dy: -3)
        press(screen, item(1))
        frame(screen, at: 0.1, local: false)
        XCTAssertNotNil(wake(screen))
        let early = try XCTUnwrap(drawn["b"])
        XCTAssertGreaterThan(early.width, tab.width)
        XCTAssertLessThan(early.width, grown.width)
        XCTAssertEqual(try marker(screen, at: 1), slot(1).insetBy(dx: -8, dy: -8))
        XCTAssertEqual(try shownMarker(screen, at: 1).plates.map(\.opacity), [1, 0])
        XCTAssertEqual(try XCTUnwrap(drawn["b"]).minX, grown.minX, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(drawn["b"]).height, grown.height, accuracy: 1e-9)
        XCTAssertNil(wake(screen))
        release(screen, item(1))
        XCTAssertEqual(try marker(screen, at: 2), slot(1))
        XCTAssertEqual(try shownMarker(screen, at: 2).plates.map(\.opacity), [0, 0])
        XCTAssertEqual(drawn["b"], tab)
        XCTAssertNil(wake(screen))
    }

    func testReducedMotionNeitherGrowsNorRises() throws {
        try still {
            let screen = try open()
            press(screen, item(2))
            XCTAssertEqual(try marker(screen, at: 1), slot(2))
            XCTAssertEqual(try shownMarker(screen, at: 1).plates.map(\.opacity), [0, 0])
            release(screen, item(2))
            XCTAssertEqual(log(screen), "p2;s2;p-1a;")
        }
    }

    func testReducedMotionEndsAPressAtOnce() throws {
        let screen = try open()
        press(screen, item(0))
        drag(screen, item(2))
        screen.frame(size, scale: 2, time: 1)
        try still {
            XCTAssertEqual(try marker(screen, at: 1), slot(0))
            XCTAssertEqual(try shownMarker(screen, at: 1).plates.map(\.opacity), [0, 0])
            XCTAssertNil(wake(screen))
        }
        release(screen, item(2))
        XCTAssertEqual(log(screen), "p0a;p2;p-1;")
    }

    func testEscapeAndALostWindowKeepTheOldTab() throws {
        let active = Screen.isWindowActive
        defer { Screen.isWindowActive = active }
        var isActive = true
        Screen.isWindowActive = { isActive }
        for leaves in [{ (screen: Screen) in _ = screen.takes("escape", modifiers: 0) }, { _ in isActive = false }] {
            let screen = try open()
            screen.frame(size, scale: 2, time: 0.5)
            press(screen, item(0))
            drag(screen, item(2))
            leaves(screen)
            screen.frame(size, scale: 2, time: 1)
            release(screen, item(2))
            XCTAssertEqual(log(screen), "p0a;p2;p-1a;")
            XCTAssertEqual(try marker(screen, at: 2), slot(0))
        }
    }

    func testDisabledBusyAndHiddenGroupsLetPressesThroughAndEndADrag() throws {
        let states: [(String, Value)] = [("locked", .bool(true)), ("waiting", .bool(true)), ("group", group(0, hidden: true))]
        for (name, value) in states {
            let closed = try open(state: [name: value])
            click(closed, item(2))
            XCTAssertEqual(log(closed), "", name)
            let screen = try open()
            press(screen, item(0))
            drag(screen, item(2))
            screen.runtime.set(name, value)
            screen.frame(size, scale: 2, time: 1)
            release(screen, item(2))
            XCTAssertEqual(log(screen), "p0a;p2;p-1;", name)
        }
    }

    func testAFieldInATabTakesThePressBeforeTheGroup() throws {
        func pressed(_ content: String, in bar: String = Self.bar) throws -> Screen {
            let screen = try open(bar.replacingOccurrences(of: "Rect().frame(", with: "ZStack { \(content) }.frame("))
            screen.type.rects = { _, _, _ in [CGRect(x: 0, y: 0, width: 98, height: 40)] }
            click(screen, item(2))
            return screen
        }
        let field = try pressed("SearchField(\"Find\").fillWidth().fillHeight()")
        XCTAssertEqual(log(field), "")
        XCTAssertEqual(field.painter.field?.element?.kind, .searchField)
        XCTAssertEqual(log(try pressed("Button(\"Go\") { log = log + \"button;\" }.fillWidth().fillHeight()")), "p2a;s2;p-1a;")
        let hidden = "Text { Span(\"MM\").spoiler() }.frame(width: 98, height: 40).onTextAction { log = log + phase + \";\" }"
        XCTAssertEqual(log(try pressed(hidden)), "p2a;s2;p-1a;")
        XCTAssertEqual(log(try pressed(hidden, in: Self.bar.replacingOccurrences(of: "meta tabGroup = \"tabs\"\n", with: ""))), "reveal;")
    }

    func testPressesBesideTheRoundEndsFallThrough() throws {
        let screen = try open()
        click(screen, CGPoint(x: 21, y: 11))
        XCTAssertEqual(log(screen), "")
        click(screen, CGPoint(x: 21, y: 34))
        XCTAssertEqual(log(screen), "p0a;r0;p-1a;")
    }

    private var order: [String] = [], drawn: [String: CGRect] = [:]

    private func movable(_ selected: Int = 0, adopts: Bool = true, rightToLeft: Bool = false) throws -> Screen {
        let screen = try open(Self.bar.replacingOccurrences(of: "Rect().frame(width: 98", with: "Image(tabs[i]).frame(width: 98"), state: ["group": group(selected, reorder: true)], rightToLeft: rightToLeft)
        screen.emitted = { [weak screen] name, args in
            guard adopts, let screen, let from = args.first?.asInt, let to = args.last?.asInt, var tabs = screen.runtime.value(of: "tabs")?.asList else { return true }
            let selected = tabs[screen.runtime.value(of: "group")?.fields?["selected"]?.asInt ?? 0]
            tabs.insert(tabs.remove(at: from), at: to)
            screen.runtime.set("tabs", .list(tabs))
            screen.runtime.set("group", self.group(tabs.firstIndex(of: selected) ?? 0, reorder: true))
            return true
        }
        return screen
    }

    private func frame(_ screen: Screen, at time: Double, local: Bool = true) {
        (order, drawn) = ([], [:])
        func record(_ name: String, _ rect: CGRect) {
            order.append(name)
            drawn[name] = local ? rect.offsetBy(dx: -20, dy: -10) : rect
        }
        if !screen.drawsRustPage { screen.painter.art = { record($0, $1.t.bounds($2)); return true } }
        screen.frame(size, scale: 2, time: time)
        if screen.drawsRustPage { screen.hostedPage?.presentedArt()?.forEach { record($0.name, $0.place.bounds(CGRect(origin: .zero, size: $0.size))) } }
    }

    private func lift(_ screen: Screen, _ index: Int, to p: CGPoint) {
        press(screen, item(index))
        frame(screen, at: 1)
        drag(screen, p)
    }

    private func slots(_ names: String) -> [String: CGRect] { Dictionary(uniqueKeysWithValues: names.enumerated().map { (String($1), slot($0)) }) }

    func testAHeldTabFollowsThePointerAndMovesWhenItLands() throws {
        let screen = try movable()
        lift(screen, 0, to: CGPoint(x: item(1).x + 30, y: 34))
        frame(screen, at: 1.1)
        XCTAssertEqual(drawn["a"], slot(1).offsetBy(dx: 30, dy: 0))
        XCTAssertEqual(order, ["b", "c", "d", "a"])
        XCTAssertNotNil(wake(screen))
        let passed = LoomCurve(kind: .timing("easeOut"), duration: 0.22, delay: 0).progress(at: 0.1)
        XCTAssertEqual(try XCTUnwrap(drawn["b"]).minX, 4 + 98 * (1 - passed), accuracy: 1e-6)
        var marker = try shownMarker(screen, at: 1.1)
        XCTAssertEqual(marker.pill, 0)
        XCTAssertEqual(marker.plates.map(\.opacity), [0, 1])
        XCTAssertEqual(marker.plates[1].frame, slot(1).offsetBy(dx: 30, dy: 0).insetBy(dx: -8, dy: -8))
        XCTAssertEqual(marker.plates[1].radius, 28)
        frame(screen, at: 2)
        XCTAssertEqual(drawn["b"], slot(0))
        XCTAssertNil(wake(screen))
        XCTAssertEqual(log(screen), "p0a;p-1;")

        release(screen, CGPoint(x: item(1).x + 30, y: 34))
        XCTAssertEqual(log(screen), "p0a;p-1;m01;")
        frame(screen, at: 2)
        XCTAssertEqual(drawn, slots("bacd").merging(["a": slot(1).offsetBy(dx: 30, dy: 0)]) { $1 })
        XCTAssertEqual(order.last, "a")
        frame(screen, at: 2.1)
        marker = try shownMarker(screen, at: 2.1)
        XCTAssertEqual(try XCTUnwrap(drawn["a"]).minX, 4 + 98 + 30 * (1 - passed), accuracy: 1e-6)
        XCTAssertEqual(marker.pill, passed, accuracy: 1e-6)
        XCTAssertEqual(marker.plates[1].opacity, 1 - passed, accuracy: 1e-6)
        frame(screen, at: 2.3)
        XCTAssertEqual(drawn, slots("bacd"))
        XCTAssertEqual(order, ["b", "a", "c", "d"])
        XCTAssertEqual(try self.marker(screen, at: 2.3), slot(1))
        XCTAssertNil(wake(screen))
    }

    func testTheMarkerStaysWithTheSelectedTab() throws {
        let screen = try movable(1)
        lift(screen, 0, to: item(2))
        release(screen, item(2))
        XCTAssertEqual(log(screen), "p0a;p-1;m02;")
        XCTAssertEqual(try marker(screen, at: 3), slot(0))
        frame(screen, at: 3)
        XCTAssertEqual(drawn, slots("bcad"))
    }

    func testARefusedOrderSettlesBack() throws {
        let screen = try movable(adopts: false)
        lift(screen, 0, to: item(2))
        release(screen, item(2))
        frame(screen, at: 3)
        XCTAssertEqual(drawn, slots("abcd"))
        XCTAssertEqual(try marker(screen, at: 3.5), slot(0))
        XCTAssertNil(wake(screen))
    }

    func testAShortHoldOrAFixedOrderSelects() throws {
        let quick = try movable()
        press(quick, item(0))
        frame(quick, at: 0.25)
        drag(quick, item(2))
        release(quick, item(2))
        XCTAssertEqual(log(quick), "p0a;p2;s2d;p-1a;")
        let fixed = try open()
        press(fixed, item(0))
        fixed.frame(size, scale: 2, time: 1)
        drag(fixed, item(2))
        release(fixed, item(2))
        XCTAssertEqual(log(fixed), "p0a;p2;s2d;p-1a;")
    }

    func testAReorderEndsFarOutsideOrByEscapeWithoutAMove() throws {
        let hold = TabGroup.holdHand
        defer { TabGroup.holdHand = hold }
        var held: [Bool] = []
        TabGroup.holdHand = { held.append($0) }
        let far = CGPoint(x: item(2).x, y: 10 + 48 + 21), near = CGPoint(x: far.x, y: far.y - 2)
        let ends: [(String, (Screen) -> Void)] = [("", { self.release($0, far) }), ("", { _ = $0.takes("escape", modifiers: 0) }), ("m02;", { self.release($0, near) })]
        for (moves, end) in ends {
            held = []
            let screen = try movable()
            lift(screen, 0, to: item(2))
            XCTAssertEqual(held, [true])
            end(screen)
            XCTAssertEqual(held, [true, false])
            release(screen, item(2))
            XCTAssertEqual(log(screen), "p0a;p-1;" + moves)
            frame(screen, at: 3)
            XCTAssertEqual(drawn, slots(moves.isEmpty ? "abcd" : "bcad"))
            XCTAssertEqual(try marker(screen, at: 3), slot(moves.isEmpty ? 0 : 2))
        }
        held = []
        try { lift(try movable(), 0, to: item(2)) }()
        XCTAssertEqual(held, [true, false])
    }

    func testATabThatReturnsToItsSlotReportsNoMove() throws {
        let screen = try movable()
        lift(screen, 1, to: item(2))
        drag(screen, item(1))
        release(screen, item(1))
        XCTAssertEqual(log(screen), "p1a;p-1;")
    }

    func testRightToLeftTabsMoveTowardsThePointer() throws {
        let screen = try movable(rightToLeft: true)
        lift(screen, 0, to: item(2))
        release(screen, item(2))
        XCTAssertEqual(log(screen), "p3a;p-1;m31;")
        frame(screen, at: 3)
        XCTAssertEqual(drawn, slots("cbda"))
    }

    func testReducedMotionReordersWithoutAPlate() throws {
        try still {
            let screen = try movable()
            lift(screen, 0, to: item(2))
            frame(screen, at: 1)
            XCTAssertEqual(drawn, slots("bcad"))
            let marker = try shownMarker(screen, at: 1)
            XCTAssertEqual(marker.frame, slot(2))
            XCTAssertEqual(marker.pill, 1)
            XCTAssertEqual(marker.plates.map(\.opacity), [0, 0])
            XCTAssertNil(wake(screen))
        }
    }

    private func shot(_ source: String, dark: Bool, _ steps: [Options.Step] = [], onTestClock: Bool = false, then: (Screen) throws -> Void = { _ in }) throws -> Data {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["group": group(1, reorder: true)])
        if dark { screen.wear(try Palette(file: nil, name: "Night")) }
        if onTestClock { Desktop.draw = { screen.frame(self.size, scale: $0, time: Desktop.ahead) } }
        defer { Desktop.draw = nil }
        let picture = try pictureData(screen, ["--scale", "2"], steps: steps)
        try then(screen)
        return picture
    }

    func testTheMarkerHasTheLookOfTheMac() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        let tile = "Rect().fill(\"#00c000\").frame(width: 98, height: 20)", bar = Self.bar.replacingOccurrences(of: "Rect().frame(", with: "ZStack { \(tile) }.frame(")
        XCTAssertNotEqual(bar, Self.bar)
        func plain(_ marker: String, _ tiles: [(x: Int, scale: Double)]) -> String {
            let tiles = tiles.map { "\(tile).scale(\($0.scale)).offset(x: \($0.x), y: 24)" }.joined(separator: "\n")
            return "state group = nil\nZStack(alignment: .topLeading) {\n\(marker)\n\(tiles)\n}.fillWidth().fillHeight()"
        }
        func pill(_ frame: CGRect) -> String {
            "Rect().fill(color(.text, opacity: DARK ? 0.12 : 0.08)).frame(width: \(frame.width), height: \(frame.height)).cornerRadius(\(frame.height / 2), curve: \"continuous\").offset(x: \(frame.minX), y: \(frame.minY))"
        }
        func plate(_ frame: CGRect, opacity: Double = 1) -> String {
            "ZStack { }.frame(width: \(frame.width), height: \(frame.height)).background(color(.card, opacity: 0.85)).cornerRadius(28, curve: \"continuous\").border(color(.text, opacity: 0.1), width: 0.5).shadow(color: .black, radius: 10, x: 0, y: 2, opacity: 0.2, path: false).opacity(\(opacity)).offset(x: \(frame.minX), y: \(frame.minY))"
        }
        let marker = slot(1).offsetBy(dx: 20, dy: 10), lifted = marker.insetBy(dx: -8, dy: -8), moved = lifted.offsetBy(dx: 98, dy: 0)
        let resting = [24, 122, 220, 318], press = Options.Step.mouse(1, item(1).x, 34)
        let states: [(String, [Options.Step], String)] = [
            ("rest", [], plain(pill(marker), resting.map { ($0, 1) })),
            ("pressed", [press, .wait(1)], plain(pill(lifted) + "\n" + plate(lifted), resting.map { ($0, $0 == 122 ? 1.15 : 1) })),
            ("moving", [press, .wait(1), .mouse(3, item(2).x, 34), .wait(1)], plain(plate(moved), [(24, 1), (122, 1), (318, 1), (220, 1)])),
        ]
        for dark in [false, true] {
            var shots: Set<Data> = []
            for (name, steps, twin) in states {
                let shown = try shot(bar, dark: dark, steps)
                XCTAssertEqual(shown, try shot(twin.replacingOccurrences(of: "DARK", with: "\(dark)"), dark: dark), "\(name) \(dark)")
                shots.insert(shown)
            }
            XCTAssertEqual(shots.count, 3)
        }
        var twin = ""
        let landing = try shot(bar, dark: false, [press, .wait(1), .mouse(3, item(1).x + 5, 34), .wait(1), .mouse(2, item(1).x + 5, 34), .wait(0.1)], onTestClock: true) { screen in
            let page = try XCTUnwrap(screen.hostedPage), marker = try XCTUnwrap(page.tabMarker()), window = marker.plates.map { $0.frame.offsetBy(dx: 20, dy: 10) }
            let shown = try ["a", "c", "d", "b"].map { tab in
                var pose = try XCTUnwrap(page.observe([.string("tabItem"), .string("tabs.item." + tab)]))
                let x = try XCTUnwrap(pose.double()), scale = try XCTUnwrap(pose.double())
                return "\(tile).scale(\(scale)).offset(x: \(x + 20), y: 24)"
            }
            XCTAssertEqual(marker.pill, 1 - marker.plates[1].opacity, accuracy: 0.001)
            XCTAssertEqual(marker.plates[1].opacity, 0.35, accuracy: 0.25)
            twin = "state group = nil\nZStack(alignment: .topLeading) {\n" + pill(window[0]).replacingOccurrences(of: "DARK ? 0.12 : 0.08", with: "\(0.08 * marker.pill)") + "\n" + plate(window[1], opacity: marker.plates[1].opacity) + "\n" + shown.joined(separator: "\n") + "\n}.fillWidth().fillHeight()"
        }
        XCTAssertEqual(landing, try shot(twin, dark: false))
        for container in ["", ".id(\"tabs.items\").margin(leading: 6)"] {
            let other = bar.replacingOccurrences(of: ".id(\"tabs.items\")", with: container)
            XCTAssertNotEqual(other, bar)
            XCTAssertEqual(try shot(other, dark: false), try shot(bar, dark: false), container)
        }
    }

    func testTheMarkerGoesAlongOnceWhenAnUpdateMovesTheBar() throws {
        let glide = "state far = false\non glide() { withAnimation(1) { far = true } }\n", place = "margin(leading: far ? 60 : 20, top: 10)", tile = "Rect().fill(\"#00c000\").frame(width: 98, height: 20)"
        let bar = glide + Self.bar.replacingOccurrences(of: "Rect().frame(", with: "ZStack { \(tile) }.frame(").replacingOccurrences(of: "margin(leading: 20, top: 10)", with: place)
        let twin = glide + """
        state group = nil
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().fill(color(.text, opacity: 0.08)).frame(width: 98, height: 40).cornerRadius(20, curve: "continuous").offset(x: 102, y: 4)
                for i in range(4) { \(tile).margin(leading: 4 + i * 98, top: 14) }
            }.frame(width: 400, height: 48).\(place)
        }.fillWidth().fillHeight()
        """
        var shots: Set<Data> = []
        for steps in [[], [Options.Step.handle("glide", []), .wait(0.4)], [.handle("glide", []), .wait(2)]] {
            let shown = try shot(bar, dark: false, steps, onTestClock: true)
            XCTAssertEqual(shown, try shot(twin, dark: false, steps, onTestClock: true))
            shots.insert(shown)
        }
        XCTAssertEqual(shots.count, 3)
    }

    func testCopiesOfABarShareItsOneMarker() throws {
        func copied(_ source: String) throws -> (Data, Data) {
            let group = ".id(\"tabs\").frame(width: 400, height: 48)", copies = source.replacingOccurrences(of: group, with: group + ".replicate(count: 2, y: 40)")
            XCTAssertNotEqual(copies, source)
            return (try shot(copies, dark: false), try shot(source, dark: false))
        }
        let (bars, bar) = try copied(Self.bar.replacingOccurrences(of: ".id(\"tabs.items\")", with: ""))
        XCTAssertEqual(bars, bar)
        let (lists, list) = try copied(Self.bar)
        XCTAssertNotEqual(lists, list)
    }

    func testAScreenReaderSeesTheTabsAndPressesTheirOwnHandlers() throws {
        let read = { (handler: String) in
            Self.bar.replacingOccurrences(of: ".id(\"tabs.item.\" + tabs[i])", with: ".id(\"tabs.item.\" + tabs[i])\(handler).accessibility(tabs[i], role: \"radioButton\", value: i == group.selected)")
                .replacingOccurrences(of: ".id(\"tabs\")", with: ".id(\"tabs\").accessibility(\"Tabs\", role: \"tabGroup\")")
        }
        for (handler, pressed) in [("", false), (".onTap { group = [\"selected\": i, \"reorder\": false, \"hidden\": false] }", true)] {
            let screen = try open(read(handler), state: ["group": group(1)])
            let nodes = screen.accessNodes(), tab = try XCTUnwrap(nodes.last)
            XCTAssertEqual(nodes.map(\.label), ["Tabs", "a", "b", "c", "d"])
            XCTAssertEqual(nodes.map(\.on), [nil, false, true, false, false])
            XCTAssertEqual(tab.allowed.contains(.press), pressed)
            screen.perform(tab, .press, value: .nan, text: "")
            XCTAssertEqual(log(screen), "")
            XCTAssertEqual(try marker(screen, at: 1), slot(1))
            XCTAssertEqual(try marker(screen, at: 1.2).minX > slot(1).minX, pressed)
            XCTAssertEqual(try marker(screen, at: 2), slot(pressed ? 3 : 1))
            XCTAssertEqual(screen.accessNodes().map(\.on), [nil, false, !pressed, false, pressed])
        }
    }
}
