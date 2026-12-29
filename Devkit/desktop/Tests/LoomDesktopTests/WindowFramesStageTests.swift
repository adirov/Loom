#if os(Linux) || os(Windows)
import CLoomHost
import Foundation
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import LoomNavigation
import LoomUI
import XCTest

final class WindowFramesStageTests: LayerWindowTestCase {
    private let isWindowActive = Screen.isWindowActive

    override func setUp() {
        super.setUp()
        Desktop.drivesFrames = true
    }

    override func tearDown() {
        (Desktop.drivesFrames, Desktop.front, Desktop.isHidden, Desktop.frameHost) = (false, nil, loom_window_hidden, Desktop.FrameHost())
        Screen.isWindowActive = isWindowActive
        super.tearDown()
    }

    private func draw(at time: Double) { frame(400, 300, 1, time) }

    private func show(_ layer: SimpleLayer) throws {
        let view = LoomLayerView(layer)
        view.frame = CGRect(x: 0, y: 0, width: 50, height: 50)
        try openWindow("Frames", with: view)
        draw(at: 1)
    }

    private func fills(of stage: DesktopStage?) -> [Value?] {
        guard case let .list(items)? = stage?.screen.runtime.value(of: "views") else { return [] }
        return items.map { item in
            guard case let .record(record) = item else { return nil }
            return record["fill"]
        }
    }

    func testAStepIsDrawnInItsOwnFrame() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50))
        layer.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        try show(layer)
        let before = fills(of: stage)
        var ticks = 0
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in
            ticks += 1
            layer.backgroundColor = LoomColor(red: 0, green: 0, blue: 1, alpha: 1)
        }
        draw(at: 1.02)
        XCTAssertEqual(ticks, 1)
        XCTAssertNotEqual(fills(of: stage), before)
        link.invalidate()
        XCTAssertFalse(Desktop.main.frames.isRunning)
    }

    func testAFrameStepsAtTheRateOfTheHostAndEndsBeforeTheWheelAndTheDrawing() throws {
        var order: [String] = []
        Desktop.frameHost.refresh = { 1.0 / 144 }
        Desktop.frameHost.drawing = { [unowned self] in order.append(stage.screen.wheelRoll == nil ? "drawing" : "drawing, then the wheel") }
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        draw(at: 1.02)
        XCTAssertEqual(order, [])
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in order.append("step") }
        _ = stage.screen.turnRustPage(.zero, dx: 0, dy: 8, precise: false)
        XCTAssertNotNil(stage.screen.wheelRoll)
        draw(at: 1.04)
        XCTAssertEqual(order, ["step", "drawing, then the wheel"])
        XCTAssertNil(stage.screen.wheelRoll)
        XCTAssertEqual(Desktop.main.frames.frameRate, 144)
        link.invalidate()
    }

    func testAWindowGivesItsViewsItsFramesWhileTheProgramRuns() throws {
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        XCTAssertTrue(window.frameScreen === Desktop.main.frames)
        Desktop.drivesFrames = false
        draw(at: 1.02)
        XCTAssertNil(window.frameScreen)
    }

    func testOnlyAnActiveWindowComesToTheFront() throws {
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        defer { Desktop.windows[1] = nil }
        let other = try openOthers([true])[0]
        Desktop.front = other
        Screen.isWindowActive = { false }
        draw(at: 1.02)
        XCTAssertTrue(Desktop.front === other)
        Screen.isWindowActive = { true }
        draw(at: 1.04)
        XCTAssertTrue(Desktop.front === Desktop.main)
    }

    func testTheLinksReturnToAWindowThatIsShownAgain() throws {
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        defer { Desktop.windows[1] = nil }
        let other = try openOthers([true])[0]
        var hidden: Set<UInt32> = [0]
        Desktop.isHidden = { hidden.contains($0) }
        XCTAssertTrue(LoomWindowFrames.driving(window) === Desktop.main.frames)
        XCTAssertNil(LoomWindowFrames.driving(nil))
        Screen.isWindowActive = { false }
        Desktop.front = Desktop.main
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in }
        other.perform { Desktop.stepFrames() }
        XCTAssertTrue(other.frames.isRunning)
        hidden = []
        draw(at: 1.02)
        XCTAssertFalse(other.frames.isRunning)
        XCTAssertTrue(Desktop.main.frames.isRunning)
        link.invalidate()
    }

    func testAHiddenWindowStopsTheLoadingRingUntilShownAgain() throws {
        let stage = try PaintStage("InfiniteProgress(nil).frame(width: 40, height: 40)")
        hold(RenderWindows.current, HostWindow(id: 42)) { RenderWindows.current = $0 }
        Desktop.isHidden = { $0 == 42 }
        XCTAssertNil(stage.frame(0) ?? stage.painter.paced)
        Desktop.isHidden = { _ in false }
        XCTAssertEqual([stage.frame(1), stage.painter.paced], [nil, 1.0 / 60])
    }

    func testAWindowThatIsGoneAsksForNothing() throws {
        var asked: [Double] = [], selected: UInt32 = 9
        Desktop.frameHost.selected = { selected }
        Desktop.frameHost.link = { asked.append($0) }
        let gone = HostWindow(id: 9)
        let link = gone.frames.makeDisplayLink { _ in }
        XCTAssertEqual(asked, [0])
        selected = 0
        link?.invalidate()
        XCTAssertEqual(asked, [0])
    }

    func testAWindowThatClosesHandsItsLinksOn() throws {
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        let second = HostWindow(id: 9)
        Desktop.windows[9] = second
        defer { Desktop.windows[9] = nil }
        Desktop.front = second
        var ticks = 0
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in ticks += 1 }
        XCTAssertTrue(second.frames.isRunning)
        second.ended()
        XCTAssertTrue(Desktop.front === Desktop.main)
        XCTAssertFalse(second.frames.isRunning)
        draw(at: 1.02)
        XCTAssertEqual(ticks, 1)
        link.invalidate()
    }

    func testAPopUpTakesTheLinksOnlyWhenNoOtherWindowIsLeft() throws {
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        defer { (1...3).forEach { Desktop.windows[$0] = nil } }
        let made = try openOthers([false, true, true])
        Desktop.main.screen = nil
        Desktop.front = made[2]
        made[2].ended()
        XCTAssertTrue(Desktop.front === made[1])
        made[1].ended()
        XCTAssertTrue(Desktop.front === made[0])
    }

    private func openOthers(_ takesFocus: [Bool]) throws -> [HostWindow] {
        try takesFocus.enumerated().map { index, takesFocus in
            let window = LoomPresentedWindow(size: CGSize(width: 100, height: 100))
            window._canBecomeKey = takesFocus
            let host = HostWindow(id: UInt32(index + 1)), stage = try DesktopStage(window, title: "Other")
            (host.stage, host.screen) = (stage, stage.screen)
            Desktop.windows[host.id] = host
            return host
        }
    }

    func testAHiddenWindowInFrontGivesTheLinksToOneThatIsSeen() throws {
        try show(SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)))
        defer { (1...3).forEach { Desktop.windows[$0] = nil } }
        let made = try openOthers([true, true, false])
        var hidden: Set<UInt32> = [], ticks = 0
        Desktop.isHidden = { hidden.contains($0) }
        Desktop.front = made[1]
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in ticks += 1 }
        XCTAssertTrue(made[1].frames.isRunning)
        hidden = [0, 2]
        let moved = expectation(description: "moved")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { moved.fulfill() }
        wait(for: [moved], timeout: 10)
        XCTAssertFalse(made[1].frames.isRunning)
        XCTAssertTrue(made[0].frames.isRunning)
        hidden = [0, 1, 2]
        XCTAssertTrue(Desktop.stepping === made[2])
        hidden = [0, 1, 2, 3]
        XCTAssertTrue(Desktop.stepping === made[1])
        hidden = [0, 1]
        made[1].ended()
        XCTAssertTrue(Desktop.front === made[2])
        link.invalidate()
    }

    func testOpenWindowsDrawEveryStep() throws {
        let environment = ProcessInfo.processInfo.environment
        try XCTSkipUnless((environment["DISPLAY"] ?? environment["WAYLAND_DISPLAY"]) != nil, "needs a display")
        Desktop.followMainQueue()
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50)), other = SimpleLayer(frame: layer.frame)
        try show(layer)
        var steps = 0, behind: [[Value?]] = [], front: [[Value?]] = [], second: DesktopStage?, opened: HostWindow?, links: [LoomDisplayLink] = [], passed: [String] = []
        func paint(_ layer: SimpleLayer, _ step: Int) { layer.backgroundColor = LoomColor(red: CGFloat(step % 256) / 255, green: 0, blue: 0, alpha: 1) }
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in
            steps += 1
            paint(layer, steps)
        }
        func after(_ time: Double, _ work: @escaping () -> Void) { DispatchQueue.main.asyncAfter(deadline: .now() + time, execute: work) }
        func note(_ stage: DesktopStage?, in seen: inout [[Value?]]) {
            let now = fills(of: stage)
            if seen.last != now { seen.append(now) }
        }
        func inOneSecond(_ name: String, tries: Int = 30, _ holds: @escaping () -> Bool, then next: @escaping () -> Void) {
            (steps, behind, front) = (0, [], [])
            for index in 0..<20 {
                after(Double(index) / 20) {
                    note(self.stage, in: &behind)
                    note(second, in: &front)
                }
            }
            after(1) {
                if holds() { passed.append(name) } else if tries > 1 { return inOneSecond(name, tries: tries - 1, holds, then: next) }
                next()
            }
        }
        func openSecond() {
            let window = LoomViewWindow(size: CGSize(width: 300, height: 200)), view = LoomLayerView(other)
            view.frame = other.frame
            window.root.addSubview(view)
            second = try? DesktopStage(window, title: "Second")
            opened = second.map { stage in Desktop.makeWindow { _ in stage.show() } }
            opened?.open("Second", size: window.frame.size, at: WindowPlace(frame: CGRect(x: 0, y: 0, width: 200, height: 100)), minimumSize: nil)
            Desktop.front = opened
        }
        func stepBoth() {
            link.invalidate()
            let painters: [(HostWindow?, SimpleLayer)] = [(Desktop.main, layer), (opened, other)]
            for (window, layer) in painters {
                var step = 100
                window?.frames.makeDisplayLink { _ in
                    step += 1
                    paint(layer, step)
                }.map { links.append($0) }
            }
        }
        func isOpen(_ id: UInt32) -> Bool {
            let current = loom_host_select_window(id)
            return loom_host_select_window(current) == id
        }
        func quitWhenAlone(tries: Int = 200) {
            after(0.05) {
                if (1...(opened?.id ?? 1)).contains(where: isOpen), tries > 1 { quitWhenAlone(tries: tries - 1) } else { loom_host_quit() }
            }
        }
        after(1) {
            inOneSecond("alone", { steps > 14 }) {
                openSecond()
                inOneSecond("behind", { steps > 14 && behind.count > 12 }) {
                    stepBoth()
                    inOneSecond("both", { behind.count > 12 && front.count > 12 }) {
                        links.forEach { $0.invalidate() }
                        (1...(opened?.id ?? 1)).forEach(loom_host_close_window)
                        quitWhenAlone()
                    }
                }
            }
        }
        XCTAssertTrue(try Desktop.run(stage.screen, Options([])))
        XCTAssertEqual(passed, ["alone", "behind", "both"])
        XCTAssertEqual(links.count, 2)
        XCTAssertEqual(loom_host_select_window(0), 0)
    }
}
#endif
