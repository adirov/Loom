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

    private final class System: LoomWindowSystem {
        var rects: [CGRect?] = [], titles: [String] = [], fills: Bool?
        func isFullScreen(_: LoomViewWindow) -> Bool? { fills }
        func titleChanged(of window: LoomViewWindow) { titles.append(window.title) }
        func isOccluded(_: LoomViewWindow) -> Bool? { false }
        func visibleScreenFrame(of _: LoomViewWindow) -> CGRect? { CGRect(x: 0, y: 25, width: 800, height: 575) }
        func setCaptureExclusion(_ rect: CGRect?, of _: LoomViewWindow) -> Bool { rects.append(rect); return true }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private let parent = Catcher(frame: CGRect(x: 10, y: 20, width: 180, height: 180))

    override func setUp() { window.root.addSubview(parent) }

    private func event(_ kind: LoomEventKind, dy: CGFloat = 0) -> InputEventStub {
        let event = InputEventStub(dy: dy)
        (event.eventKind, event.locationInWindow) = (kind, CGPoint(x: 15, y: 30))
        return event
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

    func testAScrollViewTakesTheScrollOfItsContentUntilItsEnd() {
        let scroll = ScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100)), content = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 130))
        parent.addSubview(scroll)
        scroll.documentView = content
        content.deliver(event(.scroll, dy: -40))
        XCTAssertEqual(scroll.offset, CGPoint(x: 0, y: 30))
        XCTAssertEqual(parent.kinds, [])
        content.deliver(event(.scroll, dy: -40))
        XCTAssertEqual(parent.kinds, [.scroll])
        content.scrollWheel(with: event(.scroll, dy: 40))
        XCTAssertEqual(scroll.offset, CGPoint(x: 0, y: 0))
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
        let system = System()
        window.system = system
        XCTAssertEqual(window.isOccluded, false)
        XCTAssertEqual(window.visibleScreenFrame, CGRect(x: 0, y: 25, width: 800, height: 575))
        XCTAssertTrue(window.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10)))
        XCTAssertEqual(system.rects, [CGRect(x: 0, y: 0, width: 10, height: 10)])
        window.isVisible = false
        XCTAssertEqual(window.isOccluded, true)
    }

    func testAWindowTellsItsSystemItsTitleAndAsksWhetherItFillsTheScreen() {
        let shown = LoomPresentedWindow(size: CGSize(width: 50, height: 50)), system = System()
        XCTAssertNil(window.isFullScreen)
        for window in [window, shown] {
            window.system = system
            window.title = "Chat"
            window.title = "Chat"
        }
        XCTAssertEqual(system.titles, ["Chat", "Chat"])
        shown.toggleFullScreen(nil)
        XCTAssertEqual(shown.isFullScreen, true)
        system.fills = false
        XCTAssertEqual(shown.isFullScreen, false)
        XCTAssertEqual(window.isFullScreen, false)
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
        var time = 100.0
        LoomHostMotion.now = { time }
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        layer.animateAlpha(from: 0, to: 1, duration: 0.2)
        XCTAssertFalse(layer.isMoving)
        layer.animatePosition(from: CGPoint(x: 0, y: 0), to: CGPoint(x: 50, y: 0), duration: 0.2)
        XCTAssertTrue(layer.isMoving)
        time = 101
        LoomHostMotion.advance(to: time)
        XCTAssertFalse(layer.isMoving)
    }
}
#endif
