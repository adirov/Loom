import Foundation
import LoomCore

extension LoomTimingCurve {
    init(_ metrics: LoomRecord, _ name: String) {
        guard let points = metrics[name]?.asList?.compactMap({ $0.asFiniteDouble }), points.count == 4 else {
            preconditionFailure("Invalid split motion curve \(name)")
        }
        self.init(.bezier(points[0], points[1], points[2], points[3]))
    }
}

struct LoomSplitEdges: Equatable {
    var leading: CGFloat = 0, trailing: CGFloat = 0
}

struct LoomSplitSlide {
    let frames: [ObjectIdentifier: CGRect]
    let size: CGSize
    let edges: LoomSplitEdges, folds: Bool
    var tween: LoomSplitTween?
    var isDrawn = false, progress: CGFloat = 0

    private func edge(_ from: CGFloat, _ to: CGFloat) -> CGFloat { (from + (to - from) * progress).rounded() }

    func edges(to target: LoomSplitEdges) -> LoomSplitEdges {
        LoomSplitEdges(leading: edge(edges.leading, target.leading), trailing: edge(edges.trailing, target.trailing))
    }

    func rect(_ pane: ObjectIdentifier, to target: CGRect) -> CGRect {
        guard let from = frames[pane] else { return target }
        let x = edge(from.minX, target.minX)
        return CGRect(x: x, y: target.minY, width: from.width == target.width ? target.width : edge(from.maxX, target.maxX) - x, height: target.height)
    }
}

final class LoomSplitTween {
    let from, to: CGFloat
    let duration, start: TimeInterval
    let curve: LoomTimingCurve
    let update: (CGFloat) -> Void
    let completion: () -> Void
    var completed = false

    init(duration: Double, from: CGFloat, to: CGFloat, curve: LoomTimingCurve, start: TimeInterval, update: @escaping (CGFloat) -> Void, completion: @escaping () -> Void) {
        self.duration = duration
        self.from = from
        self.to = to
        self.curve = curve
        self.start = start
        self.update = update
        self.completion = completion
        update(from)
    }

    func step(_ now: TimeInterval) {
        guard !completed else { return }
        let t = max(0, min(1, min(now - start, duration) / duration))
        let solved = curve.value(at: t)
        update(from * CGFloat(1 - solved) + to * CGFloat(solved))
        if abs(t - 1) < Double.ulpOfOne {
            completed = true
            completion()
        }
    }
}
