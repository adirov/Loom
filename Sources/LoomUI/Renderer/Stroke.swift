import CLoomBridge
import LoomCore

struct StrokeDash {
    let pattern: [Double]
    let phase: Double
    let scale: Double

    init?(_ pattern: [Double], phase: Double, scale: Double) {
        let pattern = pattern.prefix(32).map { max(0, $0) }
        guard loom_stroke_shifted(pattern, pattern.count, phase, scale) else { return nil }
        (self.pattern, self.phase, self.scale) = (pattern, phase, scale)
    }
}

final class StrokeOutlines {
    static let shared = StrokeOutlines()
    static var capacity: Int { shared.handle.length }

    private let handle = loom_stroke_outlines()
    private(set) var count = 0
    private var path = VectorContent()

    deinit { _ = loom_bridge_free(handle.id) }

    func box(_ rect: LoomVectorRect, _ radii: Radii, inset: Double) -> (VectorContent, VectorNode) {
        var content = VectorContent(), node = VectorNode()
        content.verbs = Array(repeating: 0, count: 10)
        content.points = Array(repeating: 0, count: 34)
        node.verbCount = Int32(loom_stroke_box(handle.id, rect, inset, radii.tl, radii.tr, radii.br, radii.bl,
                                               &content.verbs, content.verbs.count, &content.points, content.points.count))
        return (content, node)
    }

    func trace(_ content: VectorContent, _ node: VectorNode, stroke: StrokeTrim?, dash: StrokeDash?, _ draw: (VectorContent, VectorNode) -> Void) -> Bool {
        let part = LoomStrokePart(verb: Int(node.verbStart), count: Int(node.verbCount), point: Int(node.pointStart),
                                  start: stroke?.start ?? 0, end: stroke?.end ?? 1, phase: dash?.phase ?? 0, scale: dash?.scale ?? 1)
        let pattern = dash?.pattern ?? []
        func cut(_ path: inout VectorContent) -> LoomStrokeSize {
            loom_stroke_trace(handle.id, part, content.verbs, content.verbs.count, content.points, content.points.count, pattern, pattern.count,
                              &path.verbs, path.verbs.count, &path.points, path.points.count)
        }
        var result = cut(&path)
        if result.verbs > path.verbs.count || result.points > path.points.count {
            path.verbs = Array(repeating: 0, count: max(64, result.verbs))
            path.points = Array(repeating: 0, count: max(256, result.points))
            result = cut(&path)
        }
        count = result.cached
        if result.verbs > 0 {
            var traced = VectorNode()
            traced.verbCount = Int32(result.verbs)
            draw(path, traced)
        }
        return result.complete
    }
}

extension VectorContent {
    @discardableResult
    func steps(_ node: VectorNode, stroke: StrokeTrim?, dash: StrokeDash? = nil, outlines: StrokeOutlines = .shared, _ visit: (VectorVerb, VectorStepPoints) -> Void) -> Bool {
        if dash == nil, stroke.map({ $0.start == 0 && $0.end == 1 }) ?? true {
            steps(node, visit)
            return true
        }
        return outlines.trace(self, node, stroke: stroke, dash: dash) { $0.steps($1, visit) }
    }
}
