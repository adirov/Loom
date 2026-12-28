import CLoomBridge
import Foundation

public struct ChartPieLayout: Equatable {
    public struct Label: Equatable {
        public let center: CGPoint
        public let fontSize: CGFloat
    }

    public struct Sector: Equatable {
        public let center: CGPoint
        public let label: Label?
    }

    public let center: CGPoint
    public let radius: CGFloat
    public let sliceRadius: CGFloat

    public init(size: CGSize) {
        center = CGPoint(x: size.width / 2, y: size.height / 2)
        radius = min(size.width, size.height) / 2
        sliceRadius = radius - radius / 15
    }

    public func sector(_ slice: ChartPieSlice, sliceCount: Int, pop: Double) -> Sector {
        let circle = LoomChartCircle(x: center.x, y: center.y, radius: radius, reach: sliceRadius)
        let place = loom_charts_slice_place(circle, slice.startAngle, slice.endAngle, slice.fraction, max(0, sliceCount), pop)
        let label = place.size > 0 ? Label(center: CGPoint(x: place.label.x, y: place.label.y), fontSize: place.size) : nil
        return Sector(center: CGPoint(x: place.center.x, y: place.center.y), label: label)
    }
}
