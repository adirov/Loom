@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class VerticalSliderTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 60, height: 100) }
    private var values: [Double] = []

    private func open(_ body: String, value: Double) throws -> Screen {
        let screen = try open("state v = \(value)\n\(body)")
        values = []
        screen.hear { _, arguments in self.values += arguments.compactMap(\.asDouble) }
        return screen
    }

    private func check(_ expected: [Double], line: UInt = #line) {
        XCTAssertEqual(values.count, expected.count, "\(values)", line: line)
        for (value, wanted) in zip(values, expected) { XCTAssertEqual(value, wanted, accuracy: 1e-9, line: line) }
    }

    private func point(_ y: Double, x: Double = 15) -> CGPoint { CGPoint(x: x, y: y) }

    private let frame = ".padding(h: 6, v: 11).frame(width: 30, height: 100)"

    func testTheKnobMovesByAsMuchAsThePointerThatHoldsIt() throws {
        for (value, change) in [("value: $v", ""), ("v", "v = newValue; ")] {
            let screen = try open("HStack(spacing: 0) { Slider(\(value), min: 0, max: 10, step: 1, vertical: true)\(frame).onChange { \(change)emit(\"v\", newValue) }; Spacer() }", value: 5)
            screen.down(point(45), button: 0, clicks: 1, modifiers: 0)
            check([])
            screen.move(point(30), held: true)
            screen.move(point(27, x: 50), held: true)
            check([7.5, 8])
            screen.up(point(27), button: 0, clicks: 1, modifiers: 0)
            check([7.5, 8])
        }
    }

    func testAPointerOrWheelThatOnlyGoesSidewaysLeavesTheValueAlone() throws {
        let screen = try open("HStack(spacing: 0) { Slider(value: $v, min: 0, max: 100, vertical: true)\(frame).onChange { emit(\"v\", newValue) }; Spacer() }", value: 29)
        screen.down(point(63), button: 0, clicks: 1, modifiers: 0)
        screen.move(point(63, x: 20), held: true)
        screen.up(point(63, x: 20), button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(screen.scroll(point(63), dx: -20, dy: 0, precise: true))
        check([])
    }

    func testAClickBesideTheKnobLandsOnReleaseOnAStepFromTheTop() throws {
        let screen = try open("HStack(spacing: 0) { Slider(value: $v, min: 0, max: 10, step: 4, vertical: true)\(frame).onChange { emit(\"v\", newValue) }; Spacer() }", value: 10)
        screen.down(point(75), button: 0, clicks: 1, modifiers: 0)
        screen.move(point(60), held: true)
        screen.up(point(60, x: 45), button: 0, clicks: 1, modifiers: 0)
        check([])
        screen.click(point(75))
        check([2])
    }

    func testAClickBetweenTwoStepsTakesTheOneMacOSTakes() throws {
        let screen = try open("HStack(spacing: 0) { Slider(value: $v, min: 0, max: 10, step: 1, vertical: true)\(frame).onChange { emit(\"v\", newValue) }; Spacer() }", value: 0)
        screen.click(point(41))
        check([7])
    }

    func testArrowsStepFromTheValueLeftByTheWheel() throws {
        let screen = try open("""
        HStack(spacing: 0) {
            Slider(v, step: 0.1, vertical: true)\(frame).onChange { v = newValue; emit("v", newValue) }
            Spacer()
        }
        """, value: 0.5)
        func press(_ keys: String...) {
            for key in keys {
                screen.frame(size, scale: 1, time: 0)
                screen.key(key, modifiers: 0)
            }
        }
        XCTAssertTrue(screen.scroll(point(80), dx: 0, dy: 3, precise: true))
        press("tab", "up", "down")
        screen.change(0) { $0.set("v", .double(0.7)) }
        press("up", "up", "up", "up")
        check([0.55, 0.65, 0.55, 0.8, 0.9, 1])
    }

    func testTheWheelMovesTheSliderAndNotThePageUnderIt() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0, alignment: .leading) {
            Slider(v, min: 0, max: 10, vertical: true)\(frame).onChange { v = newValue; emit("v", newValue) }
            Rect().frame(width: 60, height: 300)
        } }
        """, value: 5)
        XCTAssertFalse(screen.scrolls(at: point(80)))
        XCTAssertTrue(screen.scroll(point(80), dx: 0, dy: 6, precise: true))
        XCTAssertTrue(screen.scroll(point(80), dx: 0, dy: -120, precise: false))
        check([6, 5.5])
        XCTAssertEqual(screen.runtime.root.scrollOffset.y, 0)
        XCTAssertTrue(screen.scroll(point(80, x: 45), dx: 0, dy: -20, precise: true))
        XCTAssertEqual(screen.runtime.root.scrollOffset.y, 20)
        check([6, 5.5])
    }
}
