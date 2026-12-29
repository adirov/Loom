#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import LoomUI
import XCTest

final class RustHostedPicksTests: XCTestCase {
    private var reference = HostedFrames(), time = 0.0, told: [String] = [], app: LoomView?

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
        keepGlass()
        (GlassSetting.requested, GlassSetting.supported) = (.gpui, { true })
        GlassClock.override = { [unowned self] in time }
        hold(LoomTabGroup.now, { [unowned self] in time }) { LoomTabGroup.now = $0 }
        hold(LoomTabGroup.eventTime, { [unowned self] in time }) { LoomTabGroup.eventTime = $0 }
        hold(LoomTabGroup.lensEnabled, LoomTabGroup.lensEnabled) { LoomTabGroup.lensEnabled = $0 }
        hold(LoomTabGroup.reduceMotion, LoomTabGroup.reduceMotion) { LoomTabGroup.reduceMotion = $0 }
    }

    private func open(_ line: String, rust: Bool = true, rtl: Bool = false) throws -> Screen {
        (time, told, RustHostedPage.isOn) = (0, [], rust)
        let source = line.hasPrefix("meta") ? line : "state at = 1\nZStack { \(line) }.frame(width: 320, height: 100).background(.background)"
        let size = line.contains("width: 440") ? CGSize(width: 440, height: 100) : CGSize(width: 320, height: 100)
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rtl)
        screen.host = app
        screen.clock.uptime = { [unowned self] in self.time }
        screen.painter.glass.keyWindow = { true }
        screen.hear { [unowned self] name, values in self.told.append(([name] + values.map(\.text)).joined(separator: " ")) }
        return screen
    }

    private func shot(_ screen: Screen, _ scale: Double = 1, after pause: Double = 0, step: @escaping (Int) -> Bool = { _ in false }) throws -> Data {
        time += pause
        defer { XCTAssertEqual(screen.drawsRustPage, RustHostedPage.isOn, screen.hostedRefusal?.reason ?? "") }
        return try captureData(screen.size, scale, frame: { screen.frame(screen.size, scale: $0, time: self.time) }, step: step)
    }

    private func film(_ line: String, rust: Bool, _ scale: Double, rtl: Bool, ending: Double? = nil) throws -> [Data] {
        if !rust && RustHostedPage.rustOnly {
            let frame = try reference.next(name)
            told = try XCTUnwrap(frame.events)
            return try XCTUnwrap(frame.film)
        }
        if ending == nil, TabLensTests.departures.contains(line) { return try [0, 0.1, 0.8, 501].flatMap { try film(line, rust: rust, scale, rtl: rtl, ending: $0) } }
        let screen = try open(line, rust: rust, rtl: rtl), y = line.hasPrefix("Step") ? 60.0 : 50.0
        let from = CGPoint(x: 160, y: y), to = CGPoint(x: 236, y: y)
        var steps: [(pause: Double, act: () -> Void)] = [(0, {}), (0, { screen.down(from, button: 0, clicks: 1, modifiers: 0) }), (0.1, {}), (0.4, {})]
        steps += [(0.05, { screen.move(to, held: true) }), (0.4, {}), (0, { screen.up(to, button: 0, clicks: 1, modifiers: 0) })]
        steps += ending.map { [($0, {})] } ?? [0.1, 0.1, 0.3, 0.8].map { ($0, {}) }
        func act(_ at: Int) -> Bool {
            steps[at].act()
            time += steps[at].pause
            return true
        }
        var shots = try ending == nil ? steps.indices.map { _ = act($0); return try shot(screen, scale) } : [shot(screen, scale) { $0 < steps.count && act($0) }]
        if let log = screen.runtime.value(of: "log")?.asString {
            XCTAssertFalse(log.isEmpty)
            told.append(log)
        } else {
            screen.runtime.set("at", .int(0))
            shots += try [0, 0.1, 0.8].map { try shot(screen, scale, after: $0) }
        }
        return shots
    }

    func testSegmentsAndStepsAreDrawnByRustAsBySwift() throws {
        let view = LoomView(document: try LoomCompiler.compile(TabLensTests.comparisonBars[0]), trust: .app), lens = LoomTabGroup.lensEnabled
        let looks: [(Double, Bool, Bool, app: (lens: Bool, still: Bool)?)] = [(1, false, false, nil), (1.25, false, false, nil), (2, true, false, nil), (1, false, true, nil), (1, false, false, (false, false)), (1, false, false, (true, true))]
        for line in Self.pages + (RustHostedPage.rustOnly ? [] : TabLensTests.comparisonBars) {
            for (scale, rtl, isFlat, wish) in looks.prefix(RustHostedPage.rustOnly ? 4 : 6) {
                GlassSetting.systemReducesTransparency = isFlat
                app = wish == nil ? nil : view
                LoomTabGroup.lensEnabled = wish.map { wish in { wish.lens } } ?? lens
                LoomTabGroup.reduceMotion = { wish?.still == true }
                let swift = try film(line, rust: false, scale, rtl: rtl), said = told
                let rust = try film(line, rust: true, scale, rtl: rtl)
                XCTAssertEqual(rust.count, swift.count)
                XCTAssertEqual(zip(swift, rust).enumerated().filter { $1.0 != $1.1 }.map(\.offset), [], "\(line) \(scale) \(rtl) \(isFlat) \(String(describing: wish))")
                XCTAssertGreaterThan(Set(swift).count, wish?.still == true ? 1 : 3)
                XCTAssertEqual(told, said)
                XCTAssertEqual(told.count, 1)
            }
        }
    }

    private func tap(_ source: String, at point: CGPoint, wait: Double) throws -> Screen {
        let screen = try open(source)
        _ = try shot(screen)
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        _ = try shot(screen, after: 0.05)
        screen.up(point, button: 0, clicks: 1, modifiers: 0)
        _ = try shot(screen, after: wait)
        return screen
    }

    func testAPickThatWaitsReachesTheAppOnceWhenThePageCloses() throws {
        for waits in [0.1, 1] {
            let screen = try tap(Self.pages[2], at: CGPoint(x: 236, y: 60), wait: waits)
            XCTAssertEqual(told.count, waits < 0.42 ? 0 : 1)
            screen.reportSteps()
            screen.reportSteps()
            _ = try shot(screen, after: 1)
            XCTAssertEqual(told, ["pick 3"])
        }
    }

    #if os(Linux)
    func testAThumbThatRisesWithoutGlassIsDrawnOnce() throws {
        if ProcessInfo.processInfo.environment["LOOM_GLASS"] != "flat" {
            let child = Process()
            child.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
            child.arguments = ["LoomDesktopTests.RustHostedPicksTests/\(#function.dropLast(2))"]
            child.environment = ProcessInfo.processInfo.environment.merging(["LOOM_GLASS": "flat"]) { $1 }
            try child.run()
            child.waitUntilExit()
            return XCTAssertEqual(child.terminationStatus, 0)
        }
        GlassSetting.requested = .flat
        for line in Self.pages.suffix(2) + (RustHostedPage.rustOnly ? [] : TabLensTests.departures) {
            let swift = try film(line, rust: false, 1.25, rtl: false), rust = try film(line, rust: true, 1.25, rtl: false)
            XCTAssertEqual(zip(swift, rust).enumerated().filter { $1.0 != $1.1 }.map(\.offset), [], line)
        }
    }

    func testAClickOnATabReachesTheApp() throws {
        _ = try tap(Self.bar, at: CGPoint(x: 200, y: 20), wait: 1)
        XCTAssertEqual(told, ["pick 2"])
    }
    #endif
}
#endif
