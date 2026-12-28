#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableUnconsumedWheelTests: XCTestCase {
    private final class RecordingHost: LoomHostView {
        var wheels = 0
        override func scrollWheel(with event: LoomInputEvent) { wheels += 1 }
    }

    private final class Surface: TestSurface, LoomViewSurface {
        func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
            guard let list = scroll(in: session.runtime.root) else { return false }
            let before = list.scrollOffset.y
            list.scrollOffset.y = min(max(0, before - event.scrollingDeltaY), list.maxScrollOffset)
            return list.scrollOffset.y != before
        }

        private func scroll(in element: Element) -> Element? { element.kind == .scroll ? element : element.children.lazy.compactMap(scroll).first }
    }

    private let window = LoomViewWindow(size: CGSize(width: 400, height: 300))
    private let plain = "Text(\"still\").fillWidth().fillHeight()"
    private let scrolling = "ScrollView { VStack(spacing: 0) { for i in range(40) { Text(\"r\\(i)\").frame(height: 40) } } }.fillWidth().fillHeight().id(\"list\")"

    override func setUp() {
        super.setUp()
        LoomView.makeSurface = { Surface($0) }
    }

    override func tearDown() {
        LoomView.makeSurface = nil
        super.tearDown()
    }

    private func make(_ source: String) throws -> (LoomView, RecordingHost) {
        let host = RecordingHost(frame: window.root.bounds)
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: host.bounds, trust: .app)
        host.addSubview(view)
        window.root.addSubview(host)
        view.updateNow()
        return (view, host)
    }

    private func wheel(dx: CGFloat = 0, dy: CGFloat, phase: LoomEventPhase = []) -> InputEventStub {
        InputEventStub(dx: dx, dy: dy, phase: phase, in: window, over: CGPoint(x: 100, y: 100))
    }

    func testAWheelNothingScrollsReachesTheFallbackInsteadOfTheSuperview() throws {
        let (view, host) = try make(plain)
        var heard: [LoomInputEvent] = []
        view.onUnconsumedScrollWheel = { heard.append($0); return true }
        let event = wheel(dy: -1)
        view.scrollWheel(with: event)
        XCTAssertEqual(heard.count, 1)
        XCTAssertTrue(heard.first === event)
        XCTAssertEqual(host.wheels, 0)
    }

    func testADecliningFallbackPassesTheWheelOnAndNoFallbackKeepsTheResponderChain() throws {
        let (view, host) = try make(plain)
        var heard = 0
        view.onUnconsumedScrollWheel = { _ in heard += 1; return false }
        view.scrollWheel(with: wheel(dy: -1))
        XCTAssertEqual(heard, 1)
        XCTAssertEqual(host.wheels, 1)
        view.onUnconsumedScrollWheel = nil
        view.scrollWheel(with: wheel(dy: -1))
        XCTAssertEqual(host.wheels, 2)
    }

    func testAWheelAScrollConsumesNeverReachesTheFallback() throws {
        let (view, host) = try make(scrolling)
        var heard = 0
        view.onUnconsumedScrollWheel = { _ in heard += 1; return true }
        view.scrollWheel(with: wheel(dy: -1))
        XCTAssertEqual(view.element(id: "list")?.scrollOffset.y, 1)
        XCTAssertEqual(heard, 0)
        XCTAssertEqual(host.wheels, 0)
    }

    func testAHostWheelHandlerStillRunsFirst() throws {
        let (view, _) = try make(plain)
        var order: [String] = []
        view.onHostScrollWheel = { _ in order.append("host"); return false }
        view.onUnconsumedScrollWheel = { _ in order.append("fallback"); return true }
        let event = wheel(dy: -1)
        XCTAssertFalse(window.send(event))
        view.scrollWheel(with: event)
        XCTAssertEqual(order, ["host", "fallback"])
    }

    func testAScrollAtItsEndStillKeepsTheWheelFromTheFallback() throws {
        let (view, host) = try make(scrolling)
        var heard = 0
        view.onUnconsumedScrollWheel = { _ in heard += 1; return true }
        view.scrollWheel(with: wheel(dy: 5))
        XCTAssertEqual(view.element(id: "list")?.scrollOffset.y, 0)
        XCTAssertEqual(heard, 0)
        XCTAssertEqual(host.wheels, 1)
    }

    func testAShortScrollKeepsOnlyTheGestureItWouldStretchFor() throws {
        let (view, _) = try make("ScrollView { Rect().frame(height: 40) }.fillWidth().fillHeight()")
        var heard = 0
        view.onUnconsumedScrollWheel = { _ in heard += 1; return true }
        view.scrollWheel(with: wheel(dy: -5, phase: .changed))
        XCTAssertEqual(heard, 0)
        view.scrollWheel(with: wheel(dy: -5))
        XCTAssertEqual(heard, 1)
        view.scrollElasticity = .none
        view.scrollWheel(with: wheel(dy: -5, phase: .changed))
        XCTAssertEqual(heard, 2)
    }

    func testAStripKeepsTheWheelThatWouldMoveIt() throws {
        func heard(_ wheels: String, dx: CGFloat, dy: CGFloat) throws -> Int {
            let (view, host) = try make("ScrollView(.horizontal\(wheels)) { HStack(spacing: 0) { for i in range(20) { Rect().frame(width: 60, height: 200) } } }.fillWidth().fillHeight()")
            defer { host.removeFromSuperview() }
            var heard = 0
            view.onUnconsumedScrollWheel = { _ in heard += 1; return true }
            view.scrollWheel(with: wheel(dx: dx, dy: dy))
            return heard
        }
        XCTAssertEqual(try heard("", dx: 0, dy: -5), 0)
        XCTAssertEqual(try heard(", wheel: \"horizontal\"", dx: -5, dy: 0), 0)
        XCTAssertEqual(try heard(", wheel: \"horizontal\"", dx: 0, dy: -5), 1)
    }

    func testAWheelTheHostRefusesToScrollIsNotOffered() throws {
        let (view, _) = try make(plain)
        var heard = 0
        view.shouldScroll = { _ in false }
        view.onUnconsumedScrollWheel = { _ in heard += 1; return true }
        view.scrollWheel(with: wheel(dy: -1))
        XCTAssertEqual(heard, 0)
    }
}
#endif
