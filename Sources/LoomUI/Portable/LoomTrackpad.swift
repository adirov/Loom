import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

extension LoomInputEvent {
    var loomTrackpadSample: LoomTrackpad.Sample {
        let raw = rawScrollDelta
        return .init(x: scrollingDeltaX, y: scrollingDeltaY, rawX: raw.x, rawY: raw.y, time: timestamp,
                     phase: UInt64(eventPhase.rawValue), momentum: UInt64(eventMomentum.rawValue), count: Int64(raw.count))
    }
}

final class LoomTrackpad {
    typealias Sample = LoomWheelSample
    private let gesture: LoomBridgeObject
    var canonicalOrigin: Double { gesture.use { loom_trackpad_origin($0) } }
    var isStretched: Bool { gesture.use { loom_trackpad_stretched($0) } }
    var releaseVelocity: Double { gesture.use { loom_trackpad_velocity($0) } }

    init?(_ sample: Sample, _ track: LoomScrollStretch.Track, _ origin: CGFloat, _ scale: CGFloat) {
        guard let gesture = try? LoomBridgeObject(loom_trackpad_new(track.edges, origin, scale, sample)) else { return nil }
        self.gesture = gesture
    }

    func receive(_ sample: Sample, momentum: Bool = false) {
        gesture.use { loom_trackpad_receive($0, sample, momentum) }
    }

    func freezes(_ shown: CGFloat) -> Bool { gesture.use { loom_trackpad_freezes($0, shown) } }

    func step(_ track: LoomScrollStretch.Track, _ shown: CGFloat, lift: Bool = false) -> LoomWheelStep {
        gesture.use { loom_trackpad_step($0, track.edges, shown, lift) }
    }
}
