@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class TooltipTests: ScreenTestCase {
    private func buttons() throws -> Screen {
        try open("""
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 50).tooltip("First").onTap { emit("tap") }
            Rect().frame(width: 200, height: 50).help("Second")
            Rect().frame(width: 200, height: 100)
        }
        """)
    }

    func testATooltipShowsAfterThePointerRests() throws {
        let screen = try buttons()
        screen.move(CGPoint(x: 20, y: 20), held: false)
        screen.frame(size, scale: 1, time: 0.8)
        screen.move(CGPoint(x: 22, y: 20), held: false)
        screen.frame(size, scale: 1, time: 1.5)
        XCTAssertNil(screen.tooltip)
        screen.frame(size, scale: 1, time: 1.9)
        XCTAssertEqual(screen.tooltip?.text, "First")
        XCTAssertEqual(screen.tooltip?.at, CGPoint(x: 22, y: 20))
        screen.move(CGPoint(x: 20, y: 70), held: false)
        XCTAssertEqual(screen.tooltip?.text, "Second")
        screen.move(CGPoint(x: 20, y: 150), held: false)
        XCTAssertNil(screen.tooltip)
    }

    func testAShownTooltipStaysWhereItAppeared() throws {
        let screen = try buttons(), start = CGPoint(x: 20, y: 20)
        screen.move(start, held: false)
        screen.frame(size, scale: 1, time: 1.1)
        XCTAssertEqual(screen.tooltip?.at, start)
        screen.move(CGPoint(x: 150, y: 40), held: false)
        screen.frame(size, scale: 1, time: 1.2)
        XCTAssertEqual(screen.tooltip?.text, "First")
        XCTAssertEqual(screen.tooltip?.at, start)
        screen.move(CGPoint(x: 150, y: 70), held: false)
        XCTAssertEqual(screen.tooltip?.text, "Second")
        XCTAssertEqual(screen.tooltip?.at, CGPoint(x: 150, y: 70))
        screen.move(CGPoint(x: 150, y: 150), held: false)
        XCTAssertNil(screen.tooltip)
    }

    func testAViewThatMovesAwayFromThePointerTakesItsTooltip() throws {
        let screen = try open("""
        state down = 0
        on move() { down = 100 }
        VStack(spacing: 0) { Rect().frame(width: 200, height: down); Rect().frame(width: 200, height: 50).tooltip("First"); Spacer() }
        """)
        screen.move(CGPoint(x: 20, y: 20), held: false)
        screen.frame(size, scale: 1, time: 1.1)
        XCTAssertEqual(screen.tooltip?.text, "First")
        screen.send("move")
        screen.frame(size, scale: 1, time: 1.2)
        screen.frame(size, scale: 1, time: 1.3)
        XCTAssertNil(screen.tooltip)
    }

    func testAPressHidesATooltipUntilThePointerLeaves() throws {
        let screen = try buttons(), p = CGPoint(x: 20, y: 20)
        screen.move(p, held: false)
        screen.frame(size, scale: 1, time: 1.1)
        XCTAssertNotNil(screen.tooltip)
        screen.click(p)
        screen.move(CGPoint(x: 25, y: 20), held: false)
        screen.frame(size, scale: 1, time: 3)
        XCTAssertNil(screen.tooltip)
        screen.move(CGPoint(x: 20, y: 150), held: false)
        screen.move(p, held: false)
        screen.frame(size, scale: 1, time: 4.1)
        XCTAssertNotNil(screen.tooltip)
        screen.frame(size, scale: 1, time: 14.2)
        XCTAssertNil(screen.tooltip)
    }

    func testATooltipLeavesWithItsHiddenContainer() throws {
        let screen = try open("""
        state gone = false
        on hide() { gone = true }
        VStack { Rect().frame(width: 200, height: 200).tooltip("First") }.hidden(gone)
        """)
        screen.move(CGPoint(x: 20, y: 100), held: false)
        screen.frame(size, scale: 1, time: 1.1)
        XCTAssertEqual(screen.tooltip?.text, "First")
        screen.send("hide")
        screen.frame(size, scale: 1, time: 1.2)
        XCTAssertNil(screen.tooltip)
    }

    func testATooltipInAnEmbeddedScreenIsPlacedInTheWindow() throws {
        let window = try make("VStack(spacing: 0) { Rect().frame(width: 200, height: 40); Media(\"screen:child\").frame(width: 200, height: 160) }")
        let child = try make("Rect().fillWidth().fillHeight().tooltip(\"Inside\")")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        window.move(CGPoint(x: 30, y: 60), held: false)
        window.frame(size, scale: 1, time: 1.1)
        XCTAssertEqual(window.tooltip?.text, "Inside")
        XCTAssertEqual(window.tooltip?.at, CGPoint(x: 30, y: 60))
        child.keepsTheme = true
        child.repaint(dark: true)
        let pixels = try capturedPixels(paintedData(size) { _ in window.frame(self.size, scale: 1, time: 1.2) }, byteCount: 160_000) { read in _ = try paintedData(self.size) { _ in read() } }
        XCTAssertLessThan(pixels[(84 * 200 + 33) * 4], 64)
        window.exit()
        XCTAssertNil(window.tooltip)
    }

    func testATooltipStaysInTheWindow() {
        let text = CGSize(width: 80, height: 12)
        XCTAssertEqual(Painter.tooltipFrame(text, at: CGPoint(x: 10, y: 10), in: size), CGRect(x: 10, y: 30, width: 96, height: 20))
        XCTAssertEqual(Painter.tooltipFrame(text, at: CGPoint(x: 190, y: 190), in: size), CGRect(x: 100, y: 164, width: 96, height: 20))
    }
}
