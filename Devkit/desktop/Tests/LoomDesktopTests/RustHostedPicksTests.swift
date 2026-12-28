#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class RustHostedPicksTests: XCTestCase {
    private var reference = HostedFrames(), time = 0.0, told: [String] = []

    private static let size = CGSize(width: 320, height: 100)
    private static let pages = [
        "Segments(titles: [\"Day\", \"Night\", \"Dusk\"], selected: at)\(act).frame(width: 240, height: 40)",
        "Segments(titles: [\"Day\", \"Night\", \"Dusk\"], selected: at)\(act).background(\"#3a86ff\").frame(width: 240, height: 40)",
        "StepSlider(value: at, steps: [\"S\", \"M\", \"L\", \"XL\"], markers: [12, 16])\(act).frame(width: 260, height: 70)",
        "StepSlider(value: at, steps: [\"S\", \"M\", \"L\", \"XL\"], markers: [12, 16])\(act).frame(width: 260, height: 70).opacity(0.5)",
    ]
    private static let act = ".onChange { at = newValue\n emit(\"pick\", newValue) }"
    private static let bar = """
    meta tabGroup = "tabs"
    meta tabGroupState = "group"
    state group = ["selected": 0, "reorder": false, "hidden": false]
    on tabSelect(index, dragged) { group = [...group, "selected": index]
        emit("pick", index) }
    ZStack(alignment: .topLeading) {
        HStack(spacing: 0) { for i in range(3) key i { Text("Tab " + str(i)).frame(width: 80, height: 40).id("tabs.item." + str(i)) } }
            .id("tabs").frame(width: 240, height: 40).background(.background)
    }.frame(width: 320, height: 100)
    """

    override func setUp() {
        super.setUp()
        prepareDesktopText()
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        let glass = (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency, GlassClock.override)
        addTeardownBlock { (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency, GlassClock.override) = glass }
        (GlassSetting.requested, GlassSetting.supported) = (.gpui, { true })
        GlassClock.override = { [unowned self] in time }
    }

    private func open(_ line: String, rust: Bool = true, rtl: Bool = false) throws -> Screen {
        (time, told, RustHostedPage.isOn) = (0, [], rust)
        let source = line.hasPrefix("meta") ? line : "state at = 1\nZStack { \(line) }.frame(width: 320, height: 100).background(.background)"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: Self.size, state: [:], rightToLeft: rtl)
        screen.clock.uptime = { [unowned self] in self.time }
        screen.painter.glass.keyWindow = { true }
        screen.hear { [unowned self] name, values in self.told.append(([name] + values.map(\.text)).joined(separator: " ")) }
        return screen
    }

    private func shot(_ screen: Screen, _ scale: Double = 1, after pause: Double = 0) throws -> Data {
        time += pause
        return try captureData(Self.size, scale) { screen.frame(Self.size, scale: $0, time: self.time) }
    }

    private func film(_ line: String, rust: Bool, _ scale: Double, rtl: Bool) throws -> [Data] {
        if !rust && RustHostedPage.rustOnly {
            let frame = try reference.next(name)
            told = try XCTUnwrap(frame.events)
            return try XCTUnwrap(frame.film)
        }
        let screen = try open(line, rust: rust, rtl: rtl), y = line.hasPrefix("Step") ? 60.0 : 50.0
        let from = CGPoint(x: 160, y: y), to = CGPoint(x: 236, y: y)
        var shots = [try shot(screen, scale)]
        func watch(_ pauses: Double...) throws { for pause in pauses { shots.append(try shot(screen, scale, after: pause)) } }
        screen.down(from, button: 0, clicks: 1, modifiers: 0)
        try watch(0, 0.1, 0.4)
        screen.move(to, held: true)
        try watch(0.05, 0.4)
        screen.up(to, button: 0, clicks: 1, modifiers: 0)
        try watch(0, 0.1, 0.1, 0.3, 0.8)
        screen.runtime.set("at", .int(0))
        try watch(0, 0.1, 0.8)
        XCTAssertEqual(screen.drawsRustPage, rust, screen.hostedRefusal?.reason ?? "")
        return shots
    }

    func testSegmentsAndStepsAreDrawnByRustAsBySwift() throws {
        for line in Self.pages {
            for (scale, rtl, isFlat) in [(1.0, false, false), (1.25, false, false), (2, true, false), (1, false, true)] {
                GlassSetting.systemReducesTransparency = isFlat
                let swift = try film(line, rust: false, scale, rtl: rtl), said = told
                let rust = try film(line, rust: true, scale, rtl: rtl)
                XCTAssertEqual(rust.count, swift.count)
                XCTAssertEqual(zip(swift, rust).enumerated().filter { $1.0 != $1.1 }.map(\.offset), [], "\(line) \(scale) \(rtl) \(isFlat)")
                XCTAssertGreaterThan(Set(swift).count, 3)
                XCTAssertEqual(told, said)
                XCTAssertEqual(told.count, 1)
            }
        }
    }

    func testAPickThatWaitsReachesTheAppOnceWhenThePageCloses() throws {
        for waits in [0.1, 1] {
            let screen = try open(Self.pages[2]), point = CGPoint(x: 236, y: 60)
            _ = try shot(screen)
            screen.down(point, button: 0, clicks: 1, modifiers: 0)
            _ = try shot(screen, after: 0.05)
            screen.up(point, button: 0, clicks: 1, modifiers: 0)
            _ = try shot(screen, after: waits)
            XCTAssertTrue(screen.drawsRustPage, screen.hostedRefusal?.reason ?? "")
            XCTAssertEqual(told.count, waits < 0.42 ? 0 : 1)
            screen.reportSteps()
            screen.reportSteps()
            _ = try shot(screen, after: 1)
            XCTAssertEqual(told, ["pick 3"])
        }
    }

    #if os(Linux)
    func testAThumbThatRisesWithoutGlassIsDrawnOnce() throws {
        GlassSetting.requested = .flat
        setenv("LOOM_GLASS", "flat", 1)
        defer { unsetenv("LOOM_GLASS") }
        for line in Self.pages.suffix(2) {
            let swift = try film(line, rust: false, 1.25, rtl: false), rust = try film(line, rust: true, 1.25, rtl: false)
            XCTAssertEqual(zip(swift, rust).enumerated().filter { $1.0 != $1.1 }.map(\.offset), [], line)
        }
    }

    func testAClickOnATabReachesTheApp() throws {
        setenv("TG_RUST_UI_TABS", "1", 1)
        defer { unsetenv("TG_RUST_UI_TABS") }
        let screen = try open(Self.bar), point = CGPoint(x: 200, y: 20)
        _ = try shot(screen)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        _ = try shot(screen, after: 0.05)
        screen.up(point, button: 0, clicks: 1, modifiers: 0)
        _ = try shot(screen, after: 1)
        XCTAssertTrue(screen.drawsRustPage, screen.hostedRefusal?.reason ?? "")
        XCTAssertEqual(told, ["pick 2"])
    }
    #endif
}
#endif
