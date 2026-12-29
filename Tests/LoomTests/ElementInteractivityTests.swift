import LoomCompiler
import LoomCore
import XCTest

final class ElementInteractivityTests: XCTestCase {
    private func isInteractive(_ view: String) throws -> Bool {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state v = 0.5
        state on = false
        state pick = 0
        state shown = ["a"]
        state range = [0.0, 1.0]
        state days = [1.0, 2.0]
        state lines = [["id": "a", "name": "A", "values": [1.0, 2.0]]]
        VStack { \(view) }
        """), trust: .app)
        return try XCTUnwrap(runtime.root.children.first).isInteractive
    }

    func testAViewIsInteractiveWhenItHasSomethingToDo() throws {
        let handlers = ["", ".onTap { on = true }", ".onChange { on = true }", ".onLongPress { on = true }"]
        let always = [true, true, true, true], never = [false, false, false, false], onlyTap = [false, true, false, false]
        let table: [(view: String, enabled: [Bool], disabled: [Bool])] = [
            ("Rect()", [false, true, false, true], onlyTap),
            ("Button(\"Go\")", always, never),
            ("Toggle(value: on)", [false, true, true, false], onlyTap),
            ("Toggle($on)", always, onlyTap),
            ("Slider(v)", [false, false, true, false], never),
            ("Slider(value: $v)", always, onlyTap),
            ("StepSlider(value: pick, steps: [\"a\", \"b\"])", [false, false, true, false], never),
            ("Segments(titles: [\"a\", \"b\"], selected: 0)", always, never),
            ("PieChart([[\"value\": 1]])", always, onlyTap),
            ("Chart(type: .line, series: lines, x: days)", always, never),
            ("ChartPreview(type: .line, series: lines, x: days, range: $range)", always, never),
            ("ChartLegend(series: lines, visible: $shown)", always, never),
        ]
        for (view, enabled, disabled) in table {
            XCTAssertEqual(try handlers.map { try isInteractive(view + $0) }, enabled, view)
            XCTAssertEqual(try handlers.map { try isInteractive(view + $0 + ".disabled(true)") }, disabled, view)
        }
    }
}
