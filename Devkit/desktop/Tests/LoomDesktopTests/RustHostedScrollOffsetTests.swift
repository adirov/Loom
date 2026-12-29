#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedScrollOffsetTests: DesktopStageTestCase {
    private let size = CGSize(width: 240, height: 120)
    private let point = CGPoint(x: 180, y: 50)

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustWheel, true) { Screen.rustWheel = $0 }
        hold(Screen.rollsWheel, false) { Screen.rollsWheel = $0 }
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        hold(LoomPortableInput.shared.reducesMotion, false) { LoomPortableInput.shared.reducesMotion = $0 }
    }

    private struct Offset: Equatable {
        let resting: CGFloat
        let shown: CGPoint

        init(_ view: LoomView, _ element: Element) {
            resting = view.restingScrollOffset(of: element)
            shown = view.visualScrollOffset(of: element)
        }

        init(_ y: CGFloat, x: CGFloat = 0, to: CGFloat? = nil) {
            resting = to ?? y
            shown = CGPoint(x: x, y: y)
        }
    }

    private func compare(_ source: String, _ read: (LoomView, Screen) throws -> [Offset]) throws -> [Offset] {
        func answers(rust: Bool) throws -> [Offset] {
            RustHostedPage.isOn = rust
            let window = LoomViewWindow(size: size)
            let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, trust: .app)
            window.root.addSubview(view)
            let screen = try XCTUnwrap(view.surface as? Screen)
            screen.clock.uptime = { 0 }
            view.updateNow()
            screen.frame(size, scale: 1, time: 1)
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            let result = try withExtendedLifetime(window) { try read(view, screen) }
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            return result
        }
        let rust = try answers(rust: true)
        if !RustHostedPage.rustOnly { XCTAssertEqual(try answers(rust: false), rust) }
        return rust
    }

    func testTheAppReadsTheRightListBetweenWheelEventsAndDuringMomentum() throws {
        let offsets = try compare("""
        HStack(spacing: 0) {
            for i in [7, 42] key i {
                ScrollView { Rect().frame(width: 120, height: 600) }.frame(width: 120, height: 120).id("list" + str(i))
            }
        }
        """) { view, screen in
            let left = try XCTUnwrap(view.scrollElement(id: "list7")), right = try XCTUnwrap(view.scrollElement(id: "list42"))
            screen.scroll(point, dx: 0, dy: -25, precise: true)
            let model = right.scrollOffset
            var result = [Offset(view, left), Offset(view, right)]
            XCTAssertEqual(right.scrollOffset, model)
            screen.scroll(point, dx: 0, dy: -10, precise: true)
            result.append(Offset(view, right))
            XCTAssertFalse(screen.lift())
            XCTAssertTrue(screen.glide(point, dx: 0, dy: -15))
            result += [Offset(view, right), Offset(view, left)]
            screen.endGlide()
            result.append(Offset(view, right))
            view.scroll(right, toOffset: 90, animated: false)
            result.append(Offset(view, right))
            view.scroll(right, toOffset: 130, animated: true)
            result.append(Offset(view, right))
            return result
        }
        XCTAssertEqual(offsets, [Offset(0), Offset(25), Offset(35), Offset(50), Offset(0), Offset(50), Offset(90), Offset(90, to: 130)])
    }

    func testTheAppReadsTheStripInsideAScrollingPage() throws {
        let offsets = try compare("""
        ScrollView { VStack(spacing: 0) {
            ScrollView(.horizontal, wheel: "horizontal") { Rect().frame(width: 600, height: 80) }.id("strip").fillWidth().frame(height: 80)
            Rect().frame(width: 240, height: 600)
        } }.id("list").fillWidth().fillHeight()
        """) { view, screen in
            let strip = try XCTUnwrap(view.element(id: "strip")), list = try XCTUnwrap(view.scrollElement(id: "list"))
            screen.scroll(point, dx: -48, dy: 0, precise: true)
            var result = [Offset(view, strip), Offset(view, list)]
            XCTAssertFalse(screen.lift())
            XCTAssertTrue(screen.glide(point, dx: -12, dy: 0))
            result.append(Offset(view, strip))
            screen.endGlide()
            view.scroll(strip, byX: 15)
            result.append(Offset(view, strip))
            return result
        }
        XCTAssertEqual(offsets, [Offset(0, x: 48), Offset(0), Offset(0, x: 60), Offset(0, x: 75)])
    }

    func testARevealReportsItsDestinationBeforeTheRowArrives() throws {
        let offsets = try compare("""
        ScrollView { VStack(spacing: 0) {
            for i in range(20) key i { Rect().frame(width: 240, height: 40).id("row" + str(i)) }
        } }.id("list").fillWidth().fillHeight()
        """) { view, screen in
            let list = try XCTUnwrap(view.scrollElement(id: "list"))
            let before = LoomHostMotion.now
            defer { LoomHostMotion.now = before }
            func reveal(_ id: String) {
                if screen.drawsRustPage && !RustHostedPage.rustOnly {
                    // In a comparison build view.reveal still starts a host flight.
                    XCTAssertTrue(screen.revealRow(id, scale: 1, animated: true, flash: false))
                } else {
                    XCTAssertTrue(view.reveal(id: id, flash: false))
                }
            }
            LoomHostMotion.now = { 1 }
            reveal("row3")
            var result = [Offset(view, list)]
            LoomHostMotion.now = { 1.07 }
            view.advanceScrolling()
            screen.frame(size, scale: 1, time: 1.07)
            let moving = Offset(view, list)
            XCTAssertEqual(moving.shown.y, 80 * 0.54478, accuracy: 0.01)
            XCTAssertEqual(moving.resting, 80)
            XCTAssertEqual(Offset(view, list), moving)
            LoomHostMotion.now = { 1.5 }
            view.advanceScrolling()
            screen.frame(size, scale: 1, time: 1.5)
            result.append(Offset(view, list))
            reveal("row5")
            result.append(Offset(view, list))
            screen.scroll(point, dx: 0, dy: -20, precise: true)
            result.append(Offset(view, list))
            screen.cancelScroll()
            return result
        }
        XCTAssertEqual(offsets, [Offset(0, to: 80), Offset(80), Offset(80, to: 160), Offset(100)])
    }
}
#endif
