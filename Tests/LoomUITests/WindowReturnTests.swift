import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class ShownWindow: NSWindow {
    override var isVisible: Bool { true }
    override var occlusionState: NSWindow.OcclusionState { .visible }
}

final class WindowReturnTests: XCTestCase {
    private func window(_ view: NSView) -> NSWindow {
        let window = ShownWindow(contentRect: NSRect(x: 80, y: 80, width: 200, height: 100), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSView(frame: view.frame)
        window.contentView?.addSubview(view)
        addTeardownBlock { window.close() }
        return window
    }

    private func timed() throws -> LoomView {
        let view = try loomView("""
        state fired = false
        state ticks = 0
        on run { after(0.2) { fired = true } every(0.04) { ticks += 1 } }
        Text(fired ? "yes" : "no")
        """, width: 200, height: 100, trust: .app)
        return view
    }

    private func spin(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    func testTimersSurviveAReturnInTheSameTurn() throws {
        let view = try timed(), window = window(view), host = try XCTUnwrap(window.contentView)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.05)
        view.removeFromSuperview()
        XCTAssertNil(view.window)
        host.addSubview(view)
        let ticks = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.3)
        XCTAssertEqual(view.runtime.value(of: "fired"), .bool(true))
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, ticks)
    }

    func testTimersEndWhenTheViewStaysOutOfAWindow() throws {
        let view = try timed(), window = window(view), host = try XCTUnwrap(window.contentView)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.05)
        view.removeFromSuperview()
        spin(0.02)
        let ticks = view.runtime.value(of: "ticks")
        host.addSubview(view)
        spin(0.3)
        XCTAssertEqual(view.runtime.value(of: "fired"), .bool(false), "a later return does not bring the timers back")
        XCTAssertEqual(view.runtime.value(of: "ticks"), ticks)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.3)
        XCTAssertEqual(view.runtime.value(of: "fired"), .bool(true), "new timers run after the return")
    }

    private func kept(frameTimers: Bool = false) throws -> LoomView {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.usesFrameTimers = frameTimers
        return LoomView(document: try LoomCompiler.compile("""
        meta keepsTimers = true
        state fired = false
        state ticks = 0
        on run { after(0.2) { fired = true } every(0.04) { ticks += 1 } }
        Text(fired ? "yes" : "no")
        """), context: context, frame: NSRect(x: 0, y: 0, width: 200, height: 100), trust: .app)
    }

    func testKeptTimersRunWhileTheViewHasNoWindowAndAfterItsWindowCloses() throws {
        for frameTimers in [false, true] {
            let view = try kept(frameTimers: frameTimers), window = window(view)
            XCTAssertTrue(view.runtime.handle("run", []))
            spin(0.05)
            view.removeFromSuperview()
            spin(0.1)
            let ticks = view.runtime.value(of: "ticks")?.asInt ?? 0
            spin(0.3)
            XCTAssertEqual(view.runtime.value(of: "fired"), .bool(true), "frame timers \(frameTimers)")
            XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, ticks + 2, "frame timers \(frameTimers)")
            window.contentView?.addSubview(view)
            spin(0.05)
            window.close()
            let afterClose = view.runtime.value(of: "ticks")?.asInt ?? 0
            spin(0.2)
            XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, afterClose, "frame timers \(frameTimers)")
        }
    }

    func testKeptTimersStopWhenTheViewIsReleased() throws {
        weak var released: LoomView?
        var probe: LoomListPublisher?
        try autoreleasepool {
            let view = try kept()
            released = view
            probe = view.runtime
            XCTAssertTrue(view.runtime.handle("run", []))
        }
        XCTAssertNil(released)
        spin(0.3)
        XCTAssertEqual(probe?.value(of: "fired"), .bool(false))
    }

    func testAnUntrustedDocumentCannotKeepTimers() throws {
        let view = try loomView("meta keepsTimers = true\nText(\"x\")", width: 200, height: 100, trust: .untrusted)
        XCTAssertFalse(view.keepsTimers)
        XCTAssertTrue(try kept().keepsTimers)
    }

    func testAnAnimatedShaderPaintedWithoutAWindowRunsOnceItGetsOne() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let holder = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 100)), shown = window(holder)
        XCTAssertTrue(shown.isVisible)
        let view = LoomView(document: try LoomCompiler.compile("Text(\"x\").shader(\"shimmer\", animated: true).id(\"v\")"), frame: holder.bounds, trust: .app)
        view.updateNow()
        let shader = try XCTUnwrap((view.element(id: "v")?.renderObject as? LoomLayer)?.shader)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
        let draws = shader.draws
        holder.addSubview(view)
        XCTAssertTrue(LoomShaderTicker.shared.isRunning)
        spin(0.3)
        XCTAssertGreaterThan(shader.draws, draws + 1)
        view.removeFromSuperview()
        spin(0.1)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
    }
}
