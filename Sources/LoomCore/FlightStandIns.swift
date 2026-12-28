import CLoomBridge
import Foundation

public struct LoomFlightStandInQueue<Poster: AnyObject, Picture: AnyObject> {
    public struct Pass {
        public fileprivate(set) var dropped: [Poster] = [], fading: [Poster] = []
        public fileprivate(set) var schedulesNext = false
    }

    private struct Entry {
        weak var poster: Poster?, picture: Picture?
        let until: Double
    }

    private var entries: [Entry] = []
    private var isPolling = false

    public init() {}

    public mutating func add(_ poster: Poster, over picture: Picture, until: Double) {
        entries.append(Entry(poster: poster, picture: picture, until: until))
    }

    public mutating func pollFired() { isPolling = false }

    public mutating func check(at now: Double, covers: (Poster, Picture) -> Bool, isDrawn: (Picture) -> Bool) -> Pass {
        var pass = Pass()
        entries.removeAll { entry in
            guard let poster = entry.poster else { return true }
            guard let picture = entry.picture, covers(poster, picture) else {
                pass.dropped.append(poster)
                return true
            }
            guard LoomPresentationHostPlan.shouldFadeStandIn(now: now, until: entry.until, hasVisiblePixels: isDrawn(picture)) else { return false }
            pass.fading.append(poster)
            return true
        }
        if loom_flight_poll(entries.isEmpty, isPolling) {
            (isPolling, pass.schedulesNext) = (true, true)
        }
        return pass
    }
}

package enum LoomPictureSample {
    package static let side = 8
    package static let bytes = side * side * 4

    package static func isVisible(rgba: Data) -> Bool {
        guard rgba.count >= bytes else { return false }
        return stride(from: rgba.startIndex + 3, to: rgba.startIndex + bytes, by: 4).contains { rgba[$0] > 0 }
    }
}
