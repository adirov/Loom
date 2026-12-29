@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PressDimmingTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    private let point = CGPoint(x: 100, y: 50)

    private func pressed(_ modifiers: String, reducesMotion: Bool = false) throws -> Double {
        let screen = try open("ZStack { Image(\"face\").frame(width: 100, height: 40) }.fillWidth().fillHeight()\(modifiers).onTap {}")
        var alphas: [Double] = []
        LoomStandardLibrary.reduceMotionOverride = reducesMotion
        defer { LoomStandardLibrary.reduceMotionOverride = nil }
        screen.draw { _, canvas, _ in
            alphas.append(canvas.alpha)
            return true
        }
        screen.down(point, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
        screen.frame(size, scale: 1, time: 1)
        return try XCTUnwrap(alphas.last)
    }

    func testAPressDimsAViewWithoutItsOwnFeedback() throws {
        XCTAssertEqual(try pressed(""), 0.6, accuracy: 0.001)
        XCTAssertEqual(try pressed(".pressOpacity(0.3)"), 0.3, accuracy: 0.001)
    }

    func testAViewWithAStateColorDoesNotDim() throws {
        for modifiers in [".hoverColor(.highlight)", ".pressColor(.highlight)", ".hoverColor(.highlight).pressOpacity(0.3)", ".pressColor(\"#00000000\")", ".pressOpacity(1)"] {
            XCTAssertEqual(try pressed(modifiers), 1, modifiers)
        }
    }

    func testInteractiveGlassDimsOnlyWhereItStaysStill() throws {
        let supported = GlassSetting.supported
        GlassSetting.supported = { true }
        defer { (GlassSetting.requested, GlassSetting.supported) = (nil, supported) }
        for backend in [GlassBackend.gpui, .flat] {
            GlassSetting.requested = backend
            for (reducesMotion, alpha) in [(false, 1.0), (true, 0.6)] {
                XCTAssertEqual(try pressed(".glass(radius: 12, interactive: true)", reducesMotion: reducesMotion), alpha, accuracy: 0.001)
                XCTAssertEqual(try pressed(".glass(radius: 12, interactive: true, look: \"baked\")", reducesMotion: reducesMotion), alpha, accuracy: 0.001)
            }
        }
    }

    func testAViewAnswersAPressLikeInLoomUI() throws {
        final class Layer {}
        for modifiers in ["", ".pressOpacity(0.3)", ".pressOpacity(1)", ".hoverColor(.highlight)", ".pressColor(.highlight)", ".ripple(.track)", ".glass(radius: 8)", ".disabled(true)",
                          ".glass(radius: 8, interactive: true)", ".glass(radius: 8, interactive: true).pressScale(0.9)", ".pressScale(0.9)", ".pressScale(1.1).pressOpacity(1)", ".pressScale(0.9).pressColor(.highlight)", ".glass(radius: 8).pressScale(0.9)"] {
            let runtime = LoomTestPage(document: try LoomCompiler.compile("ZStack { Rect()\(modifiers).onTap {}.id(\"view\") }"))
            var found: Element?
            runtime.root.forEachDescendant { if $0.style.id == "view" { found = $0 } }
            let e = try XCTUnwrap(found, modifiers), layer = Layer()
            e.renderObject = layer
            let answer: LoomPressAnswer<Layer> = LoomPressFeedback.answer(to: e, pressed: true, recolored: LoomPressFeedback.recolors(e, byDefault: false),
                                                                          hasDefaultFeedback: false, allowsScaling: true, host: nil)
            var expected = (scales: false, dims: false), presses = PressScales()
            switch answer {
            case .none: break
            case .scaleHost, .scale: expected.scales = true
            case .dim: expected.dims = true
            }
            presses.begin(e, at: 0, reducesMotion: false)
            XCTAssertEqual(presses.target != nil, expected.scales, modifiers)
            let dimsWhereGlassStaysStill = LoomGlassTouchPlan.target(e) != nil
            XCTAssertEqual(PressScales.dims(e), expected.dims || dimsWhereGlassStaysStill, modifiers)
        }
    }

    func testControlsThatShowAPressThemselvesNeitherScaleNorDim() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state on = false
        state level = 0.5
        state tab = 0
        state days = [1704067200.0, 1704153600.0]
        state series = [["id": "a", "name": "A", "values": [1.0, 5.0]]]
        state range = [0.0, 1.0]
        state visible = ["a"]
        VStack {
            Toggle(on).pressScale(0.5)
            Slider(level).pressScale(0.5)
            StepSlider(value: level, steps: ["a", "b"]).pressScale(0.5)
            Segments(titles: ["A", "B"], binding: $tab).pressScale(0.5)
            Chart(type: .line, series: series, x: days, range: $range, visible: $visible).pressScale(0.5)
            ChartPreview(type: .line, series: series, x: days, range: $range, visible: $visible).pressScale(0.5)
            ChartLegend(series: series, visible: $visible).pressScale(0.5)
            Rect().pressScale(0.5)
        }
        """))
        var scaled: [NodeKind] = [], seen: Set<NodeKind> = []
        runtime.root.forEachDescendant { e in
            guard e.style.pressScale != 1 else { return }
            var presses = PressScales()
            presses.begin(e, at: 0, reducesMotion: false)
            seen.insert(e.kind)
            if presses.target != nil { scaled.append(e.kind) }
            XCTAssertFalse(PressScales.dims(e), "\(e.kind)")
        }
        XCTAssertEqual(seen, [.toggle, .slider, .stepSlider, .segments, .chart, .chartPreview, .chartLegend, .rect])
        XCTAssertEqual(scaled, [.rect])
    }

    func testControlsAndFieldsDoNotDim() throws {
        for control in ["Toggle(value: true).onTap {}", "Slider(value: $level)", "StepSlider(value: 1, steps: [\"S\", \"M\", \"L\"]).onChange {}", "Segments(titles: [\"A\", \"B\"], binding: $step)", "TextField(\"Name\", text: $name)"] {
            let screen = try open("state level = 0.5\nstate step = 0\nstate name = \"\"\nZStack { \(control).frame(width: 160, height: 40) }.fillWidth().fillHeight()")
            let e = try XCTUnwrap(screen.hit(point, Screen.interactive)?.element, control)
            XCTAssertFalse(PressScales.dims(e), control)
        }
    }

    func testChartsDoNotDim() throws {
        let screen = try open("""
        state days = [1704067200.0, 1704153600.0, 1704240000.0]
        state series = [["id": "y0", "name": "A", "values": [1.0, 5.0, 2.0]], ["id": "y1", "name": "B", "values": [2.0, 1.0, 3.0]]]
        state range = [0.0, 1.0]
        state visible = ["y0", "y1"]
        VStack(spacing: 0) {
            Chart(type: .line, series: series, x: days, range: $range, visible: $visible).fillWidth().frame(height: 40)
            ChartPreview(type: .line, series: series, x: days, range: $range, visible: $visible).fillWidth().frame(height: 20)
            ChartLegend(series: series, visible: $visible).fillWidth()
        }
        """)
        var kinds: Set<NodeKind> = []
        for y in stride(from: 1.0, to: 100, by: 2) {
            guard let e = screen.hit(CGPoint(x: 100, y: y), Screen.interactive)?.element else { continue }
            kinds.insert(e.kind)
            XCTAssertFalse(PressScales.dims(e), "\(e.kind)")
        }
        XCTAssertEqual(kinds, [.chart, .chartPreview, .chartLegend])
    }
}
