import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ProgressTests: XCTestCase {
    func view(_ source: String) throws -> LoomView {
        return try rendered(source, width: 100, height: 100, encoded: true)
    }

    func testSliderPlaybackIgnoresASeekOutsideTheIntegerRange() throws {
        let v = try view("""
        state seek = 1.0
        ZStack { Slider(0.5, lineWidth: 4).linear([:]).playback(["duration": 10, "seek": seek]).frame(width: 80, height: 20) }
        """)
        for seek in [1e300, -1e300, Double.infinity, Double.nan] {
            v.runtime.set("seek", .double(seek))
            v.updateNow()
            XCTAssertNil(LoomLinearOptions.playback(.record(["duration": .int(10), "seek": .double(seek)]))?.seek)
        }
        XCTAssertEqual(LoomLinearOptions.playback(.record(["duration": .int(10), "seek": .double(2.9)]))?.seek, 2)
    }

    func testLinearPlaybackResumesWhenTheViewReturnsToAWindow() throws {
        let v = try view("""
        ZStack { Slider(0.1, min: 0, max: 1, lineWidth: 4).linear(["round": true]).playback(["duration": 1000, "offset": 100]).frame(width: 200, height: 20).id("s") }
        """)
        let bar = try XCTUnwrap((v.element(id: "s")?.renderObject as? BarLayer)?.linear)
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        XCTAssertNotNil(progress.animation(forKey: LoomLinearBar.widthKey))
        progress.removeAllAnimations()
        let window = makeWindow(v)
        let a = try XCTUnwrap(progress.animation(forKey: LoomLinearBar.widthKey) as? CABasicAnimation)
        XCTAssertEqual(a.timeOffset, 100)
        XCTAssertGreaterThan(a.beginTime, 0)
        window.contentView = nil
        window.close()
    }

    func testLinearPlaybackWithoutABeginKeepsItsStartWhenTheWidthChanges() throws {
        let bar = LoomLinearBar()
        var time: CFTimeInterval = 1000
        bar.now = { time }
        bar.motion(playback: .record(["duration": .double(30)]), fraction: 0, lineWidth: 4, bounds: CGRect(x: 0, y: 0, width: 200, height: 20), scale: 1, curve: nil)
        time += 10
        bar.layout(bounds: CGRect(x: 0, y: 0, width: 300, height: 20), scale: 1)
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        let a = try XCTUnwrap(progress.animation(forKey: LoomLinearBar.widthKey) as? CABasicAnimation)
        XCTAssertEqual(a.beginTime, 1000)
    }

    func testLinearPlaybackWithoutABeginDoesNotRunAgainAfterItsEnd() throws {
        let bar = LoomLinearBar()
        var time: CFTimeInterval = 1000
        bar.now = { time }
        let bounds = CGRect(x: 0, y: 0, width: 200, height: 20)
        for (elapsed, fraction) in [(0, 0), (31, 0.9), (32, 1)] as [(CFTimeInterval, CGFloat)] {
            time = 1000 + elapsed
            bar.motion(playback: .record(["duration": .double(30)]), fraction: fraction, lineWidth: 4, bounds: bounds, scale: 1, curve: nil)
        }
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        XCTAssertNil(progress.animation(forKey: LoomLinearBar.widthKey))
        XCTAssertFalse(bar.isPlaying)
    }

    func testALinearBarGlidesWithACurveAndStopsWithoutOne() throws {
        let bar = LoomLinearBar(), curve = LoomCurve(kind: .timing("linear"), duration: 0.3, delay: 0)
        let progress = try XCTUnwrap(bar.container.sublayers?.last)
        func move(_ fraction: CGFloat, _ curve: LoomCurve?, playback: Value = .null) -> CABasicAnimation? {
            bar.motion(playback: playback, fraction: fraction, lineWidth: 4, bounds: CGRect(x: 0, y: 0, width: 200, height: 20), scale: 1, curve: curve)
            return progress.animation(forKey: LoomLinearBar.widthKey) as? CABasicAnimation
        }
        XCTAssertNil(move(0.2, curve))
        let glide = try XCTUnwrap(move(0.8, curve))
        XCTAssertEqual(glide.keyPath, "bounds.size.width")
        XCTAssertEqual(glide.fromValue as? Double, 40)
        XCTAssertEqual(glide.toValue as? Double, 160)
        XCTAssertEqual(glide.duration, 0.3)
        XCTAssertNil(move(0.5, nil))
        XCTAssertEqual(progress.bounds.width, 100)
        XCTAssertNil(move(0.5, curve))
        XCTAssertEqual(move(0.5, curve, playback: .record(["duration": .double(30)]))?.toValue as? Double, 200)
        XCTAssertEqual(progress.bounds.width, 200)
    }

    func testTheScrubberOfALinearBarSlidesInAFifthOfASecond() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 12, height: 6, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let picture = try XCTUnwrap(context.makeImage()), host = LoomLayer(), bar = LoomLinearBar()
        bar.attach(to: host)
        let scrubber = try XCTUnwrap(host.sublayers?.last)
        func move(_ fraction: CGFloat, _ curve: LoomCurve?) -> CABasicAnimation? {
            var style = Style()
            style.linear = .record(["scrubber": .string("dot")])
            bar.configure(style, theme: .light, fraction: fraction, lineWidth: 4, bounds: CGRect(x: 0, y: 0, width: 200, height: 20), scale: 1, curve: curve, images: { _ in picture })
            return scrubber.animation(forKey: LoomLinearBar.positionKey) as? CABasicAnimation
        }
        XCTAssertNil(move(0.2, nil))
        XCTAssertEqual(scrubber.frame, CGRect(x: 34, y: 7, width: 12, height: 6))
        let slide = try XCTUnwrap(move(0.8, .spring(response: 0.5, bounce: 0)))
        XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue, CGPoint(x: 34, y: 7))
        XCTAssertEqual((slide.toValue as? NSValue)?.pointValue, CGPoint(x: 154, y: 7))
        XCTAssertEqual(slide.duration, 0.2)
        XCTAssertEqual(slide.timingFunction, CAMediaTimingFunction(name: .linear))
        XCTAssertNil(move(0.2, nil))
    }
}

#if DEBUG && os(macOS)
final class RustPageProgressTests: RustPageTestCase {
    private let rings = """
    state p = 0.1
    ScrollView {
        VStack(spacing: 0) {
            RadialProgress("fetching", progress: p).frame(width: 40, height: 40).background("#00000099").id("near")
            Rectangle().frame(width: 40, height: 300)
            RadialProgress("fetching", progress: p).frame(width: 40, height: 40).background("#00000099").id("far")
            Rectangle().frame(width: 40, height: 300)
        }
    }.frame(width: 100, height: 100).id("scroll")
    """

    func testProgressLayersAreReleased() throws {
        weak var weakView: LoomView?
        try autoreleasepool {
            let hand = try playPage("""
            state s = "fetching"
            ZStack { RadialProgress(s, progress: 0.4).frame(width: 40, height: 40).id("r"); InfiniteProgress().frame(width: 20, height: 20) }
            """, size: CGSize(width: 100, height: 100)) { hand in
                hand.view.runtime.set("s", .string("remote"))
                hand.view.updateNow()
                CATransaction.flush()
            }
            weakView = hand.view
        }
        let deadline = Date().addingTimeInterval(5)
        while weakView != nil && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(weakView)
    }

    private func arcs(in root: CALayer?) -> [CAShapeLayer] {
        guard let root else { return [] }
        return ((root as? CAShapeLayer).flatMap { $0.animation(forKey: "strokeEnd") != nil ? [$0] : nil } ?? []) + (root.sublayers ?? []).flatMap(arcs)
    }

    func testRingsSettleWhereverTheyAreInTheScroll() throws {
        _ = try playPage(rings, size: CGSize(width: 100, height: 100)) { hand in
            let view = hand.view, page = try XCTUnwrap(view.rustPage)
            let scroll = try XCTUnwrap(view.element(id: "scroll"))
            view.scroll(scroll, toOffset: 340, animated: false)
            view.updateNow()
            view.scroll(scroll, toOffset: 0, animated: false)
            view.updateNow()
            func shown() -> [CAShapeLayer] { arcs(in: page.shownContent ?? view.layer) }
            func resting(_ ring: CAShapeLayer) -> Bool { ring.strokeEnd == 0.9 && ring.presentation()?.strokeEnd == 0.9 }
            view.runtime.set("p", .double(0.9))
            view.updateNow()
            CATransaction.flush()
            XCTAssertEqual(shown().count, 2, "the ring in view and the ring far down the scroll")
            XCTAssertTrue(shown().allSatisfy { ($0.presentation()?.strokeEnd ?? 1) < 0.9 }, "both rings are still on their way")
            let deadline = Date().addingTimeInterval(5)
            while !shown().allSatisfy(resting) && Date() < deadline { hand.showFrame() }
            XCTAssertTrue(shown().allSatisfy(resting), "a ring never reached its progress")
            let landed = shown().map { $0.animation(forKey: "strokeEnd") }
            for _ in 0 ..< 6 {
                view.updateNow()
                CATransaction.flush()
                RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            }
            XCTAssertTrue(shown().allSatisfy(resting))
            XCTAssertEqual(zip(shown().map { $0.animation(forKey: "strokeEnd") }, landed).filter { $0 === $1 }.count, 2, "a ring at rest is animated again")
            XCTAssertFalse(view.frameClockRunning, "frames are still running for rings at rest")
        }
    }
}
#endif
