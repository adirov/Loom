import CLoomBridge
import Foundation

public enum ChartPreviewInteraction {
    public enum Drag: Equatable {
        case lowerHandle(offset: Double)
        case upperHandle(offset: Double)
        case pan(initialRange: ClosedRange<Double>, anchorFraction: Double)

        fileprivate init?(_ drag: LoomChartDrag) {
            switch drag.grip {
            case 1: self = .lowerHandle(offset: drag.anchor)
            case 2: self = .upperHandle(offset: drag.anchor)
            case 3: self = .pan(initialRange: drag.lower...drag.upper, anchorFraction: drag.anchor)
            default: return nil
            }
        }

        fileprivate var kept: LoomChartDrag {
            switch self {
            case let .lowerHandle(offset): return LoomChartDrag(grip: 1, lower: 0, upper: 0, anchor: offset)
            case let .upperHandle(offset): return LoomChartDrag(grip: 2, lower: 0, upper: 0, anchor: offset)
            case let .pan(range, anchor): return LoomChartDrag(grip: 3, lower: range.lowerBound, upper: range.upperBound, anchor: anchor)
            }
        }
    }

    public enum Hit: Equatable {
        case lowerHandle
        case upperHandle
        case pan
        case recenter

        public var cursor: String {
            switch self {
            case .lowerHandle, .upperHandle: return "resizeLeftRight"
            case .pan: return "openHand"
            case .recenter: return "pointingHand"
            }
        }
    }

    public struct Start: Equatable {
        public let drag: Drag?
        public let range: ClosedRange<Double>?
    }

    public static func hit(at x: CGFloat, in area: CGRect, range: ClosedRange<Double>, paged: Bool) -> Hit {
        [.lowerHandle, .upperHandle, .pan, .recenter][Int(loom_charts_strip_hit(strip(x, area, range, nil), paged))]
    }

    private static func strip(_ x: CGFloat, _ area: CGRect, _ range: ClosedRange<Double>, _ pageCount: Int?) -> LoomChartStrip {
        LoomChartStrip(x: x, left: area.minX, width: area.width, lower: range.lowerBound, upper: range.upperBound, pages: max(0, pageCount ?? 0), snaps: pageCount != nil)
    }

    public static func begin(at x: CGFloat, in area: CGRect, range: ClosedRange<Double>, clicks: Int, paged: Bool, pageCount: Int?) -> Start? {
        let press = loom_charts_strip_press(strip(x, area, range, pageCount), max(0, clicks), paged)
        return press.known ? Start(drag: Drag(press.drag), range: press.range.known ? press.range.lower...press.range.upper : nil) : nil
    }

    public static func continueDrag(_ drag: Drag, to x: CGFloat, in area: CGRect, range: ClosedRange<Double>, minRange: Double, pageCount: Int?) -> ClosedRange<Double>? {
        let next = loom_charts_strip_drag(strip(x, area, range, pageCount), drag.kept, minRange)
        return next.known ? next.lower...next.upper : nil
    }

    public static func adjacentPage(of range: ClosedRange<Double>, offset: Int, count: Int) -> ClosedRange<Double>? {
        let index = pagedIndex(center: (range.lowerBound + range.upperBound) / 2, count: count)
        let next = pagedRange(index: index + offset, count: count)
        return next == range ? nil : next
    }

    static func pagedRange(index: Int, count: Int) -> ClosedRange<Double> {
        let page = loom_charts_page(Int64(index), max(0, count))
        return page.x...page.y
    }

    static func pagedIndex(center: Double, count: Int) -> Int {
        loom_charts_page_at(center, max(0, count))
    }
}
