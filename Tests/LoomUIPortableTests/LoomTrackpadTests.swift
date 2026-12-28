import XCTest
@testable import LoomCore
@testable import LoomUI

private struct GestureFixtureFile: Decodable {
    struct PipelineSetup: Decodable {
        let documentFrame: [Double]
        let clippingSize: [Double]
        let startOrigin: [Double]
        let initDelta: [Double]
        let initTimestamp: Double
    }

    struct PipelineTick: Decodable {
        let eventScrollingDelta: [Double]?
        let eventTimestamp: Double?
        let eventPhase: UInt?
        let canonicalOrigin: [Double]
        let sharedVelocity: [Double]
        let isStretched: Bool
    }

    struct PipelineMomentum: Decodable {
        let initialOrigin: [Double]
        let initialVelocity: [Double]
    }

    struct PipelineCase: Decodable {
        let id: String
        let setup: PipelineSetup
        let ticks: [PipelineTick]
        let momentum: PipelineMomentum
    }

    struct Pipeline: Decodable {
        let cases: [PipelineCase]
    }

    let trackpadPipeline: Pipeline
}

final class LoomTrackpadTests: XCTestCase {
    func testLiveTrackpadMatchesAppKitThroughLift() throws {
        let fixture = try JSONDecoder().decode(GestureFixtureFile.self, from: appKitRecording("appkit-gesture"))
        XCTAssertFalse(fixture.trackpadPipeline.cases.isEmpty)
        var ledger = RecordingComparison()
        for recording in fixture.trackpadPipeline.cases {
            let setup = recording.setup, height = setup.clippingSize[1]
            XCTAssertEqual(setup.documentFrame[1], 0)
            let track = LoomScrollStretch.Track(furthest: setup.documentFrame[3] - height, length: height, start: true, end: true)
            func sample(_ delta: [Double], _ time: Double, _ phase: UInt) -> LoomTrackpad.Sample {
                .init(x: delta[0], y: delta[1], rawX: delta[0] + 0, rawY: delta[1] + 0, time: time, phase: UInt64(phase), momentum: 0, count: 0)
            }
            var shown = setup.startOrigin[1]
            let pad = try XCTUnwrap(LoomTrackpad(sample(setup.initDelta, setup.initTimestamp, 0), track, shown, 2))
            for (index, expected) in recording.ticks.enumerated() {
                if let delta = expected.eventScrollingDelta, let timestamp = expected.eventTimestamp, let phase = expected.eventPhase {
                    pad.receive(sample(delta, timestamp, phase))
                }
                let tick = pad.step(track, shown, lift: index == recording.ticks.count - 1)
                let label = "\(recording.id) tick \(index)"
                ledger.exact("\(label) origin", tick.origin, expected.canonicalOrigin[1])
                ledger.exact("\(label) movement", tick.by, expected.canonicalOrigin[1] - shown)
                ledger.exact("\(label) release", tick.velocity, expected.sharedVelocity[1])
                ledger.flag("\(label) stretch", pad.isStretched, expected.isStretched)
                shown = tick.origin
            }
            ledger.exact(recording.id, pad.canonicalOrigin, recording.momentum.initialOrigin[1])
            ledger.exact(recording.id, pad.releaseVelocity, recording.momentum.initialVelocity[1])
        }
        ledger.report()
    }

    func testMomentumEndJudgesStretchAtTheShownOrigin() throws {
        let track = LoomScrollStretch.Track(furthest: 1600, length: 400, start: true, end: true)
        let pad = try XCTUnwrap(LoomTrackpad(.init(x: 0, y: 0, rawX: 0, rawY: 0, time: 100, phase: 0, momentum: 0, count: 0), track, 1590, 2))
        _ = pad.step(track, 1590)
        for (delta, time) in [(-30.0, 100.01), (-4.0, 100.02)] {
            pad.receive(.init(x: 0, y: delta, rawX: 0, rawY: delta, time: time, phase: UInt64(LoomEventPhase.changed.rawValue), momentum: 0, count: 0))
            _ = pad.step(track, pad.canonicalOrigin)
        }
        XCTAssertEqual(pad.canonicalOrigin, 1624)
        XCTAssertFalse(pad.isStretched)
        let origins: [CGFloat] = [CGFloat(pad.canonicalOrigin), 1600.5, 1600.25, 1500, -3]
        XCTAssertEqual(origins.map(pad.freezes), [false, false, true, true, false])
    }
}
