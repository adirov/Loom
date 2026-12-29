import CLoomBridge
import Foundation

public enum LoomSegmentsGeometry {
    public static let height: CGFloat = 40
    public static let compactHeight: CGFloat = 30
    public static let lensInset: CGFloat = 3
    public static let itemInset: CGFloat = 16
    public static let overlappingItemInset: CGFloat = 12
    public static let itemOverlap: CGFloat = 8
    public static let iconSize: CGFloat = 18
    public static let iconTitleSpacing: CGFloat = 2
    public static let iconSpacing: CGFloat = 1

    public static func iconsExtent(_ count: Int) -> CGFloat {
        guard count > 0 else { return 0 }
        return iconTitleSpacing + CGFloat(count) * iconSize + CGFloat(count - 1) * iconSpacing
    }

    public static func iconX(textWidth: CGFloat, index: Int) -> CGFloat {
        textWidth + iconTitleSpacing + CGFloat(index) * (iconSize + iconSpacing)
    }

    public static func itemSize(text: CGSize, iconCount: Int) -> CGSize {
        guard iconCount > 0 else { return text }
        return CGSize(width: text.width + iconsExtent(iconCount), height: max(text.height, iconSize))
    }

    public static func contentSize(labelWidths: [CGFloat], fits: Bool, compact: Bool, maxWidth: CGFloat) -> CGSize? {
        let needed = labelWidths.reduce(lensInset * 2) { $0 + ceil($1) + itemInset * 2 }
        let standard = CGFloat(max(1, labelWidths.count)) * 68 + 6
        guard needed > standard || fits else { return nil }
        return CGSize(width: maxWidth.isFinite ? min(needed, fits ? maxWidth : max(standard, maxWidth)) : needed, height: compact ? compactHeight : height)
    }

    public static func size(_ style: ElementStyle, labelWidths: [CGFloat], hasIcons: Bool, maxWidth: CGFloat) -> CGSize? {
        if style.overlapping {
            let height = style.compact ? compactHeight : height
            return CGSize(width: overlappingFrames(labelWidths: labelWidths, height: height).last?.maxX ?? 0, height: height)
        }
        guard style.width == nil, style.maxWidth != .infinity, style.widthPercent == nil else { return nil }
        return contentSize(labelWidths: labelWidths, fits: style.fit || hasIcons, compact: style.compact, maxWidth: maxWidth)
    }

    public static func titleFont(_ base: FontSpec, compact: Bool, style: LoomCompactSegmentStyle? = nil) -> FontSpec {
        var font = base
        font.style = nil
        font.monospaced = nil
        font.digits = nil
        font.lineHeightBits = 0
        font.size = style?.fontSize ?? (compact ? 13 : 14)
        font.weight = "medium"
        return font
    }

    public static func overlappingFrames(labelWidths: [CGFloat], height: CGFloat) -> [CGRect] {
        var x: CGFloat = 0
        return labelWidths.map { labelWidth in
            let frame = CGRect(x: x, y: 0, width: labelWidth + overlappingItemInset * 2, height: height)
            x = frame.maxX - itemOverlap
            return frame
        }
    }

    public static func slot(at x: CGFloat, frames: [CGRect]) -> Int? { frames.firstIndex { x >= $0.minX && x < $0.maxX } }

    public static func nearestSlot(to x: CGFloat, frames: [CGRect]) -> Int? {
        frames.indices.min { abs(frames[$0].midX - x) < abs(frames[$1].midX - x) }
    }

    public static func slotWidths(itemWidths: [CGFloat], availableWidth: CGFloat, paddingAllowance: CGFloat) -> [CGFloat]? {
        var widths = itemWidths.map { Double($0) }
        guard loom_segments_fit(&widths, widths.count, availableWidth, paddingAllowance) else { return nil }
        return widths.map { CGFloat($0) }
    }

    private static func recordField(_ v: Value, _ key: String) -> Value? {
        if case let .record(r) = v { return r[key] }
        return nil
    }

    public static func isTinted(_ backdrop: Value) -> Bool {
        guard let tint = recordField(backdrop, "tint") else { return false }
        return tint != .null
    }

    static func isDark(_ backdrop: Value) -> Bool { recordField(backdrop, "appearance")?.text == "dark" }

    public static func glass(_ v: Value) -> Value {
        var fields: [String: Value] = [:]
        if case let .record(r) = v { fields = r.dictionary }
        fields["material"] = .string("glass")
        if fields["radius"] == nil && fields["cornerRadius"] == nil { fields["radius"] = .int(999) }
        return .record(fields)
    }

    public static func selectionFrame(at position: CGFloat, slots: [CGRect]) -> CGRect {
        LoomStepSliderGeometry.rect(loom_segments_selection(position, slots.map { LoomControlRect($0) }, slots.count))
    }

    public static func position(forCenterX x: CGFloat, slots: [CGRect]) -> CGFloat {
        loom_segments_position(x, slots.map { LoomControlRect($0) }, slots.count)
    }
}
