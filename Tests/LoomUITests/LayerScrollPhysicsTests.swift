import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LayerScrollPhysicsTests: VisibleWindowTestCase {
    private let frame = 1.0 / 120
    private var clock = 1000.0

    override func setUp() { super.setUp(); clock = 1000 }

    private func makeSurface(rows: Int = 300, height: CGFloat = 400, modifier: String = "") throws -> (LoomView, NSWindow, Element) {
        let source = """
        ScrollView {
            VStack(spacing: 0) {
                for i in range(\(rows)) { Text("Row \\(i)").frame(height: 40).fillWidth() }
            }
        }\(modifier)
        """
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: height))
        let view = try loomView(source, width: 300, height: height)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        _ = try XCTUnwrap(view.scrollContentLayers(of: scroll).first)
        return (view, window, scroll)
    }

    private func make(rows: Int = 300, height: CGFloat = 400, modifier: String = "") throws -> (LoomView, NSWindow, Element, ScrollLayer) {
        let (view, window, scroll) = try makeSurface(rows: rows, height: height, modifier: modifier)
        return (view, window, scroll, try XCTUnwrap(scroll.renderObject as? ScrollLayer))
    }

    private func send(_ view: LoomView, _ dy: CGFloat, dx: CGFloat = 0, phase: Int64 = 0, momentum: Int64 = 0, scrollCount: Int64 = 0) throws {
        let e = try event(dy, dx: dx, phase: phase, momentum: momentum, scrollCount: scrollCount, at: clock)
        XCTAssertEqual(e.momentumPhase.rawValue, UInt(momentum == 3 ? 8 : momentum == 2 ? 4 : momentum == 1 ? 1 : 0))
        view.scrollWheel(with: e, at: CGPoint(x: 100, y: 100))
    }

    private func advance(_ view: LoomView, frames: Int = 1) {
        for _ in 0..<frames {
            clock += frame
            view.layerScrollMotion.tick(frame)
        }
    }

    private func flick(_ view: LoomView, speed: CGFloat, events: Int = 10, restBeforeLift: Double = 0, scrollCount: Int64 = 0) throws {
        try send(view, 0, phase: 128)
        clock += frame
        let step = -speed * CGFloat(frame)
        try send(view, step, phase: 1, scrollCount: scrollCount)
        view.layerScrollMotion.tick(frame)
        for _ in 1..<events {
            clock += frame
            try send(view, step, phase: 2, scrollCount: scrollCount)
            view.layerScrollMotion.tick(frame)
        }
        clock += frame + restBeforeLift
        try send(view, 0, phase: 4, scrollCount: scrollCount)
    }

    private struct Recording: Decodable {
        let origin, velocity, durationUntilStop, destinationOrigin: Double
        let positions: [Double]
    }

    private func recordings(_ group: String) throws -> [Recording] {
        let tests = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        let data = try Data(contentsOf: tests.appendingPathComponent("Fixtures/swift-glide.json"))
        return try XCTUnwrap(JSONDecoder().decode([String: [Recording]].self, from: data)[group])
    }

    func testThePlanIsTheCatesMomentumInScrollSpace() throws {
        let cases: [(x0: CGFloat, v: CGFloat, maxY: CGFloat)] = [
            (1000, 3000, 20000), (1000, -3000, 20000), (9500, 4000, 10000), (2000, 2500, 100000),
            (-80, 0, 5000), (5080, 1500, 5000), (300, -400, 5000), (0, -2000, 5000), (-21, -600, 1600), (1609, 0, 1600),
        ]
        let recorded = try recordings("basic")
        XCTAssertEqual(recorded.count, cases.count)
        for (index, c) in cases.enumerated() {
            let plan = LoomGlidePlan(at: 10, from: c.x0, velocity: c.v, maxY: c.maxY, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2)
            let model = recorded[index]
            XCTAssertEqual(plan.anchor, model.origin)
            XCTAssertEqual(plan.initialVelocity, model.velocity)
            let label = "x0=\(c.x0) v=\(c.v)"
            XCTAssertEqual(plan.finish, 10 + model.durationUntilStop, accuracy: 1e-12, label)
            XCTAssertEqual(Double(plan.rest), model.destinationOrigin, accuracy: 1e-9, label)
            for i in 0...Int(model.durationUntilStop * 1000) + 5 {
                let t = Double(i) / 1000
                XCTAssertEqual(Double(plan.offset(at: 10 + t)), model.positions[i], accuracy: 1e-9, "\(label) t=\(t)")
            }
        }
    }

    func testTranslatingThePlanByWholePointsKeepsItsStartTimeAndDestination() {
        let plan = LoomGlidePlan(at: 10, from: 1000.25, velocity: 2800, maxY: 20000, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2)
        let moved = plan.translated(by: 37, maxY: 20037)
        XCTAssertEqual(moved.anchorTime, plan.anchorTime)
        XCTAssertEqual(moved.finish, plan.finish, accuracy: 1e-12)
        XCTAssertEqual(moved.rest, plan.rest + 37)
        for t in stride(from: 10.0, through: plan.finish, by: 0.0173) {
            XCTAssertEqual(moved.offset(at: t), plan.offset(at: t) + 37)
        }
    }

    func testTranslatingThePlanResynchronizesTheMomentumLikeAppKit() throws {
        let cases: [(x0: CGFloat, v: CGFloat, maxY: CGFloat, moved: CGFloat, newMaxY: CGFloat)] = [
            (1000.25, 2800, 20000, 37.4, 20037.4), (1000, 2800, 20000, 0, 1600), (9000, 4000, 9500, 120.5, 9620.5),
            (2000, -3000, 20000, -44.5, 20000), (500, 40000, 200000, 12.25, 200012.25), (300, -900, 5000, 0, 9000),
        ]
        let recorded = try recordings("translated")
        XCTAssertEqual(recorded.count, cases.count)
        for (index, c) in cases.enumerated() {
            let plan = LoomGlidePlan(at: 10, from: c.x0, velocity: c.v, maxY: c.maxY, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2)
            let moved = plan.translated(by: c.moved, maxY: c.newMaxY)
            let resynchronized = recorded[index]
            XCTAssertEqual(moved.anchor, resynchronized.origin)
            XCTAssertEqual(moved.initialVelocity, resynchronized.velocity)
            let label = "x0=\(c.x0) v=\(c.v) moved=\(c.moved) maxY=\(c.newMaxY)"
            XCTAssertEqual(moved.anchorTime, plan.anchorTime, label)
            XCTAssertEqual(moved.finish, 10 + resynchronized.durationUntilStop, accuracy: 1e-12, label)
            XCTAssertEqual(Double(moved.rest), resynchronized.destinationOrigin, label)
            for i in 0...Int(resynchronized.durationUntilStop * 1000) + 5 {
                let t = Double(i) / 1000
                XCTAssertEqual(Double(moved.offset(at: 10 + t)), resynchronized.positions[i], "\(label) t=\(t)")
            }
        }
    }

    func testAStretchedReleaseTowardTheFarEdgeTeleportsAsAppKitDoes() {
        let plan = LoomGlidePlan(at: 3, from: -10, velocity: 900, maxY: 100, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2)
        XCTAssertGreaterThan(plan.finish, 3, "the release is not dropped")
        XCTAssertEqual(plan.rest, 100)
        XCTAssertEqual(plan.offset(at: 3), 90, "AppKit's elastic term uses the near edge's stretch with the far edge's bound and jumps from -10 to 90 at t = 0")
        XCTAssertEqual(plan.samples(from: 3).offsets.first, 90)
    }

    func testAStiffEdgeStopsTheGlideWhereItArrives() throws {
        let plan = LoomGlidePlan(at: 0, from: 1500, velocity: 3000, maxY: 1600, clipHeight: 400, bounceTop: true, bounceBottom: false, scale: 2)
        XCTAssertEqual(plan.rest, 1600)
        XCTAssertNil(plan.bounceTime)
        XCTAssertLessThan(plan.finish, try XCTUnwrap(recordings("stiff").first).durationUntilStop)
        for t in stride(from: 0.0, through: plan.finish + 0.5, by: 0.01) {
            XCTAssertLessThanOrEqual(plan.offset(at: t), 1600)
        }
        XCTAssertEqual(plan.offset(at: plan.finish), 1600)
        XCTAssertEqual(plan.offset(at: plan.finish - 0.0001), 1600, accuracy: 1)
        let atTheEdge = LoomGlidePlan(at: 0, from: 1600, velocity: 3000, maxY: 1600, clipHeight: 400, bounceTop: true, bounceBottom: false, scale: 2)
        XCTAssertEqual(atTheEdge.finish, 0)
    }

    func testTheRenderServerShowsWholePointsAndTheExactDestination() {
        let plan = LoomGlidePlan(at: 0, from: 800, velocity: 2000, maxY: 100000, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2)
        let track = plan.samples(from: 0)
        XCTAssertEqual(track.times.count, track.offsets.count)
        XCTAssertEqual(track.times.first, 0)
        XCTAssertEqual(track.times.last, plan.finish)
        XCTAssertEqual(track.offsets.last, plan.rest)
        XCTAssertTrue(track.offsets.allSatisfy { $0 == $0.rounded() }, "every keyframe is a whole point")
        XCTAssertTrue(zip(track.offsets.dropLast(), track.offsets.dropFirst().dropLast()).allSatisfy { $0 < $1 }, "a keyframe exists only where the shown point changes")
        XCTAssertLessThanOrEqual(track.times.count, Int(plan.finish * 120) + 2, "at most one keyframe per display frame")
        let lazy = plan.samples(from: 0.1, until: 0.35)
        XCTAssertEqual(lazy.times.first, 0.1)
        XCTAssertEqual(lazy.times.last, 0.35)
        XCTAssertEqual(lazy.offsets.last, plan.offset(at: 0.35))
    }

    private func shown(_ track: (times: [CFTimeInterval], offsets: [CGFloat]), at t: CFTimeInterval) -> CGFloat {
        LoomGlideTrack(times: track.times, offsets: track.offsets, position: 0).offset(at: t)
    }

    func testEveryDisplayFrameShowsThePositionAppKitComputesForIt() {
        for rate in [60.0, 120.0] {
            for v: CGFloat in [400, 3000, 12000, 40000, -3000] {
                let frames = LoomGlideFrames(phase: 5.0031, period: 1 / rate)
                let plan = LoomGlidePlan(at: 5, from: 100000, velocity: v, maxY: 400000, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2, frames: frames)
                let track = plan.samples(from: 5)
                XCTAssertLessThanOrEqual(track.times.count, Int((plan.finish - 5) * rate) + 3, "rate=\(rate) v=\(v)")
                var k = 0.0
                while frames.frame(k) < plan.finish + 0.1 {
                    let t = frames.frame(k)
                    for jitter in [-0.45, 0, 0.45] {
                        XCTAssertEqual(shown(track, at: t + jitter / rate), plan.offset(at: t), "rate=\(rate) v=\(v) frame \(k) jitter \(jitter)")
                    }
                    k += 1
                }
            }
        }
    }

    func testMomentumEndKeepsTheFrameDueBeforeTheStopIsDisplayed() {
        for rate in [60.0, 120.0] {
            let frames = LoomGlideFrames(phase: 5.0031, period: 1 / rate)
            for velocity: CGFloat in [-3000, 3000] {
                let plan = LoomGlidePlan(at: 5, from: 5000, velocity: velocity, maxY: 10000, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2, frames: frames)
                let track = plan.samples(from: 5)
                let stop = frames.frame(4) + 0.0007
                let next = frames.frame(5)
                XCTAssertNotEqual(shown(track, at: stop), shown(track, at: next))
                for time in [stop, next - 0.0007, next] {
                    let sample = plan.momentumEndSampleTime(at: time)
                    XCTAssertEqual(shown(track, at: sample), shown(track, at: next))
                }
            }
        }
    }

    func testMomentumEndDoesNotAdvanceIntoABounce() throws {
        let plan = LoomGlidePlan(at: 0, from: 1500, velocity: 3000, maxY: 1600, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2)
        let bounce = try XCTUnwrap(plan.bounceTime)
        let before = bounce - 0.000001
        XCTAssertEqual(plan.momentumEndSampleTime(at: before), before)
        XCTAssertEqual(plan.momentumEndSampleTime(at: bounce), bounce)
    }

    func testABounceIsSampledAtTheDisplayFramesToo() {
        let frames = LoomGlideFrames(phase: 0, period: 1.0 / 60)
        let plan = LoomGlidePlan(at: 0, from: 1500, velocity: 3000, maxY: 1600, clipHeight: 400, bounceTop: true, bounceBottom: true, scale: 2, frames: frames)
        XCTAssertNotNil(plan.bounceTime)
        let track = plan.samples(from: 0)
        for k in 0...Int(plan.finish * 60) + 6 {
            let t = Double(k) / 60
            XCTAssertEqual(shown(track, at: t), plan.offset(at: t), "frame \(k)")
        }
        XCTAssertEqual(shown(track, at: plan.finish + 1), 1600)
    }

    func testTheKeyframesHoldEachFramesPointUntilTheNextFrame() throws {
        let (view, _, scroll, layer) = try make()
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 3000)
        let motion = view.layerScrollMotion
        let plan = try XCTUnwrap(motion.glide.plan)
        let track = try XCTUnwrap(layer.glideTrack)
        let animation = try XCTUnwrap(layer.content.animation(forKey: LoomLayerScrolling.glideKey) as? CAKeyframeAnimation)
        XCTAssertEqual(animation.calculationMode, .discrete)
        XCTAssertEqual(animation.keyTimes?.count, (animation.values?.count ?? 0) + 1)
        XCTAssertEqual(animation.keyTimes?.last, 1)
        XCTAssertLessThanOrEqual(animation.values?.count ?? 0, Int((plan.finish - plan.anchorTime) * 120) + 2)
        var k = 0.0
        while plan.anchorTime + k / 120 < plan.finish + 0.05 {
            let t = plan.anchorTime + k / 120
            XCTAssertEqual(track.offset(at: layer.content.convertTime(t, from: nil)), plan.offset(at: t), "frame \(k)")
            k += 1
        }
    }

    func testAFlickGlidesOnTheRenderServerWithAppKitsMomentum() throws {
        let (view, _, scroll, layer) = try make()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        XCTAssertTrue(motion.glide.owned, "the release starts Loom's own deceleration")
        XCTAssertNotNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey), "the deceleration is one Core Animation animation")
        let plan = try XCTUnwrap(motion.glide.plan)
        let seed = try XCTUnwrap(motion.trackpad?.releaseVelocity)
        XCTAssertEqual(seed, 3000, accuracy: 1, "the release velocity is the filtered drag velocity, with no threshold or boost")
        let model = try XCTUnwrap(recordings("free").first)
        XCTAssertEqual(Double(plan.anchor), model.origin)
        XCTAssertEqual(seed, model.velocity, accuracy: 1)
        XCTAssertEqual(Double(plan.rest), model.destinationOrigin, accuracy: 1e-9)
        XCTAssertEqual(model.destinationOrigin - Double(plan.anchor), 1000 * pow(3000.0 / 4000, 4.0 / 3), accuracy: 1, "AppKit's quartic travel of a 3000 pt/s release")
        var offsets: [CGFloat] = [scroll.scrollOffset.y]
        for _ in 0..<400 {
            advance(view)
            offsets.append(scroll.scrollOffset.y)
            if !motion.glide.owned { break }
        }
        for _ in 0..<60 { advance(view) }
        XCTAssertFalse(motion.glide.owned)
        XCTAssertNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey))
        XCTAssertEqual(scroll.scrollOffset.y, plan.rest)
        let steps = zip(offsets, offsets.dropFirst()).map { $1 - $0 }
        XCTAssertFalse(steps.contains { $0 < 0 }, "no frame moves against the fling")
    }

    func testAGlideRendersAScrollInsidePlainStacksWhereAFullRenderPutsIt() throws {
        let source = try Self.fixture("history-scroll-stack")
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        defer { window.close() }
        let view = try loomView(source, width: 300, height: 400)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer)
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 6000)
        XCTAssertTrue(view.layerScrollMotion.glide.owned)
        for _ in 0..<120 { advance(view) }
        func rows() -> [Int: CGRect] {
            guard let list = view.runtime.lazyForEaches.first else { return [:] }
            var frames: [Int: CGRect] = [:]
            for row in list.children {
                guard let i = row.locals.last?.asInt else { continue }
                for c in row.layoutChildren {
                    if let l = c.renderObject as? CALayer, l.superlayer != nil { frames[i] = l.frame }
                }
            }
            return frames
        }
        let top = scroll.scrollOffset.y
        let placed = layer.frame
        let glided = rows()
        view.runtime.invalidateAllLayout()
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, top)
        XCTAssertEqual(layer.frame, placed, "the scroll stays where a full render puts it")
        var compared = 0
        for (i, f) in rows() where f.maxY > top && f.minY < top + 400 {
            XCTAssertEqual(glided[i], f, "visible row \(i) layer")
            compared += 1
        }
        XCTAssertGreaterThan(compared, 0)
    }

    func testSystemMomentumDeltasNeverMoveTheContent() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let plan = try XCTUnwrap(motion.glide.plan)
        try send(view, 0, momentum: 1)
        for _ in 0..<20 {
            try send(view, -40, momentum: 2)
            advance(view)
            XCTAssertEqual(scroll.scrollOffset.y, plan.offset(at: clock), "the glide alone decides where the content is")
        }
        XCTAssertTrue(motion.glide.owned)
    }

    func testTheSystemMomentumEndFreezesTheGlideWhereItIsShown() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let plan = try XCTUnwrap(motion.glide.plan)
        try send(view, 0, momentum: 1)
        advance(view, frames: 20)
        XCTAssertTrue(motion.glide.owned)
        clock += 0.002
        let shown = plan.offset(at: clock)
        try send(view, 0, momentum: 3)
        XCTAssertFalse(motion.glide.owned, "a plain flick's system momentum ends before AppKit's glide does, and the glide stops with it")
        XCTAssertEqual(scroll.scrollOffset.y, shown, accuracy: 12)
        let stopped = scroll.scrollOffset.y
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, stopped)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
    }

    func testTheSystemMomentumEndOfAnAcceleratedScrollNeedsSeventyPointsPerSecond() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000, scrollCount: 3)
        XCTAssertTrue(motion.glide.owned)
        try send(view, 0, momentum: 1)
        advance(view, frames: 40)
        XCTAssertTrue(motion.glide.owned)
        try send(view, 0, momentum: 3)
        XCTAssertTrue(motion.glide.owned, "the averaged momentum velocity is below 70 pt/s, so an accelerated scroll's system end does not cut the glide")
    }

    func testTheSystemMomentumEndAveragesTheMomentumDeltasOfTheGlide() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000, scrollCount: 3)
        XCTAssertTrue(motion.glide.owned)
        try send(view, -20, momentum: 1)
        for _ in 0..<40 {
            advance(view)
            try send(view, -20, momentum: 2)
        }
        advance(view)
        XCTAssertTrue(motion.glide.owned)
        try send(view, 0, momentum: 3)
        XCTAssertFalse(motion.glide.owned, "the momentum deltas keep the averaged velocity at 2400 pt/s, above the 70 pt/s an accelerated scroll needs, although the finger left 0.35 s ago")
    }

    func testADragPastTheEdgeSwitchesToTheUnacceleratedDeltaOnceStretched() throws {
        let (view, _, scroll) = try makeSurface()
        view.renderer.scale = 2
        let probe = try event(10, phase: 2, scrollCount: 50, at: clock)
        XCTAssertEqual(probe.scrollingDeltaY, 15, "a scroll count of 50 accelerates the 10 pt point delta by half")
        let track = LoomScrollStretch.Track(scroll)
        func sample(_ time: Double, raw: Double = 10) -> LoomTrackpad.Sample {
            .init(x: 0, y: 15, rawX: 0, rawY: raw, time: time, phase: UInt64(LoomEventPhase.changed.rawValue), momentum: 0, count: 50)
        }
        try send(view, 0, phase: 128)
        clock += frame
        try send(view, 10, phase: 1, scrollCount: 50)
        view.layerScrollMotion.tick(frame)
        let reference = try XCTUnwrap(LoomTrackpad(sample(clock), track, 0, 2))
        _ = reference.step(track, 0)
        XCTAssertEqual(Double(scroll.scrollOffset.y), reference.canonicalOrigin)
        var sawStretch = false
        for i in 0..<30 {
            clock += frame
            try send(view, 10, phase: 2, scrollCount: 50)
            view.layerScrollMotion.tick(frame)
            reference.receive(sample(clock))
            _ = reference.step(track, reference.canonicalOrigin)
            sawStretch = sawStretch || reference.isStretched
            XCTAssertEqual(Double(scroll.scrollOffset.y), reference.canonicalOrigin, "event \(i)")
        }
        XCTAssertTrue(sawStretch)
        XCTAssertLessThan(scroll.scrollOffset.y, -10)
        let accelerated = try XCTUnwrap(LoomTrackpad(sample(0), track, 0, 2))
        _ = accelerated.step(track, 0)
        for i in 0..<30 {
            accelerated.receive(sample(Double(i + 1) * frame, raw: 15))
            _ = accelerated.step(track, accelerated.canonicalOrigin)
        }
        XCTAssertNotEqual(accelerated.canonicalOrigin, reference.canonicalOrigin, "the accelerated delta would stretch further")
    }

    func testTheSystemMomentumEndLeavesAStretchedGlideAlone() throws {
        let (view, _, scroll) = try makeSurface()
        let maxY = scroll.maxScrollOffset
        view.scroll(scroll, toOffset: maxY - 400, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let plan = try XCTUnwrap(motion.glide.plan)
        let bounce = try XCTUnwrap(plan.bounceTime)
        while clock < bounce + 0.05 { advance(view) }
        XCTAssertGreaterThan(scroll.scrollOffset.y, maxY)
        try send(view, 0, momentum: 3)
        XCTAssertTrue(motion.glide.owned, "a stretched view ignores the system momentum end")
    }

    func testATouchCatchesTheGlideWhereItIsShown() throws {
        let (view, _, scroll, layer) = try make()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3600)
        advance(view, frames: 30)
        XCTAssertTrue(motion.glide.owned)
        XCTAssertNotNil(layer.glideTrack)
        clock += 0.002
        let shown = try XCTUnwrap(motion.glide.plan).offset(at: clock)
        try send(view, 0, phase: 128)
        XCTAssertFalse(motion.glide.owned, "a finger on the trackpad stops the glide")
        XCTAssertEqual(scroll.scrollOffset.y, shown, accuracy: 12, "it stops where the content is")
        let stopped = scroll.scrollOffset.y
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, stopped, "and stays there")
        XCTAssertNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey))
    }

    func testATouchThatLiftsWithoutScrollingLeavesTheCaughtGlideStill() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3600)
        try send(view, -30, momentum: 1)
        for _ in 0..<20 {
            advance(view)
            try send(view, -30, momentum: 2)
        }
        XCTAssertTrue(motion.glide.owned)
        clock += 0.002
        try send(view, 0, phase: 128)
        XCTAssertFalse(motion.glide.owned)
        let caught = scroll.scrollOffset.y
        advance(view, frames: 3)
        try send(view, 0, phase: 8)
        XCTAssertFalse(motion.glide.owned, "AppKit drops the caught velocity and the momentum deltas on the touch, so lifting the fingers does not fling again")
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, caught)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
    }

    func testRestingBeforeTheLiftReleasesWithoutAGlide() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 3000, restBeforeLift: 0.25)
        let lifted = scroll.scrollOffset.y
        XCTAssertFalse(view.layerScrollMotion.glide.owned, "an ended event 0.2 s after the last delta releases at zero velocity")
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, lifted)
    }

    func testAShortRestBeforeTheLiftStillFlings() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 3000, restBeforeLift: 0.1)
        XCTAssertTrue(view.layerScrollMotion.glide.owned, "AppKit has no resting timeout shorter than 0.2 s")
    }

    func testAFlickIntoTheBottomBouncesOnTheElasticCurve() throws {
        let (view, _, scroll) = try makeSurface()
        let maxY = scroll.maxScrollOffset
        view.scroll(scroll, toOffset: maxY - 400, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let plan = try XCTUnwrap(motion.glide.plan)
        let bounce = try XCTUnwrap(plan.bounceTime)
        var peak: CGFloat = 0
        var worst: CGFloat = 0
        for _ in 0..<400 {
            advance(view)
            peak = max(peak, scroll.scrollOffset.y - maxY)
            if motion.glide.owned, clock > bounce { worst = max(worst, abs(scroll.scrollOffset.y - plan.offset(at: clock))) }
        }
        XCTAssertGreaterThan(peak, 5, "the content stretches past the end")
        XCTAssertEqual(worst, 0, "the stretch follows the Cates curve")
        XCTAssertEqual(scroll.scrollOffset.y, maxY)
        XCTAssertFalse(motion.glide.owned)
    }

    func testAPullPastTheTopSpringsBackOnTheRenderServer() throws {
        let (view, _, scroll, layer) = try make()
        let motion = view.layerScrollMotion
        try send(view, 0, phase: 128)
        clock += frame
        try send(view, 5, phase: 1)
        advance(view)
        for _ in 0..<39 {
            try send(view, 5, phase: 2)
            advance(view)
        }
        clock += 0.3
        let pulled = scroll.scrollOffset.y
        XCTAssertEqual(pulled, -floor(400 * (1 - 1 / (1 + 0.075 * 200 / 400))), "AppKit's whole-point hyperbolic stretch of a 200 pt pull")
        try send(view, 0, phase: 4)
        XCTAssertTrue(motion.glide.owned, "the return is a render-server animation")
        XCTAssertNotNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey))
        let plan = try XCTUnwrap(motion.glide.plan)
        XCTAssertEqual(plan.anchor, pulled)
        XCTAssertEqual(plan.initialVelocity, 0)
        var worst: CGFloat = 0
        for _ in 0..<200 {
            advance(view)
            guard motion.glide.owned else { break }
            worst = max(worst, abs(scroll.scrollOffset.y - plan.offset(at: clock)))
        }
        for _ in 0..<60 { advance(view) }
        XCTAssertEqual(worst, 0)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testFlicksInARowTravelTheSameDistance() throws {
        let (view, _, scroll) = try makeSurface(rows: 3000)
        view.scroll(scroll, toOffset: 1000, animated: false)
        let motion = view.layerScrollMotion
        var distances: [CGFloat] = []
        for _ in 0..<4 {
            try flick(view, speed: 3000, events: 12)
            let plan = try XCTUnwrap(motion.glide.plan)
            distances.append(plan.rest - plan.anchor)
            advance(view, frames: 20)
        }
        for d in distances.dropFirst() { XCTAssertEqual(d, distances[0], accuracy: 1, "AppKit has no streak multiplier") }
    }

    func testAProgrammaticScrollOrAWheelStopsTheGlide() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        advance(view, frames: 10)
        view.scroll(scroll, toOffset: 500, animated: false)
        XCTAssertFalse(motion.glide.owned)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
        XCTAssertEqual(scroll.scrollOffset.y, 500)

        try flick(view, speed: 3000)
        advance(view, frames: 10)
        XCTAssertTrue(motion.glide.owned)
        view.scrollWheel(with: wheel(dy: -1, lines: true), at: CGPoint(x: 100, y: 100))
        XCTAssertFalse(motion.glide.owned, "a mouse wheel notch takes over")
    }

    func testAGlideFrozenByTheHostEndsTheLiveScroll() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        var live: [Bool] = []
        view.addLiveScrollObserver { _, started in live.append(started) }
        try flick(view, speed: 3000)
        advance(view, frames: 10)
        XCTAssertTrue(motion.glide.owned)
        XCTAssertEqual(live, [true])
        view.scrollByUser(scroll, by: 0)
        XCTAssertFalse(view.isGliding(scroll), "the host froze the content where it was shown")
        advance(view, frames: 2)
        XCTAssertFalse(motion.glide.owned)
        XCTAssertFalse(LoomView.glideActive)
        XCTAssertEqual(live, [true, false], "the gesture is over, so the live scroll ends; a history that stays in its tracking state places every later message without motion")
    }

    func testAProgrammaticScrollDuringTheBounceEndsTheGlideAtTheTarget() throws {
        let (view, _, scroll) = try makeSurface()
        let maxY = scroll.maxScrollOffset
        view.scroll(scroll, toOffset: maxY - 400, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let bounce = try XCTUnwrap(motion.glide.plan?.bounceTime)
        while clock < bounce + 0.05 { advance(view) }
        XCTAssertGreaterThan(scroll.scrollOffset.y, maxY)
        view.scroll(scroll, toOffset: 500, animated: false)
        XCTAssertFalse(motion.glide.owned)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, 500)
    }

    func testContentShiftedUnderTheGlideCarriesItsDestination() throws {
        let (view, _, scroll) = try makeSurface(rows: 600)
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        advance(view, frames: 10)
        let before = try XCTUnwrap(motion.glide.plan).rest
        scroll.scrollOffset.y += 400
        motion.rebaseGlide(scroll, nil)
        let after = try XCTUnwrap(motion.glide.plan).rest
        XCTAssertEqual(after - before, 400, accuracy: 0.5)
        for _ in 0..<400 { advance(view) }
        XCTAssertEqual(scroll.scrollOffset.y, after, accuracy: 0.5)
    }

    func testAnInelasticEdgeStopsTheDragAndTheFling() throws {
        let (view, _, scroll) = try makeSurface(modifier: ".elastic(\"none\")")
        let motion = view.layerScrollMotion
        try send(view, 0, phase: 128)
        clock += frame
        try send(view, 20, phase: 1)
        for _ in 0..<10 {
            clock += frame
            try send(view, 20, phase: 2)
            view.layerScrollMotion.tick(frame)
        }
        XCTAssertEqual(scroll.scrollOffset.y, 0, "a stiff top edge does not stretch")
        clock += frame
        try send(view, 0, phase: 4)
        XCTAssertFalse(motion.glide.owned)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testTheTouchStateFollowsTheFingersNotTheMotion() throws {
        let (view, window, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        XCTAssertFalse(view.isScrollTouched(scroll))
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll), "fingers resting on the trackpad touch the scroll before it moves")
        clock += frame
        try send(view, -20, phase: 1)
        for _ in 0..<5 {
            clock += frame
            try send(view, -20, phase: 2)
            advance(view)
        }
        advance(view, frames: 60)
        XCTAssertTrue(view.isScrollTouched(scroll), "a paused drag still holds the scroll")
        clock += frame
        try send(view, 0, phase: 4)
        XCTAssertFalse(view.isScrollTouched(scroll), "the lift releases it, even while the glide runs")
        advance(view, frames: 400)
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        try send(view, 0, phase: 8)
        XCTAssertFalse(view.isScrollTouched(scroll), "fingers that lift without scrolling cancel the touch")
        try send(view, 0, phase: 128)
        view.scrollWheel(with: wheel(dy: -1, lines: true), at: CGPoint(x: 100, y: 100))
        XCTAssertFalse(view.isScrollTouched(scroll), "a mouse wheel notch means no fingers are on a trackpad gesture")
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        try send(view, 0, momentum: 3)
        XCTAssertTrue(view.isScrollTouched(scroll), "the end of an earlier momentum stream does not lift the new touch")
        window.contentView = nil
        XCTAssertFalse(view.isScrollTouched(scroll), "a view that leaves its window drops the touch")
    }

    func testAContentShiftUnderTheFingersNeitherFeedsTheReleaseVelocityNorMovesTheGlideStart() throws {
        func release(shift: CGFloat) throws -> (velocity: CGFloat, anchor: CGFloat, first: CGFloat, rest: CGFloat) {
            clock = 1000
            let (view, _, scroll, layer) = try make(rows: 3000)
            view.scroll(scroll, toOffset: 2000, animated: false)
            let step: CGFloat = -3000 * CGFloat(frame)
            try send(view, 0, phase: 128)
            clock += frame
            try send(view, step, phase: 1)
            view.layerScrollMotion.tick(frame)
            for index in 1..<10 {
                if index == 5, shift != 0 {
                    scroll.scrollOffset.y += shift
                    view.updateNow()
                }
                clock += frame
                try send(view, step, phase: 2)
                view.layerScrollMotion.tick(frame)
            }
            clock += frame
            try send(view, 0, phase: 4)
            let plan = try XCTUnwrap(view.layerScrollMotion.glide.plan)
            let track = try XCTUnwrap(layer.glideTrack)
            let first = track.offset(at: layer.content.convertTime(plan.anchorTime, from: nil)) + track.position - layer.content.position.y
            return (CGFloat(plan.initialVelocity), plan.anchor, first, plan.rest)
        }
        let plain = try release(shift: 0)
        let shifted = try release(shift: 9000)
        XCTAssertEqual(shifted.velocity, plain.velocity, accuracy: 0.001, "the release velocity comes from the gesture's own deltas, so a merge that moves the offset under the fingers cannot inflate it")
        XCTAssertEqual(shifted.anchor, plain.anchor + 9000, accuracy: 0.5, "the glide starts where the shifted content is")
        XCTAssertEqual(shifted.first, shifted.anchor, accuracy: 0.5, "the first glide frame shows the release origin, so the glide continues the drag without a step")
        XCTAssertEqual(shifted.rest - shifted.anchor, plain.rest - plain.anchor, accuracy: 0.5)
    }

    private func makeSwipeArea() throws -> (LoomView, NSWindow, Element) {
        let source = """
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    for i in range(600) { Text("Row \\(i)").frame(height: 40).fillWidth() }
                }
            }
        }.onSwipeDrag(leading: true, trailing: true) { emit("swipe", phase) }
        """
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        let view = try loomView(source, width: 300, height: 400)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 2000, animated: false)
        _ = try XCTUnwrap(view.scrollContentLayers(of: scroll).first)
        return (view, window, scroll)
    }

    private func glideWithSystemMomentum(_ view: LoomView, frames: Int) throws {
        try flick(view, speed: 3600)
        XCTAssertTrue(view.layerScrollMotion.glide.owned)
        try send(view, -30, momentum: 1)
        for _ in 0..<frames {
            advance(view)
            try send(view, -30, momentum: 2)
        }
    }

    func testFingersThatStopAGlideOverASwipeAreaLeaveTheContentWhereItWasShown() throws {
        let (view, window, scroll) = try makeSwipeArea()
        defer { window.close() }
        let motion = view.layerScrollMotion
        try glideWithSystemMomentum(view, frames: 30)
        XCTAssertTrue(motion.glide.owned)
        clock += 0.002
        try send(view, 0, momentum: 3)
        XCTAssertFalse(motion.glide.owned, "the momentum end of the touch freezes the glide")
        let caught = scroll.scrollOffset.y
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll), "the swipe area waits for a direction, but the scroll under it is touched")
        advance(view, frames: 3)
        try send(view, 0, phase: 8)
        XCTAssertEqual(scroll.scrollOffset.y, caught, "lifting the fingers leaves the content where the touch caught it, not where the system momentum would have taken it")
        XCTAssertFalse(motion.glide.owned, "and does not fling again")
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, caught)
    }

    func testALiftWithoutItsTouchDoesNotReplayTheSystemMomentumOfTheGlide() throws {
        let (view, _, scroll) = try makeSurface(rows: 600)
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try glideWithSystemMomentum(view, frames: 30)
        clock += 0.002
        try send(view, 0, momentum: 3)
        XCTAssertFalse(motion.glide.owned)
        let caught = scroll.scrollOffset.y
        advance(view, frames: 3)
        try send(view, 0, phase: 8)
        XCTAssertEqual(scroll.scrollOffset.y, caught, "a lift whose touch went elsewhere starts its own gesture instead of continuing the finished one")
        XCTAssertFalse(motion.glide.owned)
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, caught)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
    }

    func testATouchOverASwipeAreaStopsTheGlideWhereItIsShown() throws {
        let (view, window, scroll) = try makeSwipeArea()
        defer { window.close() }
        let motion = view.layerScrollMotion
        try glideWithSystemMomentum(view, frames: 20)
        XCTAssertTrue(motion.glide.owned)
        clock += 0.002
        let shown = try XCTUnwrap(motion.glide.plan).offset(at: clock)
        try send(view, 0, phase: 128)
        XCTAssertFalse(motion.glide.owned, "fingers on a swipe area stop the glide like anywhere else")
        XCTAssertEqual(scroll.scrollOffset.y, shown, accuracy: 12)
        let stopped = scroll.scrollOffset.y
        for _ in 0..<4 {
            advance(view)
            try send(view, -30, momentum: 2)
        }
        try send(view, 0, momentum: 3)
        advance(view, frames: 20)
        XCTAssertEqual(scroll.scrollOffset.y, stopped, "while the fingers rest")
        try send(view, 0, phase: 8)
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, stopped, "and after they lift")
    }

    func testASwipeThatTheSwipeAreaClaimsReleasesTheScrollTouch() throws {
        let (view, window, scroll) = try makeSwipeArea()
        defer { window.close() }
        let before = scroll.scrollOffset.y
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        clock += frame
        try send(view, 0, dx: -40, phase: 1)
        XCTAssertFalse(view.isScrollTouched(scroll), "a horizontal swipe belongs to the swipe area, not to the scroll")
        for _ in 0..<5 {
            clock += frame
            try send(view, 0, dx: -40, phase: 2)
        }
        clock += frame
        try send(view, 0, phase: 4)
        XCTAssertFalse(view.isScrollTouched(scroll))
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, before)
        XCTAssertFalse(view.layerScrollMotion.glide.owned)
    }

    func testTheHoverFollowsTheRowsThatGlideUnderAStationaryPointer() throws {
        hold(LoomView.primaryButtonDown, { false }) { LoomView.primaryButtonDown = $0 }
        let view = try rendered("""
        state over = -1
        ScrollView {
            List(spacing: 0) {
                for i in range(300) key i { Rect().frame(height: 40).fillWidth().onHover { if hovering { over = i } } }
            }
        }
        """, width: 300, height: 400)
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        view.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(CGPoint(x: 100, y: 100), to: nil),
            modifierFlags: [], timestamp: 1, windowNumber: 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
        XCTAssertEqual(view.runtime.value(of: "over"), .int(2))
        try flick(view, speed: 3000)
        XCTAssertTrue(view.layerScrollMotion.glide.owned)
        let lifted = view.runtime.value(of: "over")
        advance(view, frames: 600)
        XCTAssertFalse(view.layerScrollMotion.glide.owned)
        let offset = try XCTUnwrap(view.firstScroll()).scrollOffset.y
        XCTAssertNotEqual(view.runtime.value(of: "over"), lifted)
        XCTAssertEqual(view.runtime.value(of: "over"), .int(Int((offset + 100) / 40)))
    }

    private func makeHistory(names: Bool = true, height: CGFloat = 400, underlined: Bool = false, spans: Bool = false) throws -> (LoomView, Element) {
        let markdown = "\"**Post \\(i)** with `code`, *italic* and [a link](https://t.me) in a paragraph that wraps onto several lines\""
        let parts = "spans: [[\"text\": \"Post \\(i)\", \"bold\": true, \"color\": \"#ff0000\"], [\"text\": \" with bold words in a paragraph of several parts that wraps onto several lines\"]]"
        let source = """
        ScrollView {
            List(spacing: 8) {
                for i in range(400) key i {
                    VStack(spacing: 4, alignment: .leading) {
                        \(names ? "Text(\"Sender \\(i)\").font(size: 13)" : "")
                        Text(\(spans ? parts : markdown)).markdown(.rich).font(size: 14)\(underlined ? ".underline()" : "").fillWidth()
                    }.padding(8).fillWidth()
                }
            }
        }
        """
        let view = try loomView(source, width: 300, height: height, trust: .app)
        view.hostedViewsFollowScroll = true
        view.preferLayerBackedListRendering()
        view.updateNow()
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        return (view, try XCTUnwrap(view.firstScroll()))
    }

    func testAGlideFindsTheTextOfTheRowsItCreatesAlreadyShaped() throws {
        let (view, _) = try makeHistory()
        view.waitForTextWarming()
        try flick(view, speed: 12000)
        let warmed = view.textSystem.warmed
        var shaped = 0
        for _ in 0..<240 where view.layerScrollMotion.glide.owned {
            view.waitForTextWarming()
            let before = view.textSystem.mainLayouts
            advance(view)
            shaped += view.textSystem.mainLayouts - before
        }
        view.waitForTextWarming()
        XCTAssertGreaterThan(view.textSystem.warmed, warmed, "the glide went beyond the rows that were shaped before it")
        XCTAssertEqual(shaped, 0, "a glide shaped the text of a new row on the main thread")
    }

    func testAGlideBackOverShapedRowsShapesNothingAgain() throws {
        let (view, _) = try makeHistory()
        try flick(view, speed: 12000)
        for _ in 0..<900 where view.layerScrollMotion.glide.owned { advance(view) }
        view.waitForTextWarming()
        let warmed = view.textSystem.warmed, shaped = view.textSystem.mainLayouts
        try flick(view, speed: -6000)
        for _ in 0..<900 where view.layerScrollMotion.glide.owned { advance(view) }
        view.waitForTextWarming()
        XCTAssertEqual(view.textSystem.warmed, warmed)
        XCTAssertEqual(view.textSystem.mainLayouts, shaped)
    }

    func testAPictureThatArrivesAfterItsTextIsGoneIsNotStored() throws {
        let rasterizer = TextRasterizer(), texts = NSHashTable<TextBox>.weakObjects()
        try autoreleasepool {
            let (view, scroll) = try makeHistory(names: false, height: 800)
            view.scroll(scroll, toOffset: 4000, animated: false)
            drawAhead(view)
            var ahead: [(place: TextRasterizer.Place, box: TextBox)] = []
            view.runtime.root.forEachDescendant { if let place = TextRasterizer.Place($0), let box = $0.textLayout as? TextBox { ahead.append((place, box)) } }
            XCTAssertGreaterThan(ahead.count, 5)
            ahead.forEach { texts.add($0.box) }
            rasterizer.drawAhead(ahead)
        }
        rasterizer.waitForPending()
        autoreleasepool { XCTAssertEqual(texts.allObjects.count, 0) }
        rasterizer.removeOrphans()
        runMainQueue()
        XCTAssertGreaterThan(rasterizer.rendered, 5)
        XCTAssertEqual(rasterizer.cacheBytes, 0)
    }

    func testTheWorkerSkipsATextThatItsRowDrewFirst() throws {
        let (view, scroll) = try makeHistory(names: false, height: 800)
        view.scroll(scroll, toOffset: 4000, animated: false)
        drawAhead(view)
        var texts: [(place: TextRasterizer.Place, box: TextBox)] = []
        view.runtime.root.forEachDescendant { if let place = TextRasterizer.Place($0), let box = $0.textLayout as? TextBox { texts.append((place, box)) } }
        XCTAssertGreaterThan(texts.count, 5)
        let rasterizer = TextRasterizer()
        rasterizer.queue.suspend()
        rasterizer.drawAhead(texts)
        rasterizer.drawAhead(texts)
        for (place, box) in texts.prefix(3) {
            let plan = try XCTUnwrap(place.plan(box))
            rasterizer.miss(plan, box: box, color: plan.key.color, scale: plan.key.scale, async: false) { XCTAssertNotNil($0) }
        }
        XCTAssertEqual(rasterizer.rendered, 3)
        rasterizer.queue.resume()
        rasterizer.waitForPending()
        runMainQueue()
        XCTAssertEqual(rasterizer.rendered, texts.count)
        for (place, box) in texts { XCTAssertNotNil(rasterizer.hit(try XCTUnwrap(place.plan(box)?.key), box: box)) }
    }

    private func runMainQueue() {
        var done = false
        DispatchQueue.main.async { done = true }
        while !done { CFRunLoopRunInMode(.defaultMode, 0.01, true) }
    }

    private func drawAhead(_ view: LoomView) {
        for _ in 0..<3 {
            view.waitForBackgroundWork()
            runMainQueue()
        }
    }

    private func longTexts(_ view: LoomView) -> [TextLayer] {
        var found: [TextLayer] = []
        view.runtime.root.forEachDescendant { if let text = $0.renderObject as? TextLayer, text.superlayer != nil, let box = text.box, !TextLayer.storable(box) { found.append(text) } }
        return found
    }

    private func assertPictures(_ view: LoomView, _ label: String, line: UInt = #line) throws {
        let texts = longTexts(view)
        XCTAssertGreaterThan(texts.count, 2, label, line: line)
        for text in texts {
            let box = try XCTUnwrap(text.box), key = try XCTUnwrap(text.renderedKey)
            XCTAssertEqual(key.box, box.serial, label, line: line)
            XCTAssertEqual(key.ink, box.inkVersion, label, line: line)
            XCTAssertEqual(key.color, text.color, label, line: line)
            let plan = TextRasterizer.plan(box, color: text.color, size: text.bounds.size, scale: text.contentsScale, inset: text.inset, align: text.align, space: text.rasterSpace)
            let expected = try XCTUnwrap(TextRasterizer.raster(plan, box: box, color: text.color, scale: text.contentsScale))
            XCTAssertEqual((text.image as! CGImage).dataProvider?.data as Data?, expected.dataProvider?.data as Data?, label, line: line)
        }
    }

    private func rowsOfTheGlide(_ view: LoomView, _ list: Element, delay: Int = 1, each: () -> Void = {}) -> (created: Int, drawn: Int) {
        var created = 0, drawn = 0, frame = 0
        while view.layerScrollMotion.glide.owned {
            if frame % delay == 0 { drawAhead(view) }
            frame += 1
            let rows = Set(list.children.map(ObjectIdentifier.init)), before = TextRasterizer.shared.rendered
            advance(view)
            each()
            let new = list.children.filter { !rows.contains(ObjectIdentifier($0)) }.count
            guard new > 0 else { continue }
            created += new
            drawn += TextRasterizer.shared.rendered - before
        }
        return (created, drawn)
    }

    func testAGlideFindsThePicturesOfTheRowsItCreates() throws {
        for (speed, delay, missed) in [(12000, 1, 0.25), (-12000, 1, 0.25), (30000, 3, 0.75)] as [(CGFloat, Int, Double)] {
            TextRasterizer.shared.purge()
            let (view, scroll) = try makeHistory(names: false, height: 800)
            let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
            if speed < 0 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false) }
            try flick(view, speed: speed)
            let (created, drawn) = rowsOfTheGlide(view, list, delay: delay)
            XCTAssertGreaterThan(created, 16, "\(speed) \(delay)")
            XCTAssertLessThan(Double(drawn), Double(created) * missed, "\(speed) \(delay)")
            try assertPictures(view, "\(speed) \(delay)")
        }
    }

    func testAGlideFindsThePicturesOfTextsMadeOfSpans() throws {
        for speed: CGFloat in [12000, -12000] {
            TextRasterizer.shared.purge()
            let (view, scroll) = try makeHistory(names: false, height: 800, spans: true)
            let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
            if speed < 0 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false) }
            drawAhead(view)
            try flick(view, speed: speed)
            let layouts = view.textSystem.mainLayouts
            let (created, drawn) = rowsOfTheGlide(view, list)
            XCTAssertGreaterThan(created, 16, "\(speed)")
            XCTAssertLessThan(Double(drawn), Double(created) * 0.25, "\(speed)")
            XCTAssertLessThan(Double(view.textSystem.mainLayouts - layouts), Double(created) * 0.25, "\(speed)")
            try assertPictures(view, "\(speed)")
        }
    }

    func testATextThatHugsItsWidthDoesNotGiveThatWidthToTheNextRows() throws {
        let source = """
        VStack(spacing: 4, alignment: .leading) {
            Text("**Bold** and `code` in a text that wraps onto several lines").markdown(.rich).font(size: 13)
            Text("**Bold** and `code` in a text of extraordinarily unbreakable words").markdown(.rich).font(size: 13)
        }.padding(8)
        """
        let view = try rendered(source, width: 211, height: 400, trust: .app)
        drawAhead(view)
        var texts: [(place: TextRasterizer.Place, box: TextBox, layer: TextLayer)] = []
        view.runtime.root.forEachDescendant { if let place = TextRasterizer.Place($0), let box = $0.textLayout as? TextBox, let layer = $0.renderObject as? TextLayer { texts.append((place, box, layer)) } }
        XCTAssertEqual(texts.count, 2)
        XCTAssertNotEqual(texts.first?.box.size.width, texts.last?.box.size.width)
        for place in texts.map(\.place) {
            for text in texts { XCTAssertEqual(place.plan(text.box)?.key, text.layer.renderedKey) }
        }
    }

    private func pictures(_ row: String, before: String = "", after: String = "", speed: CGFloat, change: (LoomView) -> Void = { _ in }) throws -> (created: Int, drawn: Int, ahead: Int, unused: Int, shaped: Int) {
        TextRasterizer.shared.purge()
        let view = LoomView(document: try LoomCompiler.compile("\(before)\nScrollView { List(spacing: 8) { for i in range(400) key i { VStack(alignment: .leading) { \(row) }.padding(8).fillWidth() } } }\(after)", trust: .app), frame: NSRect(x: 0, y: 0, width: 300, height: 800), trust: .app)
        view.hostedViewsFollowScroll = true
        view.preferLayerBackedListRendering()
        view.updateNow()
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll()), list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        if speed < 0 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false) }
        change(view)
        view.updateNow()
        drawAhead(view)
        let start = TextRasterizer.shared.rendered, layouts = view.textSystem.mainLayouts
        var shown = Set(longTexts(view).compactMap(\.renderedKey))
        let known = shown.count
        try flick(view, speed: speed)
        let (created, drawn) = rowsOfTheGlide(view, list) { shown.formUnion(self.longTexts(view).compactMap(\.renderedKey)) }
        let rendered = TextRasterizer.shared.rendered - start
        return (created, drawn, rendered - drawn, rendered - (shown.count - known), view.textSystem.mainLayouts - layouts)
    }

    private let paragraph = "Text(\"**Post \\(i)** with `code`, *italic* and [a link](https://t.me) in a paragraph that wraps onto several lines\").markdown(.rich).font(size: 14)"

    func testAGlideDrawsEachTextInTheColorOfItsRow() throws {
        let spans = "Text(spans: [[\"text\": \"Post \\(i)\", \"bold\": true, \"color\": \"#ff0000\"], [\"text\": \" in a paragraph of several parts that wraps onto several lines\"]]).font(size: 14)"
        let color = "color(i % 3 == 0 ? \"#ffffff\" : \"#203040\")", some = "color(i % 4 == 0 ? \"#ff0000\" : null)"
        let cases: [(row: String, before: String, after: String)] = [
            ("\(paragraph).\(color).fillWidth()", "", ""),
            ("\(spans).\(color).fillWidth()", "", ""),
            ("\(paragraph).\(some).fillWidth()", "", ".color(\"#203040\")"),
            ("\(spans).\(some).fillWidth()", "state on = true", ".color(on ? \"#203040\" : \"#ffffff\")"),
            ("VStack { \(paragraph).\(some).fillWidth() }.\(color).fillWidth()", "", ""),
            ("VStack { \(paragraph).color(null).fillWidth() }.\(color).fillWidth()", "", ""),
            ("VStack { \(paragraph).color(tint).fillWidth() }.\(color).fillWidth()", "state tint = null", ""),
            ("VStack { \(paragraph).color(tint).fillWidth() }.\(color).fillWidth()", "state tint = \"#ff0000\"", ""),
            ("VStack { \(paragraph).color(\"#ff0000\").fillWidth() }.\(color).fillWidth()", "", ""),
            ("\(paragraph).color(i % 4 == 1 ? \"#ff0000\" : null).fillWidth()", "", ""),
            ("Card(out: i % 3 == 0) { \(paragraph).fillWidth() }", "component Card(out) { VStack { content }.color(out ? \"#ffffff\" : \"#203040\").fillWidth() }", "")]
        for (row, before, after) in cases {
            for speed: CGFloat in [12000, -12000] {
                let glide = try pictures(row, before: before, after: after, speed: speed), label = "\(row) \(after) \(speed)"
                XCTAssertGreaterThan(glide.created, 16, label)
                XCTAssertLessThan(Double(glide.drawn), Double(glide.created) * 0.25, label)
                XCTAssertLessThan(Double(glide.unused), Double(glide.ahead) * 0.2, label)
                XCTAssertLessThan(glide.shaped, 4, label)
            }
        }
    }

    func testAGlideFollowsAChangeOfTheColorAroundItsList() throws {
        for speed: CGFloat in [12000, -12000] {
            let glide = try pictures("\(paragraph).fillWidth()", before: "state on = true", after: ".color(on ? \"#203040\" : \"#ffffff\")", speed: speed) { $0.runtime.set("on", .bool(false)) }
            XCTAssertGreaterThan(glide.created, 16, "\(speed)")
            XCTAssertLessThan(Double(glide.drawn), Double(glide.created) * 0.25, "\(speed)")
            XCTAssertLessThan(glide.shaped, 4, "\(speed)")
        }
    }

    func testAGlideDrawsNothingAheadForATextThatNeedsNoPicture() throws {
        let row = "Text(spans: [[\"text\": \"Post \\(i) \"], [\"text\": \"\u{1F600}\", \"emoji\": \"42\"], [\"text\": \" with a custom emoji in a paragraph that wraps onto several lines\"]]).font(size: 14).color(.accent).fillWidth()"
        let glide = try pictures(row, speed: 12000)
        XCTAssertGreaterThan(glide.created, 10)
        XCTAssertEqual(glide.ahead, 0)
    }

    func testAGlideDrawsOnlyTheBranchThatARowShows() throws {
        let row = "if i % 3 == 0 { \(paragraph).padding(leading: 4, trailing: 12).fillWidth() } else { \(paragraph).padding(leading: 12, trailing: 4).fillWidth() }"
        let glide = try pictures(row, speed: 12000)
        XCTAssertGreaterThan(glide.ahead, 40)
        XCTAssertLessThan(glide.unused, 4)
    }

    func testAGlideThatItsRowsShiftDrawsTheRowsThatItReaches() throws {
        let row = "\(paragraph).fillWidth(); if i < 300 { Rect().fillWidth().frame(height: 200) }"
        let glide = try pictures(row, speed: -12000)
        XCTAssertGreaterThan(glide.ahead, 20)
        XCTAssertLessThan(glide.unused, 4)
    }

    func testRowsWithoutATextDoNotKeepTheNextTextsFromBeingDrawn() throws {
        let row = "if i < 2 || i >= 44 { \(paragraph).fillWidth() } else { Rect().fillWidth().frame(height: 60) }"
        let glide = try pictures(row, speed: 12000)
        XCTAssertGreaterThan(glide.ahead - glide.unused, 40)
        XCTAssertLessThan(glide.unused, 4)
    }

    func testWithGPUIAGlideDrawsNothingAhead() throws {
        GPUIText.enabled = true
        defer { GPUIText.enabled = false }
        TextRasterizer.shared.purge()
        let (view, _) = try makeHistory(names: false, height: 800, underlined: true)
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        try flick(view, speed: 12000)
        let (created, drawn) = rowsOfTheGlide(view, list)
        XCTAssertGreaterThan(created, 16)
        XCTAssertGreaterThanOrEqual(drawn, created)
    }

    func testAPictureDrawnAheadNeverOutlivesItsThemeOrWidth() throws {
        let changes: [(String, (LoomView) -> Void)] = [("theme", { $0.theme = .dark }), ("width", { $0.setFrameSize(NSSize(width: 260, height: 400)) }), ("scale", { $0.renderer.scale = 1 })]
        for (label, change) in changes {
            TextRasterizer.shared.purge()
            let (view, _) = try makeHistory()
            try flick(view, speed: 6000)
            for step in 0..<30 where view.layerScrollMotion.glide.owned {
                if step == 10 {
                    view.waitForTextWarming()
                    change(view)
                    view.updateNow()
                }
                drawAhead(view)
                advance(view)
            }
            try assertPictures(view, label)
        }
    }

    private func drawnAhead(_ change: (LoomView) -> Void) throws -> Int {
        TextRasterizer.shared.purge()
        let (view, _) = try makeHistory(names: false)
        try flick(view, speed: 6000)
        advance(view, frames: 2)
        view.waitForTextWarming()
        TextRasterizer.shared.waitForPending()
        change(view)
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first), rows = list.children.count, drawn = TextRasterizer.shared.rendered
        runMainQueue()
        TextRasterizer.shared.waitForPending()
        runMainQueue()
        return TextRasterizer.shared.rendered - drawn - (list.children.count - rows)
    }

    func testOnlyAGlideThatStillRunsInTheSamePaletteDrawsAhead() throws {
        let running = try drawnAhead { _ in }
        XCTAssertGreaterThan(running, 3)
        XCTAssertLessThan(try drawnAhead { $0.theme = .dark }, running - 2)
        XCTAssertLessThan(try drawnAhead { $0.layerScrollMotion.stopGlide(touching: true, reason: "test") }, running - 2)
    }

    func testAViewThatGoesAwayWhileItsTextsAreDrawnIsReleased() throws {
        weak var released: LoomView?
        try autoreleasepool {
            let (view, _) = try makeHistory()
            try flick(view, speed: 6000)
            advance(view, frames: 2)
            released = view
        }
        let limit = Date().addingTimeInterval(2)
        while released != nil, Date() < limit { CFRunLoopRunInMode(.defaultMode, 0.01, false) }
        XCTAssertNil(released)
    }

    func testASnapshotKeepsThePictureOfATextThatChangesItsColors() throws {
        let source = """
        VStack(spacing: 4) {
            Text("**Bold** `code` ~~gone~~ *italic* [a link](https://t.me) and \u{1F600} in a text that wraps").markdown(.rich).font(size: 14).fillWidth()
            Text(spans: [["text": "Before\\n"], ["text": "A quote that wraps onto several lines of the text", "quote": ["color": "#00ff00", "bg": "#112233"]]]).font(size: 14).fillWidth()
            Text("Struck and underlined [link](https://t.me)").markdown().strikethrough().underline().font(size: 14).fillWidth()
        }
        """
        let view = try rendered(source, width: 300, height: 400, trust: .app)
        var boxes: [TextBox] = []
        view.runtime.root.forEachDescendant { if let box = $0.textLayout as? TextBox { boxes.append(box) } }
        XCTAssertEqual(boxes.map(\.quotes.count), [0, 1, 0])
        func picture(_ box: TextBox) throws -> Data? {
            let plan = TextRasterizer.plan(box, color: LoomTheme.rgb(0), size: CGSize(width: 300, height: box.size.height), scale: 2, inset: Insets(), align: .start, space: deviceColorSpace)
            return try XCTUnwrap(TextRasterizer.raster(plan, box: box, color: LoomTheme.rgb(0), scale: 2)).dataProvider?.data as Data?
        }
        var changed = 0
        for box in boxes {
            let copy = box.snapshot(), before = try picture(box)
            XCTAssertEqual(try picture(copy), before, box.string as String)
            box.recolor(.dark)
            if try picture(box) != before { changed += 1 }
            XCTAssertEqual(try picture(copy), before, box.string as String)
        }
        XCTAssertGreaterThan(changed, 0)
    }

    func testASnapshotKeepsTheFieldsThatOnlySomeTextsHave() throws {
        let (view, _) = try makeHistory(names: false, height: 800)
        drawAhead(view)
        var found: TextBox?
        view.runtime.root.forEachDescendant { if let box = $0.textLayout as? TextBox { found = box } }
        let box = try XCTUnwrap(found)
        box.inkRanges = [(NSRange(location: 0, length: 4), 1), (NSRange(location: 4, length: 2), 0)]
        box.legacyStrikes = [LoomLegacyStrike(range: NSRange(location: 1, length: 3), cap: 9, ink: 1, color: nil)]
        box.piece = TextPieceRange(from: 1, to: 5)
        box.pieceSource = 7
        let copy = box.snapshot()
        XCTAssertEqual(copy.inkRanges.map(\.range), box.inkRanges.map(\.range))
        XCTAssertEqual(copy.inkRanges.map(\.ink), [1, 0])
        XCTAssertEqual(copy.legacyStrikes, box.legacyStrikes)
        XCTAssertEqual(copy.piece.map { [$0.from, $0.to] }, [1, 5])
        XCTAssertEqual(copy.pieceSource, 7)
    }

    func testTheWorkerNeverUsesTheTextObjectOfTheRow() throws {
        let source = """
        VStack(spacing: 4) {
            Text("**Bold** and `code` in a text that wraps onto several lines").markdown(.rich).font(size: 13).fillWidth()
            Text(spans: [["text": "Before\\n"], ["text": "A quote that wraps onto several lines of the text", "quote": ["color": "#00ff00", "bg": "#112233"]]]).font(size: 13).fillWidth()
            Text("[link](https://t.me) in a struck text that wraps onto several lines").markdown().strikethrough().underline().font(size: 13).fillWidth()
        }
        """
        let view = try rendered(source, width: 211, height: 400, trust: .app)
        let rasterizer = TextRasterizer()
        var texts: [(place: TextRasterizer.Place, box: TextBox)] = []
        view.runtime.root.forEachDescendant { if let place = TextRasterizer.Place($0), let box = $0.textLayout as? TextBox { texts.append((place, box.snapshot())) } }
        XCTAssertEqual(texts.count, 3)
        var attributes: Set<String> = []
        rasterizer.drawAhead(texts)
        rasterizer.waitForPending()
        runMainQueue()
        for (place, box) in texts {
            let plan = try XCTUnwrap(place.plan(box)), label = box.string as String
            XCTAssertNotNil(rasterizer.hit(plan.key, box: box), label)
            XCTAssertNil(box.cachedOutset, label)
            _ = TextRasterizer.raster(plan, box: box, color: place.color, scale: place.scale)
            XCTAssertNotNil(box.cachedOutset, label)
            for run in (box.lines + box.quotes.compactMap(\.header)).flatMap(\.glyphRuns) { attributes.formUnion(run.attributes.allKeys.compactMap { $0 as? String }) }
        }
        XCTAssertEqual(attributes, ["NSFont", "NSColor", "NSKern", "NSStrikethrough", "LoomInk", "LoomUnderline", "CTForegroundColorFromContext"])
    }

    func testTheSameGlideAgainDrawsOnlyTheTextsThatHaveNoPicture() throws {
        let (view, scroll) = try makeHistory(names: false, height: 800)
        var ahead: [Int] = []
        for purges in [true, true, false] {
            view.scroll(scroll, toOffset: 0, animated: false)
            view.updateNow()
            drawAhead(view)
            if purges { TextRasterizer.shared.purge() }
            try flick(view, speed: 12000, events: 2)
            var drawn = 0
            for _ in 0..<3 {
                advance(view)
                let before = TextRasterizer.shared.rendered
                drawAhead(view)
                drawn += TextRasterizer.shared.rendered - before
            }
            XCTAssertTrue(view.layerScrollMotion.glide.owned)
            view.layerScrollMotion.stopGlide(touching: true, reason: "test")
            ahead.append(drawn)
        }
        XCTAssertGreaterThan(ahead[0], 8)
        XCTAssertGreaterThan(ahead[1], 8)
        XCTAssertEqual(ahead[2], 0)
    }

    func testAPictureDrawnAheadIsTheOneThatItsRowAsksFor() throws {
        let source = """
        VStack(spacing: 3.3, alignment: .leading) {
            Text("**Bold** and `code` in a text that wraps onto several lines").markdown(.rich).font(size: 13).fillWidth()
            Text("**Bold** and `code` in a text that is only as wide as its longest line").markdown(.rich).font(size: 13).padding(5.3)
            Text("A text in one color that wraps onto several lines").font(size: 13)
        }.padding(7.3)
        """
        let view = try rendered(source, width: 211, height: 400, trust: .app)
        drawAhead(view)
        let rasterizer = TextRasterizer()
        var texts: [(place: TextRasterizer.Place, box: TextBox, layer: TextLayer)] = []
        view.runtime.root.forEachDescendant { if let place = TextRasterizer.Place($0), let box = $0.textLayout as? TextBox, let layer = $0.renderObject as? TextLayer { texts.append((place, box, layer)) } }
        XCTAssertEqual(texts.count, 3)
        for text in texts {
            let key = text.place.plan(text.box)?.key
            XCTAssertEqual(key, text.layer.renderedKey, text.box.string as String)
            rasterizer.drawAhead([(text.place, text.box), (text.place, text.box)])
            rasterizer.waitForPending()
            guard let key else { continue }
            XCTAssertNil(rasterizer.hit(key, box: text.box))
            runMainQueue()
            XCTAssertNotNil(rasterizer.hit(key, box: text.box))
            rasterizer.drawAhead([(text.place, text.box)])
        }
        XCTAssertEqual(rasterizer.rendered, 2)
        var key = texts[0].box.key
        key.host = HostTextIdentity(id: "body", generation: 1, paletteIdentity: 0, filterID: nil, smooth: key.smooth, font: key.font)
        let hosted = TextBox(key: key, width: texts[0].box.width, lines: texts[0].box.lines, origins: texts[0].box.origins, size: texts[0].box.size)
        hosted.backgrounds = texts[0].box.backgrounds
        XCTAssertFalse(TextLayer.storable(hosted))
        XCTAssertNil(texts[0].place.plan(hosted))
    }

    func testAGlideFindsThePicturesOfRowsThatExistButWereNeverDrawn() throws {
        for speed: CGFloat in [12000, -12000] {
            let (view, scroll) = try makeHistory(names: false, height: 800)
            view.scroll(scroll, toOffset: 4000, animated: false)
            drawAhead(view)
            try flick(view, speed: speed)
            for _ in 0..<20 {
                drawAhead(view)
                advance(view)
            }
            TextRasterizer.shared.purge()
            try flick(view, speed: -speed)
            advance(view, frames: 2)
            var shown = 0, drawn = 0
            while view.layerScrollMotion.glide.owned {
                drawAhead(view)
                let layers = longTexts(view).count, before = TextRasterizer.shared.rendered
                advance(view)
                shown += max(0, longTexts(view).count - layers)
                drawn += TextRasterizer.shared.rendered - before
            }
            XCTAssertGreaterThan(shown, 15, "\(speed)")
            XCTAssertLessThan(drawn, 5, "\(speed)")
        }
    }

    func testATextThatFillsItsLineDoesNotDecideTheWidthOfTheNextRows() throws {
        func text(_ width: CGFloat) throws -> (element: Element, box: TextBox) {
            let source = "VStack { Text(\"**Bold** and `code` in a text that wraps onto several lines\").markdown(.rich).font(size: 13).fillWidth() }"
            let view = try rendered(source, width: width, height: 400, trust: .app)
            var found: (Element, TextBox)?
            view.runtime.root.forEachDescendant { if let box = $0.textLayout as? TextBox { found = ($0, box) } }
            return try XCTUnwrap(found)
        }
        let loose = try text(211), full = try text(ceil(loose.box.size.width))
        XCTAssertEqual(try XCTUnwrap(TextRasterizer.Place(loose.element)).width, 211)
        XCTAssertEqual(full.box.size.width, full.box.width, accuracy: 0.5)
        XCTAssertNil(TextRasterizer.Place(full.element))
    }

    func testATextThatChangesItsColorsIsStillDrawnAheadInTheColorsOfItsKey() throws {
        let long = String(repeating: "**bold** and [a link](https://t.me) ", count: 30)
        let source = "VStack { for i in range(40) key i { Text(\"\\(i) \(long)\").markdown(.rich).font(size: 13).fillWidth() } }"
        let view = try rendered(source, width: 400, height: 400, trust: .app)
        drawAhead(view)
        var texts: [(place: TextRasterizer.Place, box: TextBox)] = []
        view.runtime.root.forEachDescendant { if let place = TextRasterizer.Place($0), let box = $0.textLayout as? TextBox { texts.append((place, box)) } }
        XCTAssertGreaterThan(texts.count, 20)
        let last = try XCTUnwrap(texts.last), plan = try XCTUnwrap(last.place.plan(last.box)), rasterizer = TextRasterizer()
        let expected = try XCTUnwrap(TextRasterizer.raster(plan, box: last.box, color: plan.key.color, scale: plan.key.scale)).dataProvider?.data as Data?
        rasterizer.drawAhead(texts)
        last.box.recolor(.dark)
        rasterizer.waitForPending()
        runMainQueue()
        XCTAssertNotEqual(last.place.plan(last.box)?.key, plan.key)
        XCTAssertEqual(try XCTUnwrap(rasterizer.hit(plan.key, box: last.box)).dataProvider?.data as Data?, expected)
        XCTAssertNil(rasterizer.hit(try XCTUnwrap(last.place.plan(last.box)).key, box: last.box))
    }

    private static let photoGrid = """
    state columns = 4
    ScrollView {
        LazyGrid(columns: columns, spacing: 0, rowSpacing: 0) {
            for i in range(4000) key i { Image("peer:\\(i)").frame(width: 100, height: 100) }
        }
    }
    """

    private func makePhotoGrid(_ images: FakeImageSource, _ source: String = photoGrid) throws -> (LoomView, NSWindow, Element) {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 400))
        let view = try loomView(source, width: 400, height: 400, images: images)
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        return (view, window, try XCTUnwrap(view.firstScroll()))
    }

    private func rest(_ view: LoomView) {
        var frames = 0
        while view.layerScrollMotion.glide.owned, frames < 400 {
            advance(view)
            RunLoop.main.run(until: Date())
            frames += 1
        }
        XCTAssertFalse(view.layerScrollMotion.glide.owned)
    }

    private func photoRows(_ images: FakeImageSource) -> Set<Int> { Set(images.loads.compactMap { Int($0.name.dropFirst(5)) }.map { $0 / 4 }) }

    private func shownRows(_ scroll: Element) -> [Int] { Array(Int(scroll.scrollOffset.y / 100)...Int((scroll.scrollOffset.y + 399) / 100)) }

    func testAFastFlingAsksOnlyForThePhotosThatStayInTheWindow() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        let plan = try XCTUnwrap(view.layerScrollMotion.glide.plan)
        rest(view)
        let end = Int(scroll.scrollOffset.y / 100), asked = photoRows(images)
        let passed = (12..<end).filter { LoomScrollCourse.glide(plan).stay(from: CGFloat($0 * 100), to: CGFloat($0 * 100 + 100), in: 400, at: plan.anchorTime) < 0.09 }
        XCTAssertGreaterThan(passed.count, 20)
        XCTAssertEqual(passed.filter(asked.contains), [])
        XCTAssertTrue(asked.isSuperset(of: shownRows(scroll)))
        window.contentView = nil
    }

    private func assertNoEmptyPhoto(_ view: LoomView, _ scroll: Element, line: UInt = #line) throws {
        let content = try XCTUnwrap(scroll.renderObject as? ScrollLayer).content, window = CGRect(x: 0, y: scroll.scrollOffset.y, width: 400, height: 400)
        var shown = 0, empty: [String] = []
        view.runtime.root.forEachDescendant {
            guard let photo = $0.renderObject as? ImageLayer, photo.convert(photo.bounds, to: content).intersects(window) else { return }
            shown += 1
            if photo.contents == nil { empty.append($0.style.image) }
        }
        XCTAssertGreaterThanOrEqual(shown, 16, line: line)
        XCTAssertEqual(empty, [], "at \(scroll.scrollOffset.y)", line: line)
    }

    func testAFastFlingShowsEveryPhotoThatIsReady() throws {
        let images = FakeImageSource()
        images.ready = true
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        while view.layerScrollMotion.glide.owned {
            advance(view)
            try assertNoEmptyPhoto(view, scroll)
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, 4000)
        XCTAssertTrue(photoRows(images).isSuperset(of: 0...(shownRows(scroll).last ?? 0)))
        window.contentView = nil
    }

    func testAGridThatZoomsInAFastFlingShowsEveryPhotoThatIsReady() throws {
        let images = FakeImageSource()
        images.ready = true
        let (view, window, scroll) = try makePhotoGrid(images, """
        state columns = 4
        ScrollView {
            LazyGrid(columns: columns, spacing: 0, rowSpacing: 0) {
                for i in range(4000) key i { Image("peer:\\(i)").frame(width: 400 / columns, height: 400 / columns) }
            }
        }
        """)
        try flick(view, speed: 14_000)
        for columns in [5, 8, 4] {
            set(view, "columns", .int(columns))
            for _ in 0..<6 {
                advance(view)
                try assertNoEmptyPhoto(view, scroll)
            }
        }
        XCTAssertTrue(view.layerScrollMotion.glide.owned)
        window.contentView = nil
    }

    func testASlowFlingAsksForEveryPhoto() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 3000)
        rest(view)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 700)
        XCTAssertTrue(photoRows(images).isSuperset(of: 0...(shownRows(scroll).last ?? 0)))
        window.contentView = nil
    }

    private func waitForPhotos(_ view: LoomView, _ scroll: Element, _ images: FakeImageSource) {
        let deadline = Date(timeIntervalSinceNow: 5)
        while !photoRows(images).isSuperset(of: shownRows(scroll)), Date() < deadline {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            advance(view)
        }
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
    }

    func testATouchThatStopsAFastFlingAsksForThePhotosInTheWindow() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 10)
        XCTAssertFalse(photoRows(images).isSuperset(of: shownRows(scroll)))
        try send(view, 0, phase: 128)
        XCTAssertFalse(view.layerScrollMotion.glide.owned)
        waitForPhotos(view, scroll, images)
        window.contentView = nil
    }

    func testFingersThatHoldAFastListAskForThePhotosInTheWindow() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try send(view, 0, phase: 128)
        for event in 0..<12 {
            clock += frame
            try send(view, -14_000 * CGFloat(frame), phase: event == 0 ? 1 : 2)
            view.layerScrollMotion.tick(frame)
        }
        XCTAssertFalse(view.layerScrollMotion.glide.owned)
        XCTAssertFalse(photoRows(images).isSuperset(of: shownRows(scroll)))
        waitForPhotos(view, scroll, images)
        window.contentView = nil
    }

    func testAFastFlingThatTurnsBackHasEveryPhotoWhereItStops() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 40)
        let turn = scroll.scrollOffset.y
        try flick(view, speed: -8000)
        rest(view)
        XCTAssertLessThan(scroll.scrollOffset.y, turn)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 800)
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
        window.contentView = nil
    }

    func testAJumpInAFastFlingAsksForThePhotosWhereItLands() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 10)
        view.scroll(scroll, by: 40_000)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 40_000)
        rest(view)
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
        window.contentView = nil
    }

    func testAGridThatChangesInAFastFlingHasEveryPhotoInTheFrameWhereItStops() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 10)
        set(view, "columns", .int(2))
        while view.layerScrollMotion.glide.owned { advance(view) }
        let photos = Set(images.loads.map(\.name)), rows = shownRows(scroll)
        XCTAssertTrue(photos.isSuperset(of: ((rows.first ?? 0) * 2...(rows.last ?? 0) * 2 + 1).map { "peer:\($0)" }))
        window.contentView = nil
    }

    func testAPinnedHeaderAsksForItsPhotoWhileTheRowsFlyPast() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images, """
        ScrollView { List { for i in range(4000) key i { Image("peer:\\(i)").frame(width: 400, height: 100).sticky(i == 30) } } }
        """)
        try flick(view, speed: 14_000)
        while scroll.scrollOffset.y < 3400, view.layerScrollMotion.glide.owned { advance(view) }
        let deadline = Date(timeIntervalSinceNow: 5)
        while !images.loads.contains(where: { $0.name == "peer:30" }), Date() < deadline {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            advance(view)
        }
        XCTAssertTrue(images.loads.contains { $0.name == "peer:30" })
        XCTAssertFalse(images.loads.contains { $0.name == "peer:\(Int(scroll.scrollOffset.y / 100) + 2)" })
        window.contentView = nil
    }

    func testAFastFlingAsksAtOnceForPhotosThatWereShown() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        view.scroll(scroll, by: 6000)
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
        view.scroll(scroll, by: 3000)
        images.loads = []
        try flick(view, speed: -14_000)
        advance(view, frames: 20)
        XCTAssertLessThan(scroll.scrollOffset.y, 6000)
        XCTAssertTrue(photoRows(images).isSuperset(of: 60...63))
        XCTAssertTrue(photoRows(images).isDisjoint(with: 70...75))
        window.contentView = nil
    }
}
