#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class RustHostedAppMotionTests: XCTestCase {
    private typealias Step = (name: String, wait: Double, act: (Screen) -> Void)
    private let size = CGSize(width: 240, height: 120)

    private func open(_ views: String) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
        state on = false
        on turn() { on = !on }
        on timed() { withAnimation(0.4) { on = !on } }
        ZStack(alignment: .topLeading) { \(views) }.fillWidth().fillHeight().background("#ffffff")
        """), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        return screen
    }

    private func pixels(_ views: String, _ steps: ArraySlice<Step>, rust: Bool) throws -> [UInt8] {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        RustHostedPage.isOn = rust
        let screen = try open(views)
        var time = 1.0
        let picture = try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: time) }, step: { at in
            if screen.drawsRustPage != rust { XCTFail("held \(screen.drawsRustPage), step \(at)") }
            guard at < steps.count else { return false }
            time += steps[at].wait
            steps[at].act(screen)
            return true
        })
        return try capturedPixels(picture, byteCount: Int(size.width * size.height) * 4) { read in
            _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
        }
    }

    private func compare(_ views: String, _ steps: [Step], line: UInt = #line) throws {
        for count in 1 ... steps.count {
            let swift = try pixels(views, steps.prefix(count), rust: false), rust = try pixels(views, steps.prefix(count), rust: true)
            let most = zip(swift, rust).map { abs(Int($0) - Int($1)) }.max() ?? 255
            XCTAssertLessThanOrEqual(most, 3, "after \(count) steps: \(steps[count - 1].name)", line: line)
        }
    }

    private func call(_ handler: String, _ wait: Double = 0.01) -> Step { (handler, wait, { _ = $0.runtime.handle(handler) }) }
    private func wait(_ time: Double) -> Step { ("wait \(time)", time, { _ in }) }
    private func stop(_ id: String, _ wait: Double) -> Step { ("stop \(id)", wait, { screen in
        screen.wakeForReading()
        screen.element(withId: id).map { screen.finishMotion(of: $0) }
    }) }

    func testAStoppedViewStandsAtItsPlaceAndItsNeighbourGoesOn() throws {
        func bar(_ id: String, _ y: Int) -> String {
            "ZStack(alignment: .topLeading) { Rect().fill(on ? \"#20a020\" : \"#c02020\").frame(width: on ? 100 : 40, height: 30).offset(x: on ? 100 : 0).animation(\"linear\", duration: 1).id(\"\(id)\") }.offset(y: \(y))"
        }
        try compare(bar("glass", 10) + "\n" + bar("other", 60), [call("turn"), wait(0.5), stop("glass", 0.1), wait(0.2), call("turn", 1), wait(0.5), wait(0.6)])
    }

    func testStoppedKeyframesStayAtTheirEndUntilTheyChange() throws {
        let views = ##"Rect().fill("#c02020").frame(width: 40, height: 40).keyframes(opacity: on ? [0.2, 0.6] : [0, 1], duration: 1, curve: "linear").id("glass")"##
        try compare(views, [wait(0.3), stop("glass", 0.1), wait(0.3), call("turn"), wait(0.4)])
    }

    func testAnEnteringViewThatIsStoppedIsShownWhole() throws {
        try compare(##"if on { Rect().fill("#c02020").frame(width: 40, height: 40).transition("slideRight/1/linear|fade/1/linear").id("glass") }"##, [call("turn"), wait(0.4), stop("glass", 0.1), wait(0.1)])
    }

    func testViewsComeAndGoWithoutAFadeWhenTheAppMovesThem() throws {
        let views = ##"VStack(spacing: 2) { if on { Rect().fill("#c02020").frame(width: 60, height: 20).transition("fade/0.4/linear") } else { Rect().fill("#20a020").frame(width: 60, height: 40) } Rect().fill("#2020c0").frame(width: 60, height: 20) }"##
        let quiet: Step = ("quiet", 0.01, { $0.skipNextAppearances(); _ = $0.runtime.handle("timed") })
        try compare(views, [quiet, wait(0.1), wait(0.5), quiet, wait(0.1), wait(0.5), call("timed"), wait(0.1)])
    }

    func testAViewThatTheAppPointsOutPulses() throws {
        let views = ##"Rect().fill("#c02020").frame(width: 60, height: 20).opacity(0.8).id("row") Rect().fill("#2020c0").frame(width: 60, height: 20).offset(y: 40)"##
        let pulse: Step = ("pulse", 0.01, { screen in screen.element(withId: "row").map { screen.pulse($0, since: LoomHostClock.now) } })
        try compare(views, [pulse, wait(0.1), wait(0.2), pulse, wait(0.1), wait(0.5), wait(0.5)])
    }

    private func conceal(_ ids: String..., hidden: Bool) -> Step { ("\(hidden ? "hide" : "show") \(ids)", 0.01, { screen in
        screen.wakeForReading()
        ids.forEach { id in screen.element(withId: id).map { screen.conceal($0, hidden) } }
    }) }
    private func press(_ id: String, _ pressed: Bool) -> Step { ("\(pressed ? "press" : "release") \(id)", 0.01, { screen in screen.element(withId: id).map { screen.press($0, pressed) } }) }

    func testAViewThatTheAppHidesLeavesItsPlaceEmptyUntilItIsShown() throws {
        let views = ##"HStack(spacing: 4) { ZStack { Rect().fill("#c02020").frame(width: 60, height: 40) Rect().fill("#2020c0").frame(width: 20, height: 20) }.id("photo") Rect().fill(on ? "#20a020" : "#a0a020").frame(width: 30, height: 40).id("next") VStack { Rect().fill("#c020c0").frame(width: 30, height: 20).opacity(0.5).id("blob") Rect().fill("#20c0c0").frame(width: 30, height: 20) } }"##
        try compare(views, [conceal("photo", "blob", hidden: true), wait(0.2), call("turn"), conceal("photo", hidden: false), conceal("next", hidden: true), conceal("next", "blob", hidden: false)])
    }

    func testAHiddenRowOfAListStaysHiddenWhileTheListTurns() throws {
        let views = ##"ScrollView { LazyVStack(spacing: 2) { for i in range(40) key i { Rect().fill(i % 2 == 0 ? "#c02020" : "#2020c0").frame(width: 100, height: 20).id("row" + str(i)) } } }.frame(width: 120, height: 100)"##
        func turn(_ dy: Double) -> Step { ("wheel \(dy)", 0.05, { _ = $0.scroll(CGPoint(x: 40, y: 40), dx: 0, dy: dy, precise: true) }) }
        try compare(views, [conceal("row2", hidden: true), turn(-30), wait(0.1), turn(30), wait(0.1), conceal("row2", hidden: false)])
    }

    func testARowThatTheAppPressesShrinksAndComesBack() throws {
        let views = ##"Rect().fill("#c02020").frame(width: 100, height: 40).pressScale(0.8).id("row") Rect().fill("#2020c0").frame(width: 100, height: 40).pressScale(0.8).offset(y: 60).id("other")"##
        try compare(views, [press("row", true), wait(0.05), wait(0.4), press("other", false), wait(0.1), press("row", false), wait(0.05), press("other", true), wait(0.4), press("other", false), wait(0.6)])
    }

    func testTheAppReadsTheOpacityThatIsShown() throws {
        XCTAssertTrue(RustHostedPage.isOn)
        let screen = try open(##"Rect().fill("#c02020").frame(width: 40, height: 40).opacity(on ? 0.2 : 1).animation("linear", duration: 1).id("row")"##)
        func draw(_ time: Double) throws -> Double {
            screen.frame(size, scale: 1, time: time)
            XCTAssertTrue(screen.drawsRustPage)
            return screen.shownOpacity(of: try XCTUnwrap(screen.element(withId: "row")))
        }
        XCTAssertEqual(try draw(1), 1)
        XCTAssertTrue(screen.runtime.handle("turn"))
        XCTAssertEqual(try draw(2), 1, accuracy: 0.001)
        XCTAssertEqual(try draw(2.5), 0.6, accuracy: 0.001)
        XCTAssertEqual(try draw(3.5), 0.2, accuracy: 0.001)
        let looped = try open(##"Rect().fill("#c02020").frame(width: 40, height: 40).keyframes(opacity: [0, 1], duration: 4, curve: "linear", repeat: true).id("row")"##), row = try XCTUnwrap(looped.element(withId: "row"))
        let times = [1, 1.5, 2.5]
        var shown: [Double] = []
        _ = try captureData(size, 1, frame: { looped.frame(self.size, scale: $0, time: times[shown.count]) }, step: { at in
            guard at < times.count - 1 else { return false }
            shown.append(looped.shownOpacity(of: row))
            return true
        })
        shown.append(looped.shownOpacity(of: row))
        XCTAssertTrue(looped.drawsRustPage)
        XCTAssertEqual(shown[2] - shown[1], 0.25, accuracy: 0.001)
    }
}
#endif
