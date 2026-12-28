#if os(Linux) || os(Windows)
@testable import LoomRenderer
import LoomCore
import XCTest

final class RustHostedCursorTests: ScreenTestCase {
    private func shapes(_ source: String, inRust: Bool) throws -> [String] {
        let wasOn = RustHostedPage.isOn
        defer { RustHostedPage.isOn = wasOn }
        RustHostedPage.isOn = inRust
        let screen = try open("state changed = false\n" + source)
        func shown() -> String {
            time += 1
            screen.frame(size, scale: 1, time: time)
            XCTAssertEqual(screen.drawsRustPage, inRust, source)
            return (screen.shownCursor ?? nil).map(String.init) ?? "-"
        }
        var line: [String] = []
        for y in stride(from: 5.0, to: 200, by: 10) {
            for x in [10.0, 60, 150] {
                screen.move(CGPoint(x: x, y: y), held: false)
                line.append(shown())
            }
        }
        for y in [10.0, 30] {
            screen.show(["changed": .bool(false)])
            screen.move(CGPoint(x: 20, y: y), held: false)
            line.append(shown())
            screen.show(["changed": .bool(true)])
            line.append(shown())
        }
        screen.down(CGPoint(x: 20, y: 30), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 150, y: 150), held: true)
        line.append(shown())
        screen.up(CGPoint(x: 150, y: 150), button: 0, clicks: 1, modifiers: 0)
        line.append(shown())
        return line
    }

    func testThePointerHasTheShapeOfSwift() throws {
        prepareDesktopText()
        let button = #"Rect().frame(width: 100, height: 40).cursor("pointingHand").onTap {}"#
        for source in [
            #"VStack(alignment: .leading, spacing: 0) { Text("Readable text").selectable().frame(height: 20); \#(button) }.cursor("crosshair")"#,
            #"VStack(alignment: .leading, spacing: 0) { Text { Span("Go "); Span("somewhere").link("https://telegram.org") }.font(size: 16).frame(height: 40); \#(button) }"#,
            #"VStack(alignment: .leading, spacing: 0) { Text { Span("Hidden words").spoiler() }.font(size: 16).frame(height: 40); \#(button) }"#,
            #"VStack(alignment: .leading, spacing: 0) { \#(button).tooltip("Open"); Rect().frame(width: 100, height: 40).cursor("crosshair").onHover {} }"#,
            #"VStack(alignment: .leading, spacing: 0) { Rect().frame(width: 100, height: changed ? 20 : 40).cursor("crosshair"); \#(button).busy(changed) }"#,
            #"VStack(alignment: .leading, spacing: 0) { if !changed { \#(button) }; Slider(0.5, min: 0, max: 1).frame(width: 200, height: 40).onChange {}; Rect().frame(width: 100, height: 40).cursor("iBeam") }"#,
            #"VStack(alignment: .leading, spacing: 0) { StepSlider(value: 1, steps: ["S", "M", "L"]).frame(width: 200, height: 60).disabled(changed).onChange {}; \#(button) }"#,
            ##"VStack(alignment: .leading, spacing: 0) { ChartPreview(type: .line, series: [["id": "y", "name": "Joined", "color": "#34C759", "values": [10.0, 50.0, 20.0, 30.0]]], x: [1704067200.0, 1704153600.0, 1704240000.0, 1704326400.0], range: [0.2, 0.8], visible: ["y"]).frame(width: 200, height: 48).busy(changed); \##(button) }"##,
        ] {
            XCTAssertEqual(try shapes(source, inRust: true), try shapes(source, inRust: false), source)
        }
    }
}
#endif
