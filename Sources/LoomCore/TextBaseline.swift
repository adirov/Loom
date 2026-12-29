import CLoomBridge
import Foundation

public enum LoomTextBaseline {
    private struct Key: Hashable {
        let name: String
        let size: CGFloat
        let lineHeight: CGFloat
        let spacing: CGFloat
    }

    private static let lock = NSLock()
    private static var lifts: [Key: CGFloat] = [:]

    public static func spacing(lineHeight: CGFloat) -> CGFloat {
        floor(lineHeight * 0.12)
    }

    public static func lineHeight(_ font: LoomFont) -> CGFloat {
        font.baselineLineHeight
    }

    public static func capHeight(_ font: LoomFont) -> CGFloat { font.baselineCapHeight }

    public static func first(_ font: LoomFont) -> CGFloat {
        let height = lineHeight(font)
        let gap = spacing(lineHeight: height)
        return height - gap * 2 + lift(font, lineHeight: height, spacing: gap)
    }

    public static func keepsSystemPlacement(_ font: LoomFont) -> Bool {
        font.fontName.hasPrefix(".") || font.isMonospaced || font.baselineCapHeight <= 0
    }

    public static func lift(_ font: LoomFont, lineHeight: CGFloat, spacing: CGFloat) -> CGFloat {
        guard LoomFont.hasNativeBaselineReference, !keepsSystemPlacement(font) else { return 0 }
        let key = Key(name: font.fontName, size: font.pointSize, lineHeight: lineHeight, spacing: spacing)
        lock.lock()
        let known = lifts[key]
        lock.unlock()
        if let known { return known }
        guard let system = font.baselineReferenceFont else { return 0 }
        let value = alignedLift(font, lineHeight: lineHeight, spacing: spacing, matching: system)
        lock.lock()
        if lifts.count > 256 { lifts.removeAll(keepingCapacity: true) }
        lifts[key] = value
        lock.unlock()
        return value
    }

    public static func lift(_ font: LoomFont, lineHeight: CGFloat, spacing: CGFloat, matching reference: LoomFont) -> CGFloat {
        if keepsSystemPlacement(font) { return 0 }
        return alignedLift(font, lineHeight: lineHeight, spacing: spacing, matching: reference)
    }

    private static func alignedLift(_ font: LoomFont, lineHeight: CGFloat, spacing: CGFloat, matching reference: LoomFont) -> CGFloat {
        CGFloat(loom_label_lift(Double(lineHeight), Double(spacing), Double(capHeight(font)),
                               Double(Self.lineHeight(reference)), Double(capHeight(reference))))
    }
}
