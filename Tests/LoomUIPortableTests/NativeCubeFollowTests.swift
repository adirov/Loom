#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomCoreAnimation
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

private final class PortableCubePage: LoomHostFramedControl {
    let view = LoomHostView(frame: .zero)
    var mountHost: LoomHost { view }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    func slotChanged(_ frame: CGRect) { view.frame = frame }
}

final class NativeCubeFollowTests: HeldMotionTestCase {
    private static let box = CGRect(x: 270, y: 20, width: 360, height: 640)
    private static let pageFrame = CGRect(x: 0, y: 0, width: 900, height: 700)
    private static let source = """
    state progress = 0.0
    state direction = "left"
    state settle = true
    state on = true
    state tick = 0
    state pages = ["a", "b"]
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 1 + tick, height: 1)
        ZStack(alignment: .topLeading) {
            for page in pages key page {
                Media("page:" + page).frame(width: 900, height: 700).backface(false).id(page)
            }
        }.frame(width: 900, height: 700).cube(on ? ["progress": progress, "direction": direction, "settle": settle, "box": [270, 20, 360, 640]] : nil).id("cube")
    }.frame(width: 900, height: 700)
    """

    private var windows: [LoomViewWindow] = []

    override func setUp() {
        super.setUp()
        advance(2)
    }

    override func tearDown() {
        LoomPortableInput.shared.reducesMotion = false
        for window in windows {
            for subview in window.root.subviews { subview.removeFromSuperview() }
        }
        windows = []
        advance(2)
        super.tearDown()
    }

    private func advance(_ seconds: Double) { pass(seconds) }

    private func host() throws -> (LoomView, LoomHostView, LoomHostView) {
        let document = try Document(data: LoomCompiler.compile(Self.source).encoded())
        let window = LoomViewWindow(size: Self.pageFrame.size)
        var pages: [String: LoomHostView] = [:]
        let view = LoomView(document: document, frame: Self.pageFrame, media: { element, _ in
            let page = PortableCubePage()
            pages[element.style.image] = page.view
            return page
        }, trust: .app, rendersInitially: false)
        window.root.addSubview(view)
        windows.append(window)
        view.updateNow()
        return (view, try XCTUnwrap(pages["page:a"]), try XCTUnwrap(pages["page:b"]))
    }

    private func show(_ progress: Double, in view: LoomView) {
        view.runtime.set("progress", .double(progress))
        view.updateNow()
    }

    private func expectedFrame(state: LoomCubeState, face index: Int, at progress: CGFloat, of view: LoomHostView) -> (frame: CGRect, scale: CGSize, pose: LoomCubeGeometry.FacePose) {
        let anchor = CGPoint(x: view.frame.midX, y: view.frame.midY)
        let pose = LoomCubeGeometry.facePose(state: state, face: index, at: progress, around: Self.box, in: Self.box, anchor: anchor)
        let scale = CGSize(width: hypot(pose.transform.a, pose.transform.b), height: hypot(pose.transform.c, pose.transform.d))
        let size = CGSize(width: view.frame.width * scale.width, height: view.frame.height * scale.height)
        let frame = CGRect(x: anchor.x + pose.transform.tx - size.width / 2, y: anchor.y + pose.transform.ty - size.height / 2, width: size.width, height: size.height)
        return (frame, scale, pose)
    }

    private func assertRect(_ actual: CGRect, _ expected: CGRect, accuracy: CGFloat = 1e-3, line: UInt = #line) {
        XCTAssertEqual(actual.minX, expected.minX, accuracy: accuracy, line: line)
        XCTAssertEqual(actual.minY, expected.minY, accuracy: accuracy, line: line)
        XCTAssertEqual(actual.width, expected.width, accuracy: accuracy, line: line)
        XCTAssertEqual(actual.height, expected.height, accuracy: accuracy, line: line)
    }

    func testHostedStoryPagesFollowCubeDragInBothDirections() throws {
        let (view, a, b) = try host()
        XCTAssertEqual(a.frame, Self.pageFrame)
        XCTAssertEqual(b.frame, Self.pageFrame)
        XCTAssertFalse(a.isHidden)
        XCTAssertTrue(b.isHidden)
        XCTAssertTrue(view.hitTest(CGPoint(x: 450, y: 350)) === a)

        view.runtime.set("settle", .bool(false))
        for direction in ["left", "right"] {
            let state = try XCTUnwrap(LoomCubeState(.record(["direction": .string(direction), "box": .list([270, 20, 360, 640].map(Value.double))])))
            for progress in [0.0, 0.1, 0.35, 0.5, 0.8, 1.0] {
                view.runtime.set("direction", .string(direction))
                show(progress, in: view)
                XCTAssertEqual(a.frame, Self.pageFrame)
                XCTAssertEqual(b.frame, Self.pageFrame)
                for (index, page) in [a, b].enumerated() {
                    let expected = expectedFrame(state: state, face: index, at: CGFloat(progress), of: page)
                    XCTAssertEqual(page.isHidden, !expected.pose.isVisible, "\(direction) \(progress) face \(index)")
                    if expected.pose.isVisible {
                        assertRect(page.shownFrame, expected.frame)
                        XCTAssertEqual(page.shownScale.width, expected.scale.width, accuracy: 1e-4)
                        XCTAssertEqual(page.shownScale.height, expected.scale.height, accuracy: 1e-4)
                        XCTAssertEqual(page.shownOpacity, Double(expected.pose.opacity), accuracy: 1e-4)
                        XCTAssertEqual(try XCTUnwrap(page.layer?.presentation()).frame.minX, expected.frame.minX, accuracy: 1e-3)
                    } else {
                        XCTAssertEqual(page.shownOpacity, 0, accuracy: 1e-6)
                    }
                }
            }
            XCTAssertTrue(view.hitTest(CGPoint(x: 450, y: 350)) === b)
        }
    }

    func testNearEdgeBackfaceIsHiddenEvenWithPositiveOpacity() throws {
        let (view, a, b) = try host()
        view.runtime.set("settle", .bool(false))
        show(0.01, in: view)
        XCTAssertFalse(a.isHidden)
        XCTAssertTrue(b.isHidden)
        XCTAssertEqual(b.shownOpacity, 0, accuracy: 1e-6)

        show(0.99, in: view)
        XCTAssertTrue(a.isHidden)
        XCTAssertEqual(a.shownOpacity, 0, accuracy: 1e-6)
        XCTAssertFalse(b.isHidden)
    }

    func testSettleAnimatesOverQuarterSecondAndHidesOutgoingFace() throws {
        let (view, a, b) = try host()
        let state = try XCTUnwrap(LoomCubeState(.record(["direction": .string("left"), "box": .list([270, 20, 360, 640].map(Value.double))])))
        show(0.3, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)

        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)
        XCTAssertFalse(a.isHidden)
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(Set(a.layer?.animationKeys() ?? []), [LoomCubeTurn.key, LoomCubeTurn.fadeKey])
        XCTAssertEqual(Set(b.layer?.animationKeys() ?? []), [LoomCubeTurn.key, LoomCubeTurn.fadeKey])

        advance(0.05)
        view.runtime.set("tick", .int(1))
        view.updateNow()
        XCTAssertFalse(a.isHidden)
        XCTAssertEqual(Set(a.layer?.animationKeys() ?? []), [LoomCubeTurn.key, LoomCubeTurn.fadeKey])

        advance(0.075)
        let step = Int(0.5 * Double(LoomCubeTurn.samples))
        let midProgress = LoomCubeTurnPlan.frames(from: 0.3, to: 1.0) { $0 }[step]
        assertRect(a.shownFrame, expectedFrame(state: state, face: 0, at: midProgress, of: a).frame)
        assertRect(b.shownFrame, expectedFrame(state: state, face: 1, at: midProgress, of: b).frame)
        XCTAssertGreaterThan(b.shownOpacity, 0.65)
        XCTAssertLessThan(b.shownOpacity, 0.95)
        XCTAssertEqual(a.shownOpacity + b.shownOpacity, 1, accuracy: 1e-4)

        advance(0.115)
        XCTAssertEqual(a.shownOpacity, 0, accuracy: 1e-6)

        advance(0.02)
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertNil(a.layer?.animationKeys())
        XCTAssertNil(b.layer?.animationKeys())
        XCTAssertTrue(a.isHidden)
        XCTAssertEqual(a.shownOpacity, 0, accuracy: 1e-6)
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(b.shownFrame, Self.pageFrame)
        XCTAssertEqual(b.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(b.shownOpacity, 1, accuracy: 1e-6)
    }

    func testDragCancelsInFlightSettle() throws {
        let (view, a, b) = try host()
        show(0.3, in: view)
        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)

        advance(0.05)
        view.runtime.set("settle", .bool(false))
        show(0.5, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertNil(a.layer?.animationKeys())
        XCTAssertNil(b.layer?.animationKeys())
        XCTAssertEqual(a.shownOpacity, 0.5, accuracy: 1e-4)
        XCTAssertEqual(b.shownOpacity, 0.5, accuracy: 1e-4)

        view.runtime.set("settle", .bool(true))
        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)
        advance(0.05)
        show(0.4, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertEqual(a.shownOpacity, 0.6, accuracy: 1e-4)
        XCTAssertEqual(b.shownOpacity, 0.4, accuracy: 1e-4)
    }

    func testReducedMotionSnapsWithoutAnimating() throws {
        LoomPortableInput.shared.reducesMotion = true
        let (view, a, b) = try host()
        show(0.3, in: view)
        show(1.0, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertNil(a.layer?.animationKeys())
        XCTAssertNil(b.layer?.animationKeys())
        XCTAssertTrue(a.isHidden)
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(b.shownFrame, Self.pageFrame)
        XCTAssertEqual(b.shownOpacity, 1, accuracy: 1e-6)
    }

    func testCleanupResetsWhenCubeRemovedOrPageUnmountedOrReleased() throws {
        let (view, a, b) = try host()
        show(0.3, in: view)
        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)

        view.runtime.set("on", .bool(false))
        view.updateNow()
        XCTAssertFalse(LoomHostMotion.isRunning)
        for page in [a, b] {
            XCTAssertNil(page.layer?.animationKeys())
            XCTAssertFalse(page.isHidden)
            XCTAssertEqual(page.shownFrame, Self.pageFrame)
            XCTAssertEqual(page.shownScale, CGSize(width: 1, height: 1))
            XCTAssertEqual(page.shownOpacity, 1, accuracy: 1e-6)
        }

        view.runtime.set("on", .bool(true))
        view.runtime.set("settle", .bool(false))
        show(0.0, in: view)
        XCTAssertTrue(b.isHidden)
        view.runtime.set("pages", .list([.string("a")]))
        view.updateNow()
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(b.shownOpacity, 1, accuracy: 1e-6)

        show(0.5, in: view)
        XCTAssertLessThan(a.shownScale.width, 0.9)
        let elementA = try XCTUnwrap(view.element(id: "a"))
        XCTAssertTrue(view.releaseNative(for: elementA) === a)
        XCTAssertFalse(a.isHidden)
        XCTAssertEqual(a.shownFrame, Self.pageFrame)
        XCTAssertEqual(a.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(a.shownOpacity, 1, accuracy: 1e-6)
    }

    func testRegularMediaControlWithoutExplicitBoxFollowsShiftedCube() throws {
        let source = """
        state progress = 0.4
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Media("first").frame(width: 200, height: 120)
                Media("second").frame(width: 200, height: 120)
            }.frame(width: 200, height: 120).margin(leading: 40, top: 30).cube(["progress": progress, "direction": "right", "settle": false])
        }.frame(width: 300, height: 200)
        """
        let window = LoomViewWindow(size: CGSize(width: 300, height: 200))
        var hosts: [String: LoomHostView] = [:]
        let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, media: { element, _ in
            let host = LoomHostView(frame: .zero)
            hosts[element.style.image] = host
            return LoomHostedControl(host)
        }, trust: .app, rendersInitially: false)
        window.root.addSubview(view)
        windows.append(window)
        view.updateNow()
        let first = try XCTUnwrap(hosts["first"]), second = try XCTUnwrap(hosts["second"])
        let expectedSlot = CGRect(x: 40, y: 30, width: 200, height: 120)
        XCTAssertEqual(first.frame, expectedSlot)
        XCTAssertEqual(second.frame, expectedSlot)
        XCTAssertGreaterThan(first.shownFrame.midX, expectedSlot.midX)
        XCTAssertLessThan(second.shownFrame.midX, expectedSlot.midX)
        XCTAssertLessThan(first.shownScale.width, 0.9)
        XCTAssertLessThan(second.shownScale.width, 0.9)
        XCTAssertEqual(first.shownOpacity, 0.6, accuracy: 1e-4)
        XCTAssertEqual(second.shownOpacity, 0.4, accuracy: 1e-4)
    }
}
#endif
