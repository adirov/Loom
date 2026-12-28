import CLoomBridge
import Foundation
import LoomCore

struct LoomViewportFlight {
    struct Pose {
        let translation: CGPoint, mirrored: Bool
    }

    private let rowX, rowY, rowScaleX, rowScaleY, bubbleX, bubbleY, bubbleWidth, bubbleHeight: [Double]?
    let count: Int

    init?(bubble: LoomKeyframes?, row: LoomKeyframes?) {
        let bubble = bubble?.values, row = row?.values
        (rowX, rowY, rowScaleX, rowScaleY) = (row?["x"], row?["y"], row?["scaleX"], row?["scaleY"])
        (bubbleX, bubbleY, bubbleWidth, bubbleHeight) = (bubble?["x"], bubble?["y"], bubble?["width"], bubble?["height"])
        count = [rowX, rowY, rowScaleX, rowScaleY, bubbleX, bubbleY, bubbleWidth, bubbleHeight].reduce(0) { max($0, $1?.count ?? 0) }
        guard count >= 2 else { return nil }
    }

    static func landing(_ frames: LoomKeyframes, maximumDuration: Double) -> Double? {
        frames.since.map { loom_flight_landing($0, frames.delay, frames.duration, maximumDuration) }
    }

    func frames(resting: CGRect, rowCenter: CGPoint, bubble: Pose?, row: Pose?) -> [CGRect] {
        let rowBase = row?.translation ?? .zero, bubbleBase = bubble?.translation ?? .zero
        let tracks = [rowX, rowY, rowScaleX, rowScaleY, bubbleX, bubbleY, bubbleWidth, bubbleHeight]
        let lengths = tracks.map { Int64($0?.count ?? -1) }, data = tracks.flatMap { $0 ?? [] }
        let viewport = LoomFlightViewport(resting: .init(resting), cx: rowCenter.x, cy: rowCenter.y, rowX: rowBase.x, rowY: rowBase.y,
                                          bubbleX: bubbleBase.x, bubbleY: bubbleBase.y, rowMirrored: row?.mirrored == true, bubbleMirrored: bubble?.mirrored == true)
        var result = Array(repeating: LoomControlRect(), count: count)
        guard loom_flight_frames(viewport, lengths, lengths.count, data, data.count, &result, count) else { return [] }
        return result.map { CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height) }
    }

    static func contentsRect(layerRect: CGRect, attached: CGRect, contentsFlipped: Bool) -> CGRect {
        let r = loom_flight_contents(.init(layerRect), .init(attached), contentsFlipped)
        return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
    }
}
