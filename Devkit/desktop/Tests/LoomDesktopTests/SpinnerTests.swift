@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class SpinnerTests: XCTestCase {
    func testDesktopSpinnerUsesTheSharedTwelveFinGeometry() {
        let segments = DesktopSpinner.segments(in: CGRect(x: 10, y: 20, width: 32, height: 20), at: 0)
        XCTAssertEqual(segments.count, 12)
        let first = segments[0]
        XCTAssertEqual(first.start.x, 26, accuracy: 0.0001)
        XCTAssertEqual(first.start.y, 34.6875, accuracy: 0.0001)
        XCTAssertEqual(first.end.x, 26, accuracy: 0.0001)
        XCTAssertEqual(first.end.y, 38.4375, accuracy: 0.0001)
        XCTAssertEqual(first.width, 1.71875, accuracy: 0.0001)
        XCTAssertEqual(first.alpha, 1)
        XCTAssertLessThan(segments[1].start.x, first.start.x)
        XCTAssertEqual(segments[1].alpha, pow(0.85, 11), accuracy: 0.0001)
    }

    func testDesktopSpinnerAdvancesOneFinEveryFortyMilliseconds() {
        XCTAssertEqual(DesktopSpinner.phase(at: 0), 0)
        XCTAssertEqual(DesktopSpinner.phase(at: 0.0399), 0)
        XCTAssertEqual(DesktopSpinner.phase(at: 0.04), 1)
        XCTAssertEqual(DesktopSpinner.phase(at: 0.47), 11)
        XCTAssertEqual(DesktopSpinner.phase(at: 0.48), 0)
        XCTAssertEqual(DesktopSpinner.wake(at: 0), 0.04, accuracy: 0.0001)
        XCTAssertEqual(DesktopSpinner.wake(at: 0.025), 0.015, accuracy: 0.0001)
        XCTAssertEqual(DesktopSpinner.wake(at: 0.04), 0.04, accuracy: 0.0001)
    }

    func testSpinnerUsesForegroundThenTintWithNoAccentFallback() throws {
        func spinner(_ source: String) throws -> Element {
            let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
            var found: Element?
            runtime.root.forEachDescendant { if $0.kind == .spinner { found = $0 } }
            return try XCTUnwrap(found)
        }
        XCTAssertNil(DesktopSpinner.colorRef(try spinner("VStack { Spinner() }")))
        XCTAssertEqual(DesktopSpinner.colorRef(try spinner("VStack { Spinner().color(.red) }")), .token("red"))
        XCTAssertEqual(DesktopSpinner.colorRef(try spinner("VStack { Spinner().tint(.red) }")), .token("red"))
    }

    private func wake(_ source: String) throws -> Double? {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 100, height: 100), state: [:])
        screen.frame(CGSize(width: 100, height: 100), scale: 1, time: 0.025)
        return screen.painter.wake
    }

    func testTheHostTurnsAVisibleSpinnerWithoutTheScreen() throws {
        XCTAssertNil(try wake("Spinner().frame(width: 20, height: 20)"))
    }

    func testASpinnerThatIsPartOfAPictureSchedulesTwentyFiveFramesPerSecond() throws {
        XCTAssertEqual(try XCTUnwrap(try wake("Spinner().frame(width: 20, height: 20).blur(3)")), 0.015, accuracy: 0.0001)
    }

    func testEveryFinTakesTheColorsOfTheSharedDrawingInTurn() {
        for phase in 0..<12 {
            for (fin, segment) in DesktopSpinner.segments(in: CGRect(x: 0, y: 0, width: 20, height: 20), at: (Double(phase) + 0.5) * 0.04).enumerated() {
                XCTAssertEqual(segment.alpha, Double(max(SpinnerDrawing.alpha(at: 12 - fin, phase: phase), SpinnerDrawing.stoppedAlpha)))
            }
        }
    }
}
