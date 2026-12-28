import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private struct PipelineTick {
    let event: (delta: Double, timestamp: Double, phase: Int)?
    let origin: Double
    let releaseVelocity: Double
    let isStretched: Bool
}

private struct PipelineCase {
    let id: String
    let documentHeight: Double
    let clipHeight: Double
    let startOrigin: Double
    let initialDelta: Double
    let initialTimestamp: Double
    let ticks: [PipelineTick]
    let momentumOrigin: Double
    let momentumVelocity: Double
    let momentumDuration: Double
    let momentumDestination: Double
    let positionsPerMillisecond: [Double]
    let positionsPerFrame: [Double]
}

private func decodeDoubles(_ text: String) -> [Double] {
    guard let data = Data(base64Encoded: text) else { return [] }
    return data.withUnsafeBytes { raw in
        (0..<(data.count / 8)).map { Double(bitPattern: raw.loadUnaligned(fromByteOffset: $0 * 8, as: UInt64.self).littleEndian) }
    }
}

private func pipelineCases() throws -> [PipelineCase] {
    var url = URL(fileURLWithPath: #filePath)
    url.deleteLastPathComponent()
    url.deleteLastPathComponent()
    let data = try Data(contentsOf: url.appendingPathComponent("Fixtures/appkit-trackpad-pipeline.json"))
    let root = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    let cases = try XCTUnwrap(root["cases"] as? [[String: Any]])
    func pair(_ value: Any?) -> [Double] { (value as? [NSNumber])?.map(\.doubleValue) ?? [] }
    return try cases.map { raw in
        let setup = try XCTUnwrap(raw["setup"] as? [String: Any])
        let momentum = try XCTUnwrap(raw["momentum"] as? [String: Any])
        let samples = try XCTUnwrap(momentum["samples"] as? [String: Any])
        let ticks = try XCTUnwrap(raw["ticks"] as? [[String: Any]]).map { tick -> PipelineTick in
            var event: (delta: Double, timestamp: Double, phase: Int)?
            if let phase = tick["eventPhase"] as? Int {
                event = (pair(tick["eventScrollingDelta"])[1], (tick["eventTimestamp"] as? NSNumber)?.doubleValue ?? 0, phase)
            }
            return PipelineTick(event: event, origin: pair(tick["canonicalOrigin"])[1], releaseVelocity: pair(tick["sharedVelocity"])[1], isStretched: tick["isStretched"] as? Bool ?? false)
        }
        return PipelineCase(
            id: try XCTUnwrap(raw["id"] as? String),
            documentHeight: pair(setup["documentFrame"])[3],
            clipHeight: pair(setup["clippingSize"])[1],
            startOrigin: pair(setup["startOrigin"])[1],
            initialDelta: pair(setup["initDelta"])[1],
            initialTimestamp: (setup["initTimestamp"] as? NSNumber)?.doubleValue ?? 0,
            ticks: ticks,
            momentumOrigin: pair(momentum["initialOrigin"])[1],
            momentumVelocity: pair(momentum["initialVelocity"])[1],
            momentumDuration: (momentum["durationUntilStop"] as? NSNumber)?.doubleValue ?? 0,
            momentumDestination: pair(momentum["destinationOrigin"])[1],
            positionsPerMillisecond: decodeDoubles(samples["posY_ms"] as? String ?? ""),
            positionsPerFrame: decodeDoubles(samples["posY_at_k_over_120s"] as? String ?? "")
        )
    }
}

final class AppKitTrackpadPipelineTests: VisibleWindowTestCase {
    private var clock = 1000.0
    private let frame = 1.0 / 120

    private func make(documentHeight: Double, clipHeight: Double) throws -> (LoomView, NSWindow, Element, ScrollLayer) {
        let rows = Int(documentHeight / 40)
        let source = """
        ScrollView {
            VStack(spacing: 0) {
                for i in range(\(rows)) { Text("Row \\(i)").frame(height: 40).fillWidth() }
            }
        }
        """
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: clipHeight))
        let view = try loomView(source, width: 300, height: clipHeight)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        clock = 1000
        view.layerScrollMotion.glide.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer)
        layer.contentsScale = 2
        return (view, window, scroll, layer)
    }

    private func send(_ view: LoomView, _ dy: Double, phase: Int64, at time: Double) throws {
        view.scrollWheel(with: try event(dy, phase: phase, at: time), at: CGPoint(x: 100, y: 100))
    }

    private func advance(_ view: LoomView) {
        clock += frame
        view.layerScrollMotion.tick(frame)
    }

    func testTheRecordedChainMatchesAppKitWhenEveryEventIsSynchronizedAtOnce() throws {
        try runRecordedChain(framePerEvent: false)
    }

    func testTheRecordedChainMatchesAppKitWhenEveryEventGetsItsOwnFrame() throws {
        try runRecordedChain(framePerEvent: true)
    }

    private func runRecordedChain(framePerEvent: Bool) throws {
        let cases = try pipelineCases()
        XCTAssertEqual(cases.count, 25)
        var dragError = 0.0
        var velocityError = 0.0
        var seedError = 0.0
        var planError = 0.0
        var glideError = 0.0
        var frameError = 0.0
        var trackError = 0.0
        var checkedSamples = 0
        for c in cases {
            let (view, _, scroll, layer) = try make(documentHeight: c.documentHeight, clipHeight: c.clipHeight)
            let motion = view.layerScrollMotion
            view.scroll(scroll, toOffset: CGFloat(c.startOrigin), animated: false)
            XCTAssertEqual(Double(scroll.scrollOffset.y), c.startOrigin, c.id)

            func compare(_ tick: PipelineTick, _ index: Int) {
                let label = "\(c.id) tick \(index)"
                dragError = max(dragError, abs(Double(scroll.scrollOffset.y) - tick.origin))
                XCTAssertEqual(Double(scroll.scrollOffset.y), tick.origin, label)
                guard let model = motion.trackpad else { return XCTFail(label) }
                XCTAssertEqual(model.canonicalOrigin, tick.origin, label)
                XCTAssertEqual(model.isStretched, tick.isStretched, label)
                velocityError = max(velocityError, abs(model.releaseVelocity - tick.releaseVelocity))
                XCTAssertEqual(model.releaseVelocity, tick.releaseVelocity, accuracy: 0.01 + abs(tick.releaseVelocity) * 1e-5, label)
            }

            func settleEvent() {
                if framePerEvent { advance(view) } else { motion.flush() }
            }

            try send(view, c.initialDelta, phase: 1, at: c.initialTimestamp)
            settleEvent()
            compare(c.ticks[0], 0)

            var released = false
            var releaseTime = 0.0
            for (index, tick) in c.ticks.enumerated().dropFirst() {
                guard let e = tick.event else {
                    XCTAssertTrue(released, "\(c.id): only the extra synchronize after the lift has no event")
                    compare(tick, index)
                    continue
                }
                let ended = e.phase == 8
                if ended {
                    releaseTime = clock
                    released = true
                }
                try send(view, e.delta, phase: ended ? 4 : 2, at: e.timestamp)
                if !ended { settleEvent() }
                compare(tick, index)
            }
            XCTAssertTrue(released, c.id)

            let seed = c.momentumVelocity
            guard c.positionsPerMillisecond.count > 1 else {
                XCTAssertFalse(motion.glide.owned, "\(c.id): no momentum when the release is at rest inside the bounds")
                XCTAssertEqual(Double(scroll.scrollOffset.y), c.momentumDestination, c.id)
                continue
            }
            let plan = try XCTUnwrap(motion.glide.plan, c.id)
            XCTAssertTrue(motion.glide.owned, c.id)
            XCTAssertEqual(plan.anchorTime, releaseTime, c.id)
            XCTAssertEqual(Double(plan.anchor), c.momentumOrigin, c.id)
            seedError = max(seedError, abs(plan.initialVelocity - seed))
            XCTAssertEqual(plan.initialVelocity, seed, accuracy: 0.01 + abs(seed) * 1e-5, c.id)
            XCTAssertEqual(Double(plan.rest), c.momentumDestination, c.id)
            XCTAssertEqual(plan.finish - plan.anchorTime, c.momentumDuration, accuracy: 1e-3, c.id)

            let exact = LoomGlidePlan(at: releaseTime, from: CGFloat(c.momentumOrigin), velocity: CGFloat(seed), maxY: CGFloat(c.documentHeight - c.clipHeight), clipHeight: CGFloat(c.clipHeight), bounceTop: true, bounceBottom: true, scale: 2)
            for (k, expected) in c.positionsPerMillisecond.enumerated() {
                let t = releaseTime + Double(k) / 1000
                planError = max(planError, abs(Double(exact.offset(at: t)) - expected))
                XCTAssertEqual(Double(exact.offset(at: t)), expected, "\(c.id) plan from the recorded seed, ms \(k)")
                glideError = max(glideError, abs(Double(plan.offset(at: t)) - expected))
                XCTAssertEqual(Double(plan.offset(at: t)), expected, "\(c.id) live plan, ms \(k)")
                checkedSamples += 1
            }
            XCTAssertEqual(Double(plan.offset(at: plan.finish)), c.momentumDestination, c.id)

            var ticksDone = 0
            for k in 1..<c.positionsPerFrame.count {
                clock = releaseTime + Double(k) / 120
                view.layerScrollMotion.tick(frame)
                guard motion.glide.owned || Double(k) / 120 >= c.momentumDuration else { return XCTFail("\(c.id): glide ended early at frame \(k)") }
                let expected = Double(k) / 120 < c.momentumDuration ? c.positionsPerFrame[k] : c.momentumDestination
                let t = clock
                let shown = Double(scroll.scrollOffset.y)
                frameError = max(frameError, abs(shown - expected))
                XCTAssertEqual(shown, expected, "\(c.id) frame \(k)")
                if let track = layer.glideTrack {
                    let onServer = Double(track.offset(at: layer.content.convertTime(t, from: nil)))
                    trackError = max(trackError, abs(onServer - shown))
                    XCTAssertEqual(onServer, shown, "\(c.id) render server frame \(k)")
                }
                ticksDone += 1
            }
            XCTAssertGreaterThan(ticksDone, 0, c.id)
            for _ in 0..<60 { advance(view) }
            XCTAssertFalse(motion.glide.owned, c.id)
            XCTAssertEqual(Double(scroll.scrollOffset.y), c.momentumDestination, "\(c.id) rests on destinationOrigin")
            XCTAssertNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey), c.id)
        }
        print("appkit pipeline framePerEvent=\(framePerEvent): cases=\(cases.count) dragOriginMaxError=\(dragError) releaseVelocityMaxError=\(velocityError) seedMaxError=\(seedError) planFromSeedMaxError=\(planError) liveGlideMaxError=\(glideError) liveFrameMaxError=\(frameError) renderServerMaxError=\(trackError) samples=\(checkedSamples)")
    }
}
