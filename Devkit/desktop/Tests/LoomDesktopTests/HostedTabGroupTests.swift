#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class HostedTabGroupTests: LayerWindowTestCase {
    private var saved = (LoomTabGroup.lensEnabled, LoomTabGroup.reduceMotion, LoomTabGroup.now, LoomTabGroup.eventTime)
    private var time = 10.0
    private var events: [String] = []

    private static let bar = """
    meta tabGroup = "tabs"
    meta tabGroupState = "group"
    state tabs = ["a", "b", "c", "d"]
    state group = ["selected": 0, "reorder": true, "hidden": false]
    on tabPreview(index, animated) { emit("preview", index) }
    on tabSelect(index, dragged) {
        group = [...group, "selected": index]
        if dragged { emit("drop", index) } else { emit("select", index) }
    }
    on tabRepeat(index) { emit("repeat", index) }
    on tabReorder(from, to) { emit("reorder", from, to) }
    ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            for i in range(count(tabs)) key tabs[i] {
                Rect().frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).id("tabs.item." + tabs[i])
                    .onMenu { emit("menu", tabs[i]) }
                    .onTap { group = [...group, "selected": i] }
                    .accessibility(tabs[i], role: "radioButton", value: i == group.selected)
            }
        }.id("tabs").frame(width: 400, height: 48).margin(leading: 20, top: 10)
    }.fillWidth().fillHeight()
    """

    override func setUp() {
        super.setUp()
        saved = (LoomTabGroup.lensEnabled, LoomTabGroup.reduceMotion, LoomTabGroup.now, LoomTabGroup.eventTime)
        size = CGSize(width: 440, height: 100)
        Screen.isWindowActive = { true }
        LoomHostMotion.now = { [unowned self] in time }
        LoomTabGroup.now = { [unowned self] in time }
        LoomTabGroup.lensEnabled = { false }
        LoomTabGroup.install()
        (time, events) = (10, [])
    }

    override func tearDown() {
        (LoomTabGroup.lensEnabled, LoomTabGroup.reduceMotion, LoomTabGroup.now, LoomTabGroup.eventTime) = saved
        Desktop.ahead = 0
        Screen.isWindowActive = loom_host_active
        super.tearDown()
    }

    private typealias Hosted = (view: LoomView, screen: Screen)

    private func open() throws -> Hosted {
        let view = LoomView(document: try LoomCompiler.compile(Self.bar), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        view.onEmit = { [unowned self] name, arguments in events.append(name + arguments.map { $0.asString ?? "\($0.asInt ?? -9)" }.joined()) }
        try openWindow("Tabs", with: view)
        let screen = try XCTUnwrap(view.surface as? Screen)
        for clock in [screen.clock, stage.screen.clock] { clock.uptime = { 0 } }
        show(after: 0)
        return (view, screen)
    }

    private func show(after pause: Double) {
        time += pause
        loom_host_stage_frame(Float(size.width), Float(size.height), 1, time, frame)
    }

    private func press(_ p: CGPoint, button: UInt32 = 0) { mouse(1, Float(p.x), Float(p.y), button, 1, 0) }
    private func drag(_ p: CGPoint) { mouse(0, Float(p.x), Float(p.y), 1, 0, 0) }
    private func release(_ p: CGPoint, button: UInt32 = 0) { mouse(2, Float(p.x), Float(p.y), button, 1, 0) }

    private func marker(_ hosted: Hosted) throws -> CGRect { try XCTUnwrap(hosted.screen.hostedPage?.tabMarker()).frame }
    private func item(_ index: Int, _ shift: Int = 0) -> CGPoint { CGPoint(x: 20 + 4 + 98 * index + 49 + shift, y: 34) }

    private func takeEvents() -> [String] { defer { events = [] }; return events }

    func testThePointerTellsTheAppWhatItChose() throws {
        let hosted = try open()
        for expected in ["select2", "repeat2"] {
            press(item(2))
            release(item(2))
            XCTAssertEqual(takeEvents(), ["preview2", expected, "preview-1"])
        }
        press(item(0))
        drag(item(3))
        release(item(3))
        XCTAssertEqual(takeEvents(), ["preview0", "preview3", "drop3", "preview-1"])
        press(item(0))
        show(after: 0.3)
        drag(item(1))
        show(after: 0.3)
        drag(item(2))
        release(item(2))
        XCTAssertEqual(takeEvents(), ["preview0", "preview-1", "reorder02"])
        show(after: 1)
        press(item(0))
        drag(item(2))
        try press("escape")
        release(item(2))
        XCTAssertEqual(takeEvents(), ["preview0", "preview2", "preview-1"])
        show(after: 1)
        XCTAssertEqual(try marker(hosted), slot(3))
    }

    func testARightClickOpensTheMenuOfItsTabAndSelectsNothing() throws {
        let hosted = try open()
        press(item(1), button: 1)
        release(item(1), button: 1)
        XCTAssertEqual(takeEvents(), ["menub"])
        XCTAssertEqual(try marker(hosted), slot(0))
    }

    func testTheLensFollowsTheSystemUntilTheAppAnswers() throws {
        let known = GlassSetting.systemReducesTransparency
        defer { GlassSetting.systemReducesTransparency = known }
        LoomTabGroup.lensEnabled = saved.0
        _ = try open()
        for reduced in [true, false] {
            GlassSetting.systemReducesTransparency = reduced
            show(after: 1)
            XCTAssertEqual(LoomTabGroup.lensEnabled(), !reduced)
        }
    }

    func testTheKeyboardAndTheAppMoveTheMarker() throws {
        let hosted = try open()
        try press("tab")
        try press("tab")
        try press("menu")
        XCTAssertEqual(takeEvents(), ["menub"])
        try press("space")
        show(after: 0)
        show(after: 0.1)
        XCTAssertGreaterThan(try marker(hosted).minX, slot(0).minX)
        XCTAssertLessThan(try marker(hosted).minX, slot(1).minX)
        show(after: 1)
        XCTAssertEqual(try marker(hosted), slot(1))
        hosted.view.runtime.set("group", .record(["selected": .int(3), "reorder": .bool(true), "hidden": .bool(false)]))
        show(after: 0)
        show(after: 1)
        XCTAssertEqual(try marker(hosted), slot(3))
        XCTAssertEqual(takeEvents(), [])
    }

    func testTheLensNeedsTheAnswerOfTheAppAndGlassThatWorks() throws {
        keepGlass()
        (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency) = (.gpui, { true }, false)
        var answer = false
        LoomTabGroup.lensEnabled = { answer }
        let hosted = try open(), tabs = try XCTUnwrap(hosted.screen.hostedPage)
        func click(_ index: Int) {
            press(item(index))
            release(item(index))
        }
        XCTAssertFalse(tabs.hasLens)
        answer = true
        click(1)
        XCTAssertTrue(tabs.hasLens)
        press(item(1))
        for _ in 0 ..< 180 { show(after: 1.0 / 60) }
        XCTAssertEqual(tabs.tabLens(at: hosted.screen.clock.now)?.lift, 1)
        XCTAssertEqual(tabs.tabLens(at: hosted.screen.clock.now)?.frame, slot(1).insetBy(dx: -8, dy: -8))
        release(item(1))
        GlassSetting.supported = { false }
        click(2)
        XCTAssertFalse(tabs.hasLens, "the app may say yes on a machine that cannot draw glass")
        (GlassSetting.supported, GlassSetting.systemReducesTransparency) = ({ true }, true)
        click(1)
        XCTAssertFalse(tabs.hasLens)
        GlassSetting.systemReducesTransparency = false
        hosted.view.runtime.set("group", .record(["selected": .int(3), "reorder": .bool(true), "hidden": .bool(false)]))
        show(after: 0)
        XCTAssertTrue(tabs.hasLens, "an update of the document asks as well")
    }

    func testAHoldIsMeasuredBetweenTheEventsAndNotWhenTheyArrive() throws {
        var happened = 10.0
        LoomTabGroup.eventTime = { happened }
        _ = try open()
        press(item(0))
        show(after: 1)
        happened = 10.1
        drag(item(2))
        release(item(2))
        XCTAssertEqual(takeEvents(), ["preview0", "preview2", "drop2", "preview-1"])
    }

    func testTheMarkerLandsOnAComputerThatHasRunForLong() throws {
        (LoomTabGroup.now, LoomTabGroup.eventTime) = ({ [unowned self] in time + 5000 }, { [unowned self] in time + 5000 })
        let hosted = try open()
        press(item(0))
        drag(item(3))
        release(item(3))
        XCTAssertEqual(takeEvents(), ["preview0", "preview3", "drop3", "preview-1"])
        show(after: 1)
        XCTAssertEqual(try marker(hosted), slot(3))
        XCTAssertEqual(hosted.screen.hostedPage?.tabMarker()?.moves, false)
    }

    func testTheReducedMotionOfTheAppMovesTheMarkerAtOnce() throws {
        LoomTabGroup.reduceMotion = { true }
        let hosted = try open()
        hosted.view.runtime.set("group", .record(["selected": .int(3), "reorder": .bool(true), "hidden": .bool(false)]))
        show(after: 0)
        XCTAssertEqual(try marker(hosted), slot(3))
    }
}
#endif
