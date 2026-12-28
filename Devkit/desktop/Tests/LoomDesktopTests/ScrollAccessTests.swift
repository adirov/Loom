@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ScrollAccessTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    override var holdsClock: Bool { true }

    private let tall = #"ScrollView { VStack(spacing: 0) { Text("First").frame(width: 100, height: 40); Rect().frame(width: 100, height: 600) } }.frame(width: 200, height: 100)"#
    private let wide = "ScrollView(.horizontal) { HStack(spacing: 0) { Rect().frame(width: 600, height: 50) } }.frame(width: 200, height: 100)"

    private func area(_ height: Int, _ modifier: String = "", width: Int = 200) -> String {
        "ScrollView { Rect().frame(width: 100, height: \(height)) }\(modifier).frame(width: \(width), height: 100)"
    }

    private func bars(_ screen: Screen) -> [Access.Node] { screen.accessNodes().filter { $0.role == .scrollBar } }

    private func offset(_ screen: Screen) -> CGFloat {
        screen.wakeForReading()
        return LoomFocusTraversal.firstScroll(in: screen.runtime.root, matches: { $0.kind.isScroll })?.scrollPosition ?? -1
    }

    private func perform(_ screen: Screen, _ action: Access.Action, value: Double = .nan, afterTurn: Bool = false, expect: CGFloat, line: UInt = #line) throws {
        let targets = bars(screen)
        if afterTurn {
            screen.perform(try XCTUnwrap(targets.first), .increment, value: .nan, text: "")
            screen.frame(size, scale: 1, time: screen.clock.now + 0.016)
        }
        screen.perform(try XCTUnwrap(targets.last), action, value: value, text: "")
        for _ in 0..<4 {
            screen.frame(size, scale: 1, time: screen.clock.now + 1)
        }
        XCTAssertEqual(offset(screen), expect, line: line)
    }

    func testAScrollAreaIsANodeWithItsPlaceItsPositionAndItsPage() throws {
        let screen = try open(tall)
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.role), [.scrollBar, .text])
        #if os(Linux) || os(Windows)
        XCTAssertEqual(nodes.allSatisfy { $0.owner is RustHostedPage }, RustHostedPage.isOn)
        XCTAssertEqual(screen.hostedPage?.holdsLists == true, RustHostedPage.isOn)
        #endif
        let bar = try XCTUnwrap(nodes.first)
        XCTAssertEqual(bar.frame, CGRect(x: 0, y: 0, width: 200, height: 100))
        XCTAssertEqual(bar.range?.value, 0)
        XCTAssertEqual(bar.range?.low, 0)
        XCTAssertEqual(bar.range?.high, 100)
        XCTAssertEqual(bar.jump, 76.0 / 540 * 100, accuracy: 0.0001)
        XCTAssertFalse(bar.horizontal)
        XCTAssertEqual(bar.allowed, [.reveal, .adjust, .edit])
        XCTAssertEqual(bar.flags & (1 << 8), 1 << 8)
    }

    func testTheNodeFollowsTheWheel() throws {
        let screen = try open(tall)
        screen.scroll(CGPoint(x: 60, y: 50), dx: 0, dy: -150, precise: true)
        screen.frame(size, scale: 1, time: 1)
        let value = bars(screen).first?.range?.value
        let moved = offset(screen)
        XCTAssertGreaterThan(moved, 0)
        XCTAssertEqual(value, Double(moved / 540 * 100).rounded())
    }

    func testAStripAnnouncesItsAxis() throws {
        let bar = try XCTUnwrap(bars(open(wide)).first)
        XCTAssertTrue(bar.horizontal)
        XCTAssertEqual(bar.jump, 176.0 / 400 * 100, accuracy: 0.0001)
        XCTAssertEqual(bar.flags & (1 << 16), 1 << 16)
    }

    func testAreasThatCannotScrollAreNotListed() throws {
        for source in [area(40), "Text(\"Only\")", area(600, ".accessibility(role: \"group\")")] {
            XCTAssertTrue(try bars(open(source)).isEmpty, source)
        }
    }

    func testAPageActionTurnsOneVisiblePageLikeTheKeyboard() throws {
        let screen = try open(tall)
        try perform(screen, .increment, expect: 76)
        XCTAssertEqual(bars(screen).first?.range?.value, 14)
        for (action, offset): (Access.Action, CGFloat) in [(.increment, 152), (.decrement, 76), (.decrement, 0), (.decrement, 0)] {
            try perform(screen, action, expect: offset)
        }
    }

    func testOneDescriptionAcceptsTwoFastPageTurns() throws {
        try perform(open(tall), .increment, afterTurn: true, expect: 152)
        let column = area(640, width: 100)
        let pair = try open("HStack(spacing: 0) { \(column); \(column).id(\"right\") }")
        try perform(pair, .increment, afterTurn: true, expect: 76)
        XCTAssertEqual(try element(pair, "right").scrollPosition, 76)
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        try perform(open(tall), .edit, value: 50, afterTurn: true, expect: 270)
    }

    func testTheLastPageStopsAtTheEnd() throws {
        let screen = try open(tall)
        for step in 1...10 { try perform(screen, .increment, expect: min(76 * CGFloat(step), 540)) }
        XCTAssertEqual(bars(screen).first?.range?.value, 100)
    }

    func testASetValueScrollsToThatPartOfTheArea() throws {
        let screen = try open(tall)
        for (percent, offset): (Double, CGFloat) in [(50, 270), (250, 540), (-3, 0), (.nan, 0)] {
            try perform(screen, .edit, value: percent, expect: offset)
        }
    }

    func testAStripTurnsSideways() throws {
        let screen = try open(wide)
        try perform(screen, .increment, expect: 176)
        try perform(screen, .decrement, expect: 0)
    }

    func testADisabledAreaDoesNotMove() throws {
        let screen = try open(area(600, ".disabled(true)"))
        XCTAssertFalse(try XCTUnwrap(bars(screen).first).enabled)
        try perform(screen, .increment, expect: 0)
    }
}
