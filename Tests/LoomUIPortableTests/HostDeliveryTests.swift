#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class HostDeliveryTests: XCTestCase {
    private final class Catcher: LoomHostView {
        var kinds: [LoomEventKind] = []
        override func deliver(_ event: LoomInputEvent) { kinds.append(event.eventKind) }
        override func scrollWheel(with event: LoomInputEvent) { kinds.append(.scroll) }
        override func magnify(with event: LoomInputEvent) { kinds.append(.magnify) }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private let parent = Catcher(frame: CGRect(x: 10, y: 20, width: 180, height: 180))

    override func setUp() { window.root.addSubview(parent) }

    private func event(_ kind: LoomEventKind, dy: CGFloat = 0) -> InputEventStub {
        InputEventStub(kind, at: CGPoint(x: 15, y: 30), dy: dy)
    }

    func testAnEventNobodyTakesGoesUp() {
        let inner = LoomHostView(frame: CGRect(x: 0, y: 0, width: 50, height: 50))
        parent.addSubview(inner)
        inner.deliver(event(.primaryDown))
        inner.deliver(event(.keyDown))
        inner.deliver(event(.magnify))
        XCTAssertEqual(parent.kinds, [.primaryDown, .keyDown, .magnify])
    }

    func testADocumentAnswersBeforeItsParent() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        parent.addSubview(view)
        var points: [CGPoint] = [], takes = true
        view.onHostPrimaryPointer = { points.append($1); return takes }
        view.deliver(event(.primaryDown))
        XCTAssertEqual(parent.kinds, [])
        takes = false
        view.deliver(event(.primaryDown))
        XCTAssertEqual(points, [CGPoint(x: 5, y: 10), CGPoint(x: 5, y: 10)])
        XCTAssertEqual(parent.kinds, [.primaryDown])
    }

    func testAHostIsAskedBeforeItsDocumentScrolls() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        parent.addSubview(view)
        var asked = 0, takes = true
        view.onHostScrollWheel = { _ in asked += 1; return takes }
        view.scrollWheel(with: event(.scroll, dy: -10))
        XCTAssertEqual(parent.kinds, [])
        takes = false
        view.scrollWheel(with: event(.scroll, dy: -10))
        XCTAssertEqual([asked, parent.kinds.count], [2, 1])
    }

    func testAHostIsAskedOnceForAnEventItsWindowOffered() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        parent.addSubview(view)
        var asked: [LoomEventKind] = []
        view.onHostScrollWheel = { asked.append($0.eventKind); return false }
        view.onHostPrimaryPointer = { event, _ in asked.append(event.eventKind); return false }
        for kind in [LoomEventKind.scroll, .primaryDown] {
            let sent = event(kind)
            XCTAssertFalse(window.send(sent))
            view.deliver(sent)
        }
        XCTAssertEqual(asked, [.scroll, .primaryDown])
        XCTAssertEqual(parent.kinds, [.scroll, .primaryDown])
        let wheel = event(.scroll)
        view.deliver(wheel)
        view.deliver(wheel)
        XCTAssertEqual(asked.count, 4)
    }

    func testAMoveIsAnnouncedLikeANewSize() {
        var moves = 0
        let token = NotificationCenter.default.addObserver(forName: LoomHostView.frameDidChangeNotification, object: parent, queue: nil) { _ in moves += 1 }
        defer { NotificationCenter.default.removeObserver(token) }
        parent.setFrameOrigin(CGPoint(x: 30, y: 20))
        XCTAssertEqual(moves, 1)
        parent.frame = parent.frame
        XCTAssertEqual(moves, 1)
        parent.frame = CGRect(x: 0, y: 0, width: 50, height: 50)
        XCTAssertEqual(moves, 2)
    }

    func testAWindowSaysWhatItsSystemKnows() {
        XCTAssertNil(window.isOccluded)
        XCTAssertNil(window.visibleScreenFrame)
        XCTAssertFalse(window.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10)))
        XCTAssertTrue(window.setCaptureExclusion(nil))
        let system = TestWindowSystem(occluded: false, visibleFrame: CGRect(x: 0, y: 25, width: 800, height: 575))
        window.system = system
        XCTAssertEqual(window.isOccluded, false)
        XCTAssertEqual(window.visibleScreenFrame, CGRect(x: 0, y: 25, width: 800, height: 575))
        XCTAssertTrue(window.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10)))
        XCTAssertEqual(system.rects, [CGRect(x: 0, y: 0, width: 10, height: 10)])
        window.isVisible = false
        XCTAssertEqual(window.isOccluded, true)
    }

    func testAMenuOrSheetOfTheSystemCoversTheWindow() {
        XCTAssertFalse(window.isCoveredBySheetOrMenu)
        let system = TestWindowSystem()
        window.system = system
        XCTAssertFalse(window.isCoveredBySheetOrMenu)
        system.covers = true
        XCTAssertTrue(window.isCoveredBySheetOrMenu)
    }

    func testAWindowTellsItsSystemItsTitleAndAsksWhetherItFillsTheScreen() {
        let shown = LoomPresentedWindow(size: CGSize(width: 50, height: 50)), system = TestWindowSystem()
        XCTAssertNil(window.isFullScreen)
        for window in [window, shown] {
            window.system = system
            window.title = "Chat"
            window.title = "Chat"
        }
        XCTAssertEqual(system.titles, ["Chat", "Chat"])
        shown.toggleFullScreen(nil)
        XCTAssertEqual(shown.isFullScreen, true)
        system.fullScreen = false
        XCTAssertEqual(shown.isFullScreen, false)
        XCTAssertEqual(window.isFullScreen, false)
    }

    func testAWindowOfTheAppAnswersForItsScreen() {
        final class AppWindow: LoomViewWindow {
            override var visibleScreenFrame: CGRect? { super.visibleScreenFrame ?? CGRect(x: 0, y: 0, width: 640, height: 480) }
        }
        let window: LoomViewWindow = AppWindow(size: CGSize(width: 50, height: 50))
        XCTAssertEqual(window.visibleScreenFrame, CGRect(x: 0, y: 0, width: 640, height: 480))
    }

    func testAWindowComesForwardWithoutTheKeys() {
        let shown = LoomPresentedWindow(size: CGSize(width: 50, height: 50))
        (shown.isVisible, shown.isKeyWindow, shown._canBecomeKey) = (false, false, false)
        shown.orderFrontRegardless()
        XCTAssertTrue(shown.isVisible)
        XCTAssertFalse(shown.isKeyWindow)
        XCTAssertFalse(shown.canBecomeKey)
        XCTAssertTrue(window.canBecomeKey)
    }

    func testALayerMovesWhileItSlidesButNotWhileItFades() {
        let now = LoomHostMotion.now
        defer { LoomHostMotion.now = now }
        var time = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { time }
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        layer.animateAlpha(from: 0, to: 1, duration: 0.2)
        XCTAssertFalse(layer.isMoving)
        layer.apply(.named("easeOut", 0.2), keyPath: "position", from: CGPoint(x: -50, y: 0), to: CGPoint.zero, additive: true)
        XCTAssertTrue(layer.isMoving)
        time += 1
        LoomHostMotion.advance(to: time)
        XCTAssertFalse(layer.isMoving)
    }
}
#endif
