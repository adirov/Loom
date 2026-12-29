import CLoomBridge
import Foundation

public struct LoomSpanPin: Equatable {
    public var start: CGFloat
    public var end: CGFloat
    public var height: CGFloat
    public var line: CGFloat

    public var kinks: [CGFloat] { [start - line, end - height - line] }

    public func top(at offset: CGFloat) -> CGFloat {
        min(end - height, max(start, offset + line))
    }

    public func top(at offset: CGFloat, below leading: [LoomSpanPin], viewport: CGFloat) -> CGFloat {
        stacked(at: offset, below: leading, viewport: viewport).top
    }

    public func stacked(at offset: CGFloat, below leading: [LoomSpanPin], viewport: CGFloat) -> (top: CGFloat, leader: Int?) {
        let result = placement(offset, 1, viewport, leading)
        return (result.top, result.leader >= 0 ? result.leader : nil)
    }

    func placement(_ offset: CGFloat, _ scale: CGFloat, _ viewport: CGFloat, _ leading: [LoomSpanPin]) -> LoomPinPlacement {
        let bounds: [Double] = leading.flatMap { [Double($0.start), Double($0.end), Double($0.height), Double($0.line)] }
        return loom_span_place(start, end, height, line, offset, scale, viewport, bounds, bounds.count)
    }

    public func kinks(below leading: [LoomSpanPin]) -> [CGFloat] {
        let above: Set<CGFloat> = Set(leading.map(\.height)).union([0])
        var result = kinks
        for other in leading {
            let covered: CGFloat = other.line + other.height
            result += other.kinks
            result.append(start - covered)
            result.append(end - height - covered)
            for space in above { result.append(other.start - line - height - space) }
        }
        return result
    }
}
