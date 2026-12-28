#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomCoreAnimation
import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class WindowRedrawTests: HeldMotionTestCase {
    private let first = LoomViewWindow(size: CGSize(width: 100, height: 100)), second = LoomViewWindow(size: CGSize(width: 100, height: 100))
    private var everywhere = 0, asked: [ObjectIdentifier] = []

    override func setUp() {
        super.setUp()
        let previous = (LoomHostMotion.onNeedsFrame, LoomHostMotion.onNeedsWindowFrame)
        addTeardownBlock { (LoomHostMotion.onNeedsFrame, LoomHostMotion.onNeedsWindowFrame) = previous }
        LoomHostMotion.onNeedsFrame = { [unowned self] in everywhere += 1 }
        LoomHostMotion.onNeedsWindowFrame = { [unowned self] in asked.append(ObjectIdentifier($0)) }
    }

    private func windows(_ change: () -> Void) -> Set<ObjectIdentifier> {
        (everywhere, asked) = (0, [])
        change()
        XCTAssertEqual(everywhere, 0)
        return Set(asked)
    }

    private func hostedLayer(in window: LoomViewWindow) -> SimpleLayer {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50))
        window.root.addSubview(LoomLayerView(layer))
        return layer
    }

    private func moves(_ window: LoomViewWindow) -> Bool { LoomHostMotion.isRunning(in: window) }

    func testAChangedViewAsksOnlyItsWindow() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), only: Set = [ObjectIdentifier(first)]
        first.root.addSubview(view)
        for change in [{ view.frame.origin.x = 5 }, { view.masksToBounds = false }, { view.cornerRadius = 12 }, { view.maskedCorners = [] }, { view.backgroundColor = .black }] {
            XCTAssertEqual(windows(change), only)
            XCTAssertEqual(asked.count, 1)
            XCTAssertTrue(windows(change).isEmpty)
        }
        XCTAssertEqual(windows { view.removeFromSuperview() }, only)
        everywhere = 0
        view.backgroundColor = .clear
        XCTAssertEqual(everywhere, 1)
    }

    func testAChangedLayerAsksOnlyItsWindow() {
        let layer = hostedLayer(in: second), child = SimpleLayer(frame: layer.bounds), mask = SimpleLayer(frame: layer.bounds), only: Set = [ObjectIdentifier(second)]
        layer.addSublayer(child)
        child.mask = mask
        for changed in [layer, child, mask] { XCTAssertEqual(windows { changed.backgroundColor = .black }, only) }
    }

    func testASlowPictureSharesTheFrameThatALinkBringsSoon() throws {
        let layer = hostedLayer(in: first), driving = LoomWindowFrames.driving, only: Set = [ObjectIdentifier(first)]
        let frames = LoomWindowFrames(now: { [unowned self] in now }) { _ in }
        LoomWindowFrames.driving = { [unowned self] in $0 === first ? frames : nil }
        defer { LoomWindowFrames.driving = driving }
        func change(after seconds: Double) -> Set<ObjectIdentifier> {
            now += seconds
            return windows { layer.contents = nil }
        }
        XCTAssertEqual(change(after: 0.033), only)
        let link = try XCTUnwrap(frames.makeDisplayLink { _ in })
        link.setRate(LoomFrameRatePreference(minimum: 60, maximum: 60, preferred: 60))
        func step() {
            now += 1.0 / 120
            frames.step(at: now, refresh: 1.0 / 120)
        }
        step()
        XCTAssertEqual(change(after: 0.008), [])
        XCTAssertEqual(change(after: 0.004), only)
        XCTAssertEqual(windows { layer.position.x += 1 }, only)
        XCTAssertEqual(change(after: 0.05), only)
        for _ in 0..<3 { step() }
        XCTAssertEqual(change(after: 0.004), [])
        link.setRate(LoomFrameRatePreference(minimum: 10, maximum: 10, preferred: 10))
        for _ in 0..<3 { step() }
        XCTAssertEqual(change(after: 0.004), only)
        link.invalidate()
        XCTAssertEqual(change(after: 0.033), only)
    }

    func testAPictureThatWaitsForALinkIsDrawnWhenTheLinkEnds() throws {
        let layer = hostedLayer(in: first), other = hostedLayer(in: second), driving = LoomWindowFrames.driving, only: Set = [ObjectIdentifier(first)]
        let frames = LoomWindowFrames(now: { [unowned self] in now }) { _ in }
        LoomWindowFrames.driving = { [unowned self] in $0 === first ? frames : nil }
        defer { LoomWindowFrames.driving = driving }
        for isDrawn in [false, true] {
            var link = try XCTUnwrap(frames.makeDisplayLink { _ in }) as LoomDisplayLink?
            now += 0.033
            frames.step(at: now, refresh: 1.0 / 120)
            XCTAssertEqual(windows { layer.contents = nil }, [])
            XCTAssertEqual(windows { other.contents = nil }, [ObjectIdentifier(second)])
            if isDrawn { frames.step(at: now + 0.008, refresh: 1.0 / 120) }
            XCTAssertEqual(windows { if isDrawn { link?.invalidate() } else { link = nil } }, isDrawn ? [] : only)
        }
        let link = try XCTUnwrap(frames.makeDisplayLink { _ in })
        now += 0.033
        layer.contents = nil
        let own = (0..<120).filter { _ in
            now += 1.0 / 120
            frames.step(at: now, refresh: 1.0 / 120)
            return windows { layer.contents = nil } == only
        }
        XCTAssertEqual(own.count, 120)
        link.invalidate()
    }

    func testOnlyTheWindowOfAMovingViewKeepsDrawing() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), timing = LoomAnimationTiming(kind: .timing("easeOut"), duration: 0.01, delay: 0)
        first.root.addSubview(view)
        for start in [{ view.slide(from: CGPoint(x: 20, y: 0), timing, completion: nil) }, { view.fade(from: 0, to: 1, timing, completion: nil) }] {
            start()
            pass(0.005)
            XCTAssertTrue(moves(first))
            XCTAssertFalse(moves(second))
            pass(0.01)
            XCTAssertFalse(moves(first))
        }
    }

    func testOnlyTheWindowOfAMovingLayerKeepsDrawing() {
        let layer = hostedLayer(in: first), other = hostedLayer(in: second)
        layer.animateAlpha(from: 0, to: 1, duration: 0.01)
        pass(0.005)
        XCTAssertTrue(moves(first))
        XCTAssertFalse(moves(second))
        other.play(for: 0.03, holds: false) { _ in LoomLayerKeyframes.Pose() }
        pass(0.01)
        XCTAssertFalse(moves(first))
        XCTAssertTrue(moves(second))
        other.removeKeyframes()
        XCTAssertFalse(moves(second))
    }

    func testAPressAsksOnlyItsWindow() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 50, height: 50), trust: .app)
        first.root.addSubview(view)
        let press = try XCTUnwrap(LoomPressScale(0.5, pressed: true, isDown: false))
        XCTAssertEqual(windows { view.press(press) }, [ObjectIdentifier(first)])
        XCTAssertTrue(moves(first))
        XCTAssertFalse(moves(second))
        XCTAssertEqual(windows { pass(0.05) }, [ObjectIdentifier(first)])
    }

    func testALayerAnimationThatWaitsLetsItsWindowRestAndWakesOnlyThatWindow() {
        let later = LoomHostMotion.later, layer = hostedLayer(in: first), other = hostedLayer(in: second)
        var alarms: [() -> Void] = []
        LoomHostMotion.later = { alarms.append($1) }
        defer { LoomHostMotion.later = later }
        layer.apply(.timed(.named("linear"), duration: 0.5, delay: 1), keyPath: "opacity", from: 0, to: 1)
        let waiting = alarms
        XCTAssertFalse(waiting.isEmpty)
        other.animateAlpha(from: 0, to: 1, duration: 5)
        pass(0.5)
        XCTAssertFalse(moves(first))
        XCTAssertTrue(moves(second))
        now += 0.6
        XCTAssertEqual(windows { waiting.forEach { $0() } }, [ObjectIdentifier(first)])
        XCTAssertTrue(moves(first))
        for layer in [layer, other] { layer.removeAllAnimations() }
        XCTAssertFalse(moves(first))
        XCTAssertFalse(moves(second))
    }

    func testAMotionWithoutAWindowKeepsEveryWindowDrawing() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        view.slide(from: CGPoint(x: 20, y: 0), LoomAnimationTiming(kind: .timing("easeOut"), duration: 0.01, delay: 0), completion: nil)
        XCTAssertTrue(moves(first))
        XCTAssertTrue(moves(second))
        first.root.addSubview(view)
        XCTAssertTrue(moves(first))
        XCTAssertFalse(moves(second))
        view.stopSliding()
        XCTAssertFalse(moves(first))
    }
}
#endif
