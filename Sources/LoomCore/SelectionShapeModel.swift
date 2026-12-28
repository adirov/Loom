import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomSelectionShapeModel {
    public enum Segment: Equatable {
        case move(CGPoint), line(CGPoint), arc(corner: CGPoint, next: CGPoint, radius: CGFloat), close
    }
    static func marks(_ kind: UInt8, _ rects: [LoomControlRect], _ a: CGFloat = 0, _ b: CGFloat = 0) -> ArraySlice<LoomSelectionMark> {
        let capacity = kind == 1 || kind == 3 ? 4 * rects.count : rects.count + 2
        var output = Array(repeating: LoomSelectionMark(), count: capacity)
        let count = loom_selection_marks(kind, rects, rects.count, a, b, &output, capacity)
        return output.prefix(count)
    }

    public static func radius(lineHeight: CGFloat) -> CGFloat {
        loom_selection_radius(lineHeight)
    }

    public static func band(baseline: CGFloat, lineHeight: CGFloat, metrics: LoomLineMetrics) -> (y: CGFloat, height: CGFloat) {
        let r = loom_selection_band(baseline, lineHeight, metrics.descent, metrics.leading)
        return (r.y, r.height)
    }

    public static func groups(_ rects: [CGRect], minWidth: CGFloat = 2) -> [[CGRect]] {
        return marks(0, rects.map(LoomControlRect.init), minWidth).reduce(into: [[CGRect]]()) { groups, mark in
            if mark.kind == 1 { groups.append([]) }
            let r = mark.rect
            groups[groups.count - 1].append(CGRect(x: r.x, y: r.y, width: r.width, height: r.height))
        }
    }

    public static func outline(_ group: [CGRect]) -> [CGPoint] {
        return marks(1, group.map(LoomControlRect.init)).map { CGPoint(x: $0.rect.x, y: $0.rect.y) }
    }

    public static func segments(_ points: [CGPoint], outerRadius: CGFloat, innerRadius: CGFloat) -> [Segment] {
        return marks(2, points.map { .init(x: $0.x, y: $0.y, width: 0, height: 0) }, outerRadius, innerRadius).map { mark in
            let r = mark.rect, point = CGPoint(x: r.x, y: r.y)
            switch mark.kind {
            case 0: return .move(point)
            case 1: return .line(point)
            case 2: return .arc(corner: point, next: CGPoint(x: r.width, y: r.height), radius: mark.radius)
            default: return .close
            }
        }
    }

    public static func segments(_ rects: [CGRect], radius: CGFloat) -> [Segment] {
        groups(rects).flatMap { segments(outline($0), outerRadius: radius, innerRadius: radius) }
    }

    public static func lineRects(_ lines: [(frame: CGRect, flush: CGFloat)], width: CGFloat, join: CGFloat,
                                 padding: (side: CGFloat, top: CGFloat, bottom: CGFloat) = (0, 0, 0)) -> [CGRect] {
        var rects = Array(repeating: LoomControlRect(), count: lines.count)
        let data = lines.map { LoomSelectionLine(rect: .init($0.frame), flush: $0.flush) }
        guard loom_selection_lines(data, data.count, width, join, padding.side, padding.top, padding.bottom, &rects) else { return [] }
        return rects.map { CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height) }
    }
}
