import Foundation

public enum LoomKeyframeSizes {
    public static func edgeOffset(_ value: Double, of model: Double, anchor: Double) -> Double {
        (value - model) * anchor
    }

    public static func frame(_ model: CGRect, width: Double?, height: Double?, anchor: CGPoint, movesAnchor: Bool) -> CGRect {
        func side(_ value: Double?, _ origin: CGFloat, _ length: CGFloat, _ anchor: CGFloat) -> (origin: CGFloat, length: CGFloat) {
            guard let value else { return (origin, length) }
            let shown = max(0, value), anchor = Double(anchor)
            let shift = movesAnchor ? edgeOffset(shown, of: Double(length), anchor: anchor) : 0
            return (CGFloat(Double(origin) + (Double(length) - shown) * anchor + shift), CGFloat(shown))
        }
        let x = side(width, model.minX, model.width, anchor.x), y = side(height, model.minY, model.height, anchor.y)
        return CGRect(x: x.origin, y: y.origin, width: x.length, height: y.length)
    }
}
