import CLoomBridge
import Foundation

public struct LoomSpanPin: Equatable {
    public var start, end, height, line: CGFloat

    @inlinable init(start: CGFloat, end: CGFloat, height: CGFloat, line: CGFloat) {
        (self.start, self.end, self.height, self.line) = (start, end, height, line)
    }
    var bounds: LoomPinBounds { LoomPinBounds(start: start, end: end, height: height, line: line) }
    public var kinks: [CGFloat] { kinks(below: []) }

    public func top(at offset: CGFloat) -> CGFloat { placement(offset, 1, 0, []).top }

    public func top(at offset: CGFloat, below leading: [LoomSpanPin], viewport: CGFloat) -> CGFloat {
        stacked(at: offset, below: leading, viewport: viewport).top
    }

    public func stacked(at offset: CGFloat, below leading: [LoomSpanPin], viewport: CGFloat) -> (top: CGFloat, leader: Int?) {
        let result = placement(offset, 1, viewport, leading)
        return (result.top, result.leader >= 0 ? result.leader : nil)
    }

    func placement(_ offset: CGFloat, _ scale: CGFloat, _ viewport: CGFloat, _ leading: [LoomSpanPin],
                   path: [CGFloat] = [], spot: CGFloat? = nil) -> LoomPinPlacement {
        let leaders = leading.map(\.bounds)
        return loom_span_place(bounds, offset, scale, viewport, leaders, leaders.count, path, path.count, spot == nil, spot ?? offset)
    }

    public func kinks(below leading: [LoomSpanPin]) -> [CGFloat] {
        let leaders = leading.map(\.bounds)
        var values = [CGFloat](repeating: 0, count: 2 + 6 * leading.count)
        while true {
            let n = loom_span_turns(bounds, leaders, leaders.count, &values, values.count)
            if n <= values.count { values.removeLast(values.count - n); return values }
            values = [CGFloat](repeating: 0, count: n)
        }
    }
}
