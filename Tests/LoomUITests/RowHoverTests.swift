#if DEBUG && os(macOS)
import AppKit
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class RowHoverTests: RustPageTestCase {
    private static let looks = ["", ".hoverColor(\"#ff0000\")"]

    override func setUp() {
        super.setUp()
        let isActive = LoomView.appIsActive
        LoomView.appIsActive = { true }
        addTeardownBlock { LoomView.appIsActive = isActive }
    }

    private func heard(look: String, isRust: Bool, _ play: (Hand) throws -> Void) throws -> [String] {
        let source = """
        state count = 60
        ScrollView { List(spacing: 0) { for i in range(count) key i {
        Rect().fill("#204060").frame(height: 40).fillWidth()\(look).onTap { count = 2 }.onHover { emit("hover", i, hovering) }
        } } }.fillWidth().fillHeight()
        """
        var calls: [String] = []
        _ = try playInEngine(isRust: isRust, source, size: CGSize(width: 200, height: 300)) { hand in
            hand.view.tracksPointerInActiveApp = true
            hand.view.onEmit = { _, arguments in calls.append(arguments.map(\.text).joined(separator: " ")) }
            try play(hand)
        }
        return calls
    }

    private func scroll(_ hand: Hand, by steps: [Int32]) {
        let place = CGPoint(x: 100, y: 100), sign: Int32 = LoomView.isScrollInverted ? -1 : 1
        for (dy, phase) in [(Int32(0), CGScrollPhase.began)] + steps.map({ ($0, .changed) }) + [(0, .ended)] {
            hand.view.scrollWheel(with: wheel(dy: sign * dy, phase: Int64(phase.rawValue), at: ProcessInfo.processInfo.systemUptime), at: place)
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        }
    }

    private func check(_ rows: [Int]? = nil, _ play: (Hand) throws -> Void, line: UInt = #line) throws {
        for look in Self.looks {
            for isRust in [false, true] {
                let calls = try heard(look: look, isRust: isRust, play), engine = "\(isRust ? "Rust" : "Swift") \(look)"
                let entered = calls.filter { $0.hasSuffix("true") }.compactMap { $0.split(separator: " ").first.flatMap { Int($0) } }
                XCTAssertEqual(calls, Array(entered.flatMap { ["\($0) true", "\($0) false"] }.dropLast()), engine, line: line)
                if let rows { XCTAssertEqual(entered, rows, engine, line: line) } else { XCTAssertGreaterThan(entered.count, 2, "\(engine): \(calls)", line: line) }
            }
        }
    }

    func testRowsThatScrollUnderARestingPointerHearIt() throws {
        try check { hand in
            try hand.send(.mouseMoved, 100, 100)
            scroll(hand, by: [40, 40, -40])
        }
    }

    func testTheRowUnderThePointerAfterAScrollHearsTheNextScroll() throws {
        try check { hand in
            scroll(hand, by: [40, 40])
            try hand.send(.mouseMoved, 100, 100)
            scroll(hand, by: [40])
            try hand.send(.mouseMoved, 100, 1)
        }
    }

    func testARowThatIsRemovedUnderThePointerHearsIt() throws {
        try check([5, 0]) { hand in
            try hand.send(.mouseMoved, 100, 220)
            try hand.send(.leftMouseDown, 100, 220)
            try hand.send(.leftMouseUp, 100, 220)
            try hand.look("removed")
            try hand.send(.mouseMoved, 100, 20)
        }
    }
}
#endif
