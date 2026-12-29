@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class GlassWaveTests: XCTestCase {
    private final class Stage: PaintStage {
        init(_ source: String) throws { try super.init(source, CGSize(width: 400, height: 200), paper: .clear) }
        func nextFrame(at time: Double) -> Double? { frame(time) }
    }

    private let main = TestRenderWindow(0), call = TestRenderWindow(1)

    private func openTwoWindows() {
        let kept = (Desktop.windows, Desktop.window, Desktop.main.screen, RenderWindows.isAppActive, Screen.isWindowActive, GlassHost.capturing)
        addTeardownBlock { (Desktop.windows, Desktop.window, Desktop.main.screen, RenderWindows.isAppActive, Screen.isWindowActive, GlassHost.capturing) = kept }
        GlassHost.capturing = false
        Desktop.windows = [0: Desktop.main, 1: HostWindow(id: 1)]
        RenderWindows.all = [main, call]
    }

    private func spec(_ fields: [String: Value]) -> LoomGlassWaveSpec { LoomGlassWaveSpec(.record(fields)) }

    private func wake(of window: TestRenderWindow, at time: Double) -> Double? {
        window.wake = nil
        Desktop.window = window === main ? Desktop.main : Desktop.windows[1] ?? Desktop.main
        RenderWindows.current = window
        frame(400, 100, 1, time)
        return window.wake
    }

    func testABarMovesWhileAnyWindowOfTheAppHasTheFocus() throws {
        openTwoWindows()
        main.screen = try Screen(document: LoomCompiler.compile("GlassWave(level: 1, seed: 7)"), title: "", size: CGSize(width: 400, height: 100), state: [:])
        Desktop.main.screen = main.screen
        RenderWindows.isAppActive = { false }
        XCTAssertNil(wake(of: main, at: 1), "no window has the focus")
        RenderWindows.isAppActive = { true }
        XCTAssertEqual(wake(of: main, at: 2), 1.0 / 60, "the other window has the focus")
        RenderWindows.isAppActive = { false }
        XCTAssertNil(wake(of: main, at: 3), "another app has the focus")
        Desktop.windows[1] = nil
        RenderWindows.all = [main]
        Screen.isWindowActive = { false }
        XCTAssertNil(wake(of: main, at: 4), "the only window does not have the focus")
        Screen.isWindowActive = { true }
        XCTAssertEqual(wake(of: main, at: 5), 1.0 / 60)
    }

    func testAWindowBehindIsDrawnAgainWhenTheAppComesBack() {
        openTwoWindows()
        RenderWindows.isAppActive = { false }
        _ = wake(of: main, at: 1)
        RenderWindows.isAppActive = { true }
        _ = wake(of: call, at: 2)
        XCTAssertEqual([main.redraws, call.redraws], [1, 0])
        _ = wake(of: call, at: 3)
        _ = wake(of: main, at: 4)
        XCTAssertEqual([main.redraws, call.redraws], [1, 0], "the focus stayed in the app")
        RenderWindows.isAppActive = { false }
        _ = wake(of: main, at: 5)
        XCTAssertEqual([main.redraws, call.redraws], [1, 0], "nothing is drawn for an app that rests")
        RenderWindows.isAppActive = { true }
        _ = wake(of: main, at: 6)
        XCTAssertEqual([main.redraws, call.redraws], [1, 1])
    }

    func testABarMovesOnlyInAnActiveApp() {
        let ends = [Ink(0, 0, 0), Ink(1, 1, 1)], bar = GlassWave(spec(["seed": .int(7)]))
        bar.update(1, ends, active: false, still: false, at: 0)
        XCTAssertFalse(bar.isMoving)
        bar.update(1, ends, active: true, still: false, at: 1)
        XCTAssertTrue(bar.isMoving)
        bar.update(1, ends, active: true, still: false, at: 9)
        XCTAssertTrue(bar.isMoving)
        bar.update(1, ends, active: false, still: false, at: 10)
        XCTAssertFalse(bar.isMoving)
    }

    func testAFlatOrStillBarRests() {
        for fields in [["flat": Value.bool(true)], ["animated": Value.bool(false)]] {
            let bar = GlassWave(spec(fields))
            bar.update(1, [Ink(0, 0, 0), Ink(1, 1, 1)], active: true, still: false, at: 0)
            XCTAssertFalse(bar.isMoving)
        }
    }

    func testReducedMotionStopsTheWaveAndTheColorFade() {
        let black = Ink(0, 0, 0), white = Ink(1, 1, 1)
        for fields in [["seed": Value.int(7)], ["seed": Value.int(7), "disc": Value.int(40)]] {
            let wave = GlassWave(spec(fields))
            wave.update(1, [black, black], active: true, still: false, at: 0)
            XCTAssertTrue(wave.isMoving)
            wave.update(1, [white, white], active: true, still: true, at: 1)
            XCTAssertFalse(wave.isMoving)
            XCTAssertEqual(wave.colors.shown, [white, white])
        }
    }

    func testADiscRestsAfterItsRingsAreBack() throws {
        let stage = try Stage("""
        state on = false
        GlassWave(level: 1, animated: on, disc: 40, seed: 7)
        """)
        XCTAssertNil(stage.nextFrame(at: 0))
        stage.set("on", .bool(true))
        for i in 0..<30 { XCTAssertNotNil(stage.nextFrame(at: Double(i) / 60)) }
        stage.set("on", .bool(false))
        XCTAssertNotNil(stage.nextFrame(at: 0.5))
        var next: Double? = 0
        for i in 31..<45 { next = stage.nextFrame(at: Double(i) / 60) }
        XCTAssertNil(next)
    }

    func testAWaveWithoutRoomAsksForNoFrames() throws {
        for width in [0, 40] {
            let stage = try Stage("ZStack { GlassWave(level: 1, disc: 40).frame(width: \(width), height: 40) }")
            for time in [0.0, 1] { XCTAssertEqual(stage.nextFrame(at: time) == nil, width == 0, "\(width)") }
        }
    }

    func testABarAFlatBarAndADiscAreDrawn() throws {
        func shot(_ source: String) throws -> Data {
            return try pictureData("ZStack { \(source) }", CGSize(width: 120, height: 120))
        }
        let pictures = try ["", "GlassWave(seed: 7)", "GlassWave(flat: true, seed: 7)", "GlassWave(seed: 7, disc: 40)"].map {
            try shot($0.isEmpty ? "Spacer()" : $0 + ".frame(width: 100, height: 100)")
        }
        XCTAssertEqual(Set(pictures).count, pictures.count)
    }

    func testAColorChangeFadesAndThenRests() {
        let wave = GlassWave(spec(["animated": .bool(false), "seed": .int(7)])), black = Ink(0, 0, 0), white = Ink(1, 1, 1)
        wave.update(0, [black, black], active: true, still: false, at: 0)
        XCTAssertFalse(wave.isMoving)
        wave.update(0, [white, white], active: true, still: false, at: 1)
        XCTAssertTrue(wave.isMoving)
        XCTAssertEqual(wave.colors.shown[0].r, 0)
        for time in [1.03, 1.06, 1.09, 1.12, 1.15] { wave.update(0, [white, white], active: true, still: false, at: time) }
        XCTAssertTrue(wave.isMoving)
        XCTAssertEqual(wave.colors.shown[0].r, 0.5, accuracy: 1e-9)
        wave.update(0, [white, white], active: true, still: false, at: 9)
        XCTAssertEqual(wave.colors.shown[0].r, 2.0 / 3, accuracy: 1e-9, "a late frame counts for 50 ms")
        for time in [9.05, 9.11, 9.2] { wave.update(0, [white, white], active: true, still: false, at: time) }
        XCTAssertFalse(wave.isMoving)
        XCTAssertEqual(wave.colors.shown, [white, white])
    }

    func testCrestsJoinTheEndsOfTheBar() throws {
        let spec = spec(["seed": .int(7)])
        var model = LoomGlassWaveModel(crests: 3, seed: 7)
        model.setLevel(1)
        for _ in 0..<40 { model.advance(by: 1.0 / 60) }
        let values = model.parameters(width: 400, spec: spec)
        let bounds = CGRect(x: 0, y: 0, width: 400, height: 100)
        for shape in 0..<3 {
            let (arcs, ink) = try XCTUnwrap(GlassWave.crest(values, shape, in: bounds, spec: spec))
            XCTAssertEqual(arcs.count, 5)
            XCTAssertEqual(arcs[0].start.0, 17.5, accuracy: 0.001)
            XCTAssertEqual(arcs[0].start.1, 35, accuracy: 0.001)
            XCTAssertEqual(arcs[4].end.0, 382.5, accuracy: 0.001)
            XCTAssertEqual(arcs[4].end.1, 35, accuracy: 0.001)
            for (a, b) in zip(arcs, arcs.dropFirst()) {
                XCTAssertEqual(a.end.0, b.start.0)
                XCTAssertEqual(a.end.1, b.start.1)
            }
            XCTAssertEqual(ink.opacity, LoomGlassWaveRuntimePlan.barAlphas[shape])
        }
        XCTAssertNil(GlassWave.crest(Array(values.dropLast()), 0, in: bounds, spec: spec))
        XCTAssertNil(GlassWave.crest(values, 3, in: bounds, spec: spec))
    }

    private func render(_ source: String, width: Int, height: Int, wait: Double = 0) throws -> TestPNG.Picture {
        let folder = try temporaryFolder()
        let page = folder.appendingPathComponent("wave.loom"), picture = folder.appendingPathComponent("wave.png")
        try Data(source.utf8).write(to: page)
        let options = try Options([page.path, "--size", "\(width)x\(height)", "--scale", "1", "--wait", "\(wait)", "--shot", picture.path])
        XCTAssertTrue(try Desktop.run(Screen(options), options))
        return try XCTUnwrap(TestPNG.decode(try Data(contentsOf: picture)))
    }

    func testDiscRespectsCrestsAndComputesExactCubicHorizontalBounds() throws {
        let one = try render("ZStack { GlassWave(level: 1.5, animated: false, disc: 40, crests: 1, colors: [\"#FF3B30\", \"#0A84FF\"], seed: 7).frame(width: 40, height: 40) }.frame(width: 100, height: 100).background(\"#FFFFFF\")", width: 100, height: 100)
        let three = try render("ZStack { GlassWave(level: 1.5, animated: false, disc: 40, crests: 3, colors: [\"#FF3B30\", \"#0A84FF\"], seed: 7).frame(width: 40, height: 40) }.frame(width: 100, height: 100).background(\"#FFFFFF\")", width: 100, height: 100)
        XCTAssertNotEqual(one.rgba, three.rgba)
        let knots: [Float] = [1, -1, 1, 1, 0.5, 1, -0.5, 1, -1, 1, -1, -1, -0.5, -1, 0.5, -1]
        let ring = knots + knots + [0, 1]
        let values = ring + ring + ring + [1, 0.5]
        let bounds = CGRect(x: 0, y: 0, width: 20, height: 20)
        let (arcs, ink) = try XCTUnwrap(GlassWave.crest(values, 2, in: bounds, spec: spec(["disc": .int(40)])))
        XCTAssertEqual(arcs.count, 8)
        XCTAssertLessThan(ink.low, 10)
        XCTAssertGreaterThan(ink.high, 10)
        XCTAssertEqual(ink.low, 9 - 0.75 / sqrt(17.0), accuracy: 1e-12)
        XCTAssertEqual(ink.high, 11 + 0.75 / sqrt(17.0), accuracy: 1e-12)
    }

    func testHalfOpacityMatchesHalfOfOpaqueWaveAndTurnsGradient() throws {
        let opaque = try render("GlassWave(level: 1.5, animated: false, colors: [\"#FF3B30\", \"#0A84FF\"], seed: 7).frame(width: 220, height: 80).background(\"#FFFFFF\")", width: 220, height: 80)
        let half = try render("ZStack { GlassWave(level: 1.5, animated: false, colors: [\"#FF3B30\", \"#0A84FF\"], seed: 7).frame(width: 220, height: 80).opacity(0.5) }.frame(width: 220, height: 80).background(\"#FFFFFF\")", width: 220, height: 80)
        for y in 2..<78 {
            let a = opaque.rgb(110, y), b = half.rgb(110, y)
            XCTAssertLessThanOrEqual(abs(b.r - (a.r + 255) / 2), 2)
            XCTAssertLessThanOrEqual(abs(b.g - (a.g + 255) / 2), 2)
            XCTAssertLessThanOrEqual(abs(b.b - (a.b + 255) / 2), 2)
        }
        let turned = try render("ZStack { GlassWave(level: 1.5, animated: false, colors: [\"#FF3B30\", \"#0A84FF\"], seed: 7).frame(width: 150, height: 70).rotation(90) }.frame(width: 180, height: 180).background(\"#FFFFFF\")", width: 180, height: 180)
        let top = turned.rgb(105, 30), bottom = turned.rgb(105, 150)
        XCTAssertGreaterThan(top.r, bottom.r + 40)
        XCTAssertGreaterThan(bottom.b, top.b + 40)
    }
}
