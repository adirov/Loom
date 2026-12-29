import LoomGeometry
import Foundation

public enum ChartLegendLayout {
    public static let sidePadding: CGFloat = 16
    public static let itemHeight: CGFloat = 30
    public static let itemSpacing: CGFloat = 8
    public static let itemTextPadding: CGFloat = 40
    public static let baseCardContentHeight: CGFloat = 308

    public static func approxTextWidth(_ text: String) -> CGFloat {
        CGFloat(text.count) * 8.2
    }

    public static func titles(from series: Value) -> [String] {
        ChartData.parse(x: .null, series: series, includeValues: false).series.map(\.name)
    }

    public static func fittedTitle(
        _ title: String,
        width: CGFloat,
        measureTextWidth: (String) -> CGFloat = ChartLegendLayout.approxTextWidth
    ) -> String {
        measuredTitle(title, width: width, measureTextWidth: measureTextWidth).text
    }

    private static func measuredTitle(
        _ title: String,
        width: CGFloat,
        measureTextWidth: (String) -> CGFloat
    ) -> (text: String, width: CGFloat) {
        let available = width - sidePadding * 2 - itemTextPadding
        let fullWidth = measureTextWidth(title)
        guard fullWidth > available else { return (title, fullWidth) }
        let ellipsis = "…"
        let ellipsisWidth = measureTextWidth(ellipsis)
        guard ellipsisWidth <= available else { return ("", 0) }
        var best = (ellipsis, ellipsisWidth)
        var low = 0
        var high = title.count
        while low < high {
            let middle = (low + high + 1) / 2
            let candidate = String(title.prefix(middle)) + ellipsis
            let measured = measureTextWidth(candidate)
            if measured <= available {
                best = (candidate, measured)
                low = middle
            } else {
                high = middle - 1
            }
        }
        return best
    }

    public static func frames(
        width: CGFloat,
        titles: [String],
        measureTextWidth: (String) -> CGFloat = ChartLegendLayout.approxTextWidth
    ) -> (frames: [CGRect], height: CGFloat) {
        let layout = arrange(titles, width: width, title: { $0 }, measureTextWidth: measureTextWidth) { _, frame, _ in frame }
        return (layout.items, layout.height)
    }

    static func arrange<Source, Item>(
        _ sources: [Source],
        width: CGFloat,
        title: (Source) -> String,
        measureTextWidth: (String) -> CGFloat,
        makeItem: (Int, CGRect, String) -> Item
    ) -> (items: [Item], height: CGFloat) {
        guard sources.count > 1 else { return ([], 0) }
        var items: [Item] = []
        items.reserveCapacity(sources.count)
        var x = sidePadding
        var y: CGFloat = 0
        let maxX = width - sidePadding
        let rowWidth = max(0, maxX - sidePadding)
        for (index, source) in sources.enumerated() {
            let fitted = measuredTitle(title(source), width: width, measureTextWidth: measureTextWidth)
            let itemW = min(ceil(fitted.width + itemTextPadding), rowWidth)
            if x > sidePadding && x + itemW > maxX {
                x = sidePadding
                y += itemHeight + itemSpacing
            }
            let frame = CGRect(x: x, y: y, width: itemW, height: itemHeight)
            items.append(makeItem(index, frame, fitted.text))
            x += itemW + itemSpacing
        }
        return (items, y + itemHeight)
    }

    public static func skeletonHeight(
        width: CGFloat,
        seriesCount: Int,
        measureTextWidth: (String) -> CGFloat = ChartLegendLayout.approxTextWidth
    ) -> CGFloat {
        guard seriesCount > 1 else { return baseCardContentHeight }
        let placeholder = [String](repeating: "Series", count: min(ChartData.seriesLimit, seriesCount))
        let legendH = frames(width: width, titles: placeholder, measureTextWidth: measureTextWidth).height
        return baseCardContentHeight + legendH
    }
}
