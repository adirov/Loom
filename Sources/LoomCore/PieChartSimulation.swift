import CLoomBridge
import Foundation
import LoomCoreAnimation

public enum LoomPieChartSimulation {
    public static let hoverRate: Double = 120
    public static let hoverStep: Double = 0.016 * 8 * 60 / hoverRate

    public static func easeInOut(_ x: Double) -> Double {
        LoomAnimationTiming.snappingBezier(0.42, 0, 0.58, 1, x)
    }

    public static func simulate(_ sel0: [Double], _ rad0: [Double], selected: Int?, step: Double = hoverStep) -> (selection: [Double], radius: [Double], count: Int) {
        let n = min(sel0.count, rad0.count)
        var frames: [Double] = [], room = 0, count = 40
        while count > room {
            (frames, room) = ([Double](repeating: 0, count: count * n * 2), count)
            count = loom_charts_pie_hover(sel0, rad0, n, selected ?? -1, step, &frames, frames.count)
        }
        return (Array(frames[..<(count * n)]), Array(frames[(room * n)..<((room + count) * n)]), count)
    }
}
