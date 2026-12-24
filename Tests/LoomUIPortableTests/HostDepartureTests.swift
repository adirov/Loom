#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class HostDepartureTests: XCTestCase {
    private static var clock = 0.0
    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private lazy var view: LoomHostView = {
        let view = LoomHostView(frame: CGRect(x: 40, y: 20, width: 100, height: 60))
        window.root.addSubview(view)
        return view
    }()

    override func setUp() {
        super.setUp()
        Self.clock = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { Self.clock }
    }

    override func tearDown() {
        wait(10)
        LoomHostMotion.now = { LoomHostClock.now }
        super.tearDown()
    }

    private func wait(_ seconds: Double) {
        Self.clock += seconds
        LoomHostMotion.advance(to: Self.clock)
    }

    func testARemovedHostFadesOutFirstAndKeepsItsOpacity() {
        var ends: [Bool] = []
        view.alphaValue = 0.8
        performSubviewRemoval(view, animated: true, duration: 1) { [unowned self] in ends.append($0); XCTAssertNotNil(view.superview) }
        wait(0.5)
        XCTAssertGreaterThan(view.shownOpacity, 0)
        XCTAssertLessThan(view.shownOpacity, 0.4)
        XCTAssertEqual([view.alphaValue, view.shownFrame.width], [0.8, 100])
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 90, y: 50)) === view)
        XCTAssertEqual(ends, [])
        wait(0.6)
        XCTAssertEqual(ends, [true])
        XCTAssertNil(view.superview)
        XCTAssertEqual(view.shownOpacity, 0.8, accuracy: 1e-6)
    }

    func testAHostCanShrinkAroundItsMiddleWhileItLeaves() {
        performSubviewRemoval(view, animated: true, duration: 1, scale: true)
        wait(0.5)
        let scale = 0.01 + 0.99 * view.shownOpacity
        XCTAssertLessThan(scale, 0.5)
        XCTAssertEqual(Double(view.shownScale.width), scale, accuracy: 1e-6)
        XCTAssertEqual(Double(view.shownFrame.width), 100 * scale, accuracy: 1e-6)
        XCTAssertEqual(Double(view.shownFrame.height), 60 * scale, accuracy: 1e-6)
        XCTAssertEqual(Double(view.shownFrame.midX), 90, accuracy: 1e-6)
        XCTAssertEqual(Double(view.shownFrame.midY), 50, accuracy: 1e-6)
        wait(0.6)
        XCTAssertNil(view.superview)
        XCTAssertEqual(view.shownFrame, view.frame)
    }

    func testARemovalThatIsCutShortStillAnswersOnce() {
        var ends: [Bool] = []
        performSubviewRemoval(view, animated: true) { ends.append($0) }
        view.removeFromSuperview()
        XCTAssertEqual(ends, [false])
        window.root.addSubview(view)
        wait(1)
        XCTAssertEqual(ends, [false])
        XCTAssertNotNil(view.superview)
        XCTAssertEqual(view.shownOpacity, 1)
        performSubviewRemoval(view, animated: false) { ends.append($0) }
        XCTAssertNil(view.superview)
        XCTAssertEqual(ends, [false])
    }
}
#endif
