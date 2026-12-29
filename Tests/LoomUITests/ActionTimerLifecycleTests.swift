import AppKit
import LoomCompiler
@_spi(LoomTools) import LoomCore
import LoomUI
import XCTest

final class ActionTimerLifecycleTests: LoomUITestCase {
    private func document(_ display: String) throws -> Document {
        try LoomCompiler.compile("""
        state ticks = 0
        on start { every(0.01) { ticks += 1 } }
        Text("\(display)")
        """)
    }

    private func ticks(_ runtime: LoomListPublisher) -> Int {
        runtime.value(of: "ticks")?.asInt ?? 0
    }

    private func spin(until done: () -> Bool) {
        let limit = Date().addingTimeInterval(10)
        while !done() && Date() < limit {
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
        }
    }

    private func witness() throws -> LoomListPublisher {
        _ = NSApplication.shared
        let view = LoomView(document: try document("Witness"), frame: NSRect(x: 0, y: 0, width: 240, height: 120), trust: .app)
        keepWindow(view, style: [.titled])
        XCTAssertTrue(view.runtime.handle("start"))
        return view.runtime
    }

    private func letTimersFire(_ count: Int, on witness: LoomListPublisher) {
        let target = ticks(witness) + count
        spin { ticks(witness) >= target }
        XCTAssertGreaterThanOrEqual(ticks(witness), target, "the witness timer did not fire \(count) times")
    }

    func testClosingAWindowStopsTheRetainedRuntime() throws {
        let witness = try witness()
        let view = LoomView(document: try document("Main"), frame: NSRect(x: 0, y: 0, width: 240, height: 120), trust: .app)
        let window = makeWindow(view, style: [.titled])
        let runtime = view.runtime
        XCTAssertTrue(runtime.handle("start"))
        spin { ticks(runtime) > 0 }
        XCTAssertGreaterThan(ticks(runtime), 0)
        XCTAssertFalse(runtime.developerTimers.isEmpty)
        window.close()
        XCTAssertTrue(runtime.developerTimers.isEmpty)
        let stopped = runtime.value(of: "ticks")
        letTimersFire(5, on: witness)
        XCTAssertEqual(runtime.value(of: "ticks"), stopped)
    }

    func testReloadStopsTheRetainedRuntime() throws {
        let witness = try witness()
        let document = try document("Initial")
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let view = LoomView(document: document, native: context, trust: .app)
        let runtime = view.runtime
        XCTAssertTrue(runtime.handle("start"))
        view.update(context: context, document: document)
        XCTAssertTrue(runtime.developerTimers.isEmpty)
        letTimersFire(5, on: witness)
        XCTAssertEqual(runtime.value(of: "ticks"), 0)
        XCTAssertTrue(runtime.handle("start"))
        view.update(context: context, document: try self.document("Replacement"))
        XCTAssertFalse(runtime === view.runtime)
        XCTAssertTrue(runtime.developerTimers.isEmpty)
        XCTAssertTrue(view.runtime.developerTimers.isEmpty)
        letTimersFire(5, on: witness)
        XCTAssertEqual(runtime.value(of: "ticks"), 0)
        XCTAssertEqual(view.runtime.value(of: "ticks"), 0)
    }

    func testScheduledActionsReleaseWithTheirView() throws {
        let witness = try witness()
        weak var releasedView: LoomView?
        weak var releasedRuntime: LoomListPublisher?
        try autoreleasepool {
            let view = LoomView(document: try document("Lifetime"), frame: .zero, trust: .app)
            releasedView = view
            releasedRuntime = view.runtime
            XCTAssertTrue(view.runtime.handle("start"))
        }
        letTimersFire(5, on: witness)
        XCTAssertNil(releasedView)
        XCTAssertNil(releasedRuntime)
    }
}
