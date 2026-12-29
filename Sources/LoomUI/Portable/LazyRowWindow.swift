import Foundation
import LoomGeometry
import LoomCore

enum LoomRowSearch {
    static func first(atOrAfter y: CGFloat, in offsets: [CGFloat]) -> Int {
        offsets.prefixEnd { $0 < y }
    }

    static func firstShown(in list: Element, from y: CGFloat, height: CGFloat, key: (Element) -> Value?) -> (key: Value, offset: CGFloat)? {
        let offsets = list.rowOffsets
        guard let rows = list.lazyRows, offsets.count == rows.count else { return nil }
        let heights = list.rowHeightList
        var row = max(0, first(atOrAfter: y, in: offsets) - 1)
        while row < rows.count && offsets[row] < y + height {
            if let shown = rows[row], row < heights.count, heights[row] > 0.5, offsets[row] + heights[row] > y + 0.5, let key = key(shown) {
                return (key, offsets[row])
            }
            row += 1
        }
        return nil
    }
}

struct LoomRowWindow {
    let lower: CGFloat
    let upper: CGFloat

    init(top: CGFloat, viewport: CGFloat, padding: CGFloat) {
        lower = top - viewport * padding
        upper = top + viewport * (1 + padding)
    }
}
