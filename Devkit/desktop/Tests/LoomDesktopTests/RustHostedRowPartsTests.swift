#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedRowPartsTests: DesktopStageTestCase {
    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
    }

    private struct Answers: Equatable {
        let pending: [Bool]
        let shifts: [CGFloat]
        let moving: [Bool]
        let settled: [Bool]
    }

    private func resize(duration: Double, endDuringMotion: Bool, rust: Bool) throws -> Answers {
        RustHostedPage.isOn = rust
        let size = CGSize(width: 120, height: 100), window = LoomViewWindow(size: size)
        defer { withExtendedLifetime(window) {} }
        let view = LoomView(document: try LoomCompiler.compile("""
        meta structuralAnimation = \(duration)
        state expanded = false
        ZStack(alignment: .topLeading) {
            HStack(alignment: .top, spacing: 0) {
                for i in [7, 42] key i {
                    VStack(spacing: 0) {
                        VStack(spacing: 0) {
                            Rect().fill("#222222").frame(width: 40, height: 10).opacity(expanded ? 0.5 : 1).animation(0.4).id("fade" + str(i))
                            if expanded && i == 42 { Rect().fill("#444444").frame(width: 40, height: 20) }
                            Rect().fill("#00aa00").frame(width: 40, height: 10).id("time" + str(i))
                        }.background("#eeeeee")
                        Rect().fill("#0000aa").frame(width: 40, height: 10).id("mark" + str(i))
                    }.id("row" + str(i))
                }
            }
        }.fillWidth().fillHeight()
        """), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 0 }
        func draw(_ time: Double) {
            screen.frame(size, scale: 1, time: time)
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
        }
        view.updateNow()
        draw(1)
        let motion = LoomRowMotion(policy: LoomRowMotionPolicy(document: try LoomCompiler.compile("""
        meta duration = 0.4
        meta curve = "linear"
        state entryDirectives = map(range(128), n => floor(n / 4) % 2 == 1 ? 1 : 0)
        Spacer()
        """)))
        let row = try XCTUnwrap(view.element(id: "row42"))
        func rows() -> [AnyHashable: Element] { [42: row] }
        // The time is inside the bubble. The mark is a drawn part of the layerless row.
        let parts = try ["time42", "mark42", "time7", "fade42"].map { try XCTUnwrap(view.element(id: $0)) }
        XCTAssertFalse(row.needsLayer)
        XCTAssertEqual(parts[0].layoutParent?.needsLayer, true)
        XCTAssertTrue(parts[1].layoutParent === row)
        func answers() -> [Bool] { parts.map(view.surface.movesItself) }
        func tops() -> [CGFloat] { parts.map { view.rect(of: $0).minY } }
        let old = tops()
        motion.begin(view: view, reshaping: [42], rows: rows)
        view.runtime.set("expanded", .bool(true))
        view.updateNow()
        XCTAssertEqual(tops(), [old[0] + 20, old[1] + 20, old[2], old[3]])
        let pending = parts.prefix(2).map(view.surface.movesItself)
        func end() -> [CGFloat] {
            motion.end(LoomRowMotionPlan(slides: true, resizes: true), view: view, rows: rows)
            return parts.map { view.surface.rowShift(of: $0).y }
        }
        let early: [CGFloat]? = endDuringMotion ? nil : end()
        draw(1.01)
        draw(1.2)
        let moving = answers()
        let shifts = early ?? end()
        draw(1.6)
        return Answers(pending: pending, shifts: shifts, moving: moving, settled: answers())
    }

    private func compare(duration: Double, endDuringMotion: Bool = false) throws -> Answers {
        let rust = try resize(duration: duration, endDuringMotion: endDuringMotion, rust: true)
        if !RustHostedPage.rustOnly { XCTAssertEqual(try resize(duration: duration, endDuringMotion: endDuringMotion, rust: false), rust) }
        return rust
    }

    private let still = [false, false, false, false]

    func testTheRowSlidesItsPartsOnlyWhenThePageHasNoMovePending() throws {
        XCTAssertEqual(try compare(duration: 0.4), Answers(pending: [true, true], shifts: [0, 0, 0, 0], moving: [true, true, false, false], settled: still))
        XCTAssertEqual(try compare(duration: 0), Answers(pending: [false, false], shifts: [-20, -20, 0, 0], moving: still, settled: still))
    }

    func testAResizingRowSkipsRunningMovesButAFadeDoesNotCountAsMovement() throws {
        let result = try compare(duration: 0.4, endDuringMotion: true)
        XCTAssertEqual(result.moving, [true, true, false, false])
        XCTAssertEqual(result.shifts, [0, 0, 0, 0])
        XCTAssertEqual(result.settled, still)
    }
}
#endif
