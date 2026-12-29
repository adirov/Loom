#if DEBUG || LOOM_TEST_CLOCK
import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class PointerTransformTests: XCTestCase {
    @MainActor func testASpecificationWithoutControlsIsUsedAsWritten() throws {
        let value: Value = ["reference": "tile", "pitch": 6, "yaw": 6]
        let split = LoomPointerTransformControls.split(value)
        XCTAssertEqual(split.specification, value)
        XCTAssertEqual(split.controls, LoomPointerTransformControls())
        let controlled = LoomPointerTransformControls.split(["reference": "tile", "roll": 9, "suspended": true, "frozen": false])
        XCTAssertEqual(controlled.specification, ["reference": "tile"])
        XCTAssertEqual(controlled.controls, LoomPointerTransformControls(roll: .pi, suspended: true, frozen: false))
    }

    @MainActor private func rustView(_ source: String, size: CGSize) throws -> LoomView {
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { throw XCTSkip("Tests animated pointer motion") }
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        return LoomView(document: document, frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
    }

    @MainActor func testAWindowDeallocatedUnderARunningClockIsNotObservedAgain() throws {
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.assumeVisible = false }
        let view = try rustView("""
        import time
        state clock = 0 from time.frame(0, nil, true, true)
        ZStack {
            Rect().fill("blue").frame(width: 100, height: 64).pointerTransform(reference: "tile", pitch: 6, yaw: 6, perspective: 800, returnSpring: 0).id("face")
            Rect().fill("red").frame(width: clock > 0 ? 10 : 11, height: 10)
        }.frame(width: 200, height: 120).id("tile")
        """, size: CGSize(width: 200, height: 120))
        weak var gone: NSWindow?
        autoreleasepool {
            let window = makeWindow(view)
            view.updateNow()
            XCTAssertEqual(view.rustPage?.isLive, true)
            gone = window
            send(.mouseMoved, to: view, CGPoint(x: 150, y: 30), at: ProcessInfo.processInfo.systemUptime)
            view.rustPage?.flushPendingSync()
            XCTAssertTrue(view.frameClockRunning)
        }
        XCTAssertNil(gone)
        XCTAssertNil(view.window)
        XCTAssertFalse(view.frameClockRunning)
        let next = makeWindow(view)
        XCTAssertTrue(view.frameClockRunning, "the clock runs again in the next window")
        next.contentView = nil
        XCTAssertFalse(view.frameClockRunning)
    }

    @MainActor func testPointerFramesReplayBitForBit() throws {
        guard #available(macOS 10.15, *) else { throw XCTSkip("Metal readback requires macOS 10.15") }
        let source = """
        ZStack {
            Rect().fill("blue").frame(width: 60, height: 40).pointerTransform(reference: "tile", pitch: 18, yaw: 22, perspective: 200)
            Circle().fill("red").frame(width: 12, height: 12).pointerTransform(reference: "tile", parallaxX: 8, parallaxY: 8)
        }.frame(width: 80, height: 60).id("tile")
        """
        func record() throws -> [[UInt8]] {
            let size = CGSize(width: 80, height: 60)
            let view = try rustView(source, size: size)
            let probe = try SurfacePixelProbe(size: size, scale: 1)
            probe.root.addSublayer(try XCTUnwrap(view.layer))
            let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 120))
            XCTAssertEqual(view.rustPage?.isLive, true)
            var samples = [[UInt8]]()
            for i in 0..<120 {
                if i < 64 {
                    send(.mouseMoved, to: view, CGPoint(x: 8 + i, y: 50 - i / 2), at: clock.time)
                }
                if i == 64 {
                    view.mouseExited(with: event(view, .mouseMoved, CGPoint(x: 71, y: 19), clicks: 0, pressure: 0, at: clock.time))
                }
                clock.advance()
                if i % 8 == 0 { samples.append(try probe.pixels()) }
            }
            return samples
        }
        let frames = try record()
        XCTAssertGreaterThan(Set(frames).count, 8)
        XCTAssertTrue(try record() == frames)
    }

    @MainActor func testRoundedClipOfATransformFollowingNativeUsesTheUnposedAncestor() throws {
        let probe = EmptyControl(followsTransforms: true)
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Media("probe").frame(width: 200, height: 120)
            }.frame(width: 200, height: 120).cornerRadius(20).clip()
                .transform(matrix: [0.75, 0, 0, 0, 0, 0.75, 0, 0, 0, 0, 1, -0.0005, 25, 15, 0, 1]).id("face")
        }.frame(width: 200, height: 120).id("card")
        """
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 200, height: 120), trust: .app, rendersInitially: false)
        view.media = { element, _ in element.style.image == "probe" ? probe : nil }
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        let probeLayer = try XCTUnwrap(probe.view.layer)
        XCTAssertFalse(CATransform3DIsIdentity(probeLayer.transform))
        let mask = try XCTUnwrap(probeLayer.mask as? CAShapeLayer)
        let path = try XCTUnwrap(mask.path)
        XCTAssertEqual(path.boundingBoxOfPath.origin.x, 0, accuracy: 1e-6)
        XCTAssertEqual(path.boundingBoxOfPath.origin.y, 0, accuracy: 1e-6)
        XCTAssertEqual(path.boundingBoxOfPath.width, 200, accuracy: 1e-6)
        XCTAssertEqual(path.boundingBoxOfPath.height, 120, accuracy: 1e-6)
    }

    @MainActor func testANativeThatClipsItselfToTheRoundedAncestorGetsNoMask() throws {
        final class Probe: LoomNativeControl {
            let view = NSView()
            var radius: CGFloat = 20
            var followsAncestorTransforms: Bool { true }
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {
                view.wantsLayer = true
                view.layer?.cornerRadius = radius
                view.layer?.masksToBounds = true
            }
        }
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Media("probe").frame(width: 200, height: 120)
            }.frame(width: 200, height: 120).cornerRadius(20).clip()
                .transform(matrix: [0.75, 0, 0, 0, 0, 0.75, 0, 0, 0, 0, 1, -0.0005, 25, 15, 0, 1]).id("face")
        }.frame(width: 200, height: 120).id("card")
        """
        for (radius, masked) in [(CGFloat(20), false), (CGFloat(8), true)] {
            let probe = Probe()
            probe.radius = radius
            let document = try Document(data: LoomCompiler.compile(source).encoded())
            let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 200, height: 120), trust: .app, rendersInitially: false)
            view.media = { element, _ in element.style.image == "probe" ? probe : nil }
            let window = makeWindow(view)
            view.updateNow()
            let probeLayer = try XCTUnwrap(probe.view.layer)
            XCTAssertFalse(CATransform3DIsIdentity(probeLayer.transform))
            XCTAssertEqual(probeLayer.mask != nil, masked, "radius \(radius)")
            window.close()
        }
    }
}
#endif
