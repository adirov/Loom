import CLoomBridge

public enum GlassTabInk {
    public static let highlightBlur = loom_tab_ink_blur()
    public static let same = matrix(LOOM_TAB_SAME)

    private static func matrix(_ mode: UInt32, dark: Bool = false, color: [Double] = [], source: [Double] = [], amount: Double = 0) -> [Double] {
        var result = [Double](repeating: 0, count: 20)
        let rgb = color.isEmpty ? [0.0] : color, input = source.isEmpty ? [0.0] : source
        guard loom_tab_ink_matrix(mode, dark, rgb, color.count, input, source.count, amount, &result, 20) else { return source }
        return result
    }

    public static func highlight(dark: Bool) -> [Double] { matrix(LOOM_TAB_HIGHLIGHT, dark: dark) }
    public static func neutral(dark: Bool) -> [Double] { matrix(LOOM_TAB_NEUTRAL, dark: dark) }
    public static func selected(_ color: [Double], dark: Bool) -> [Double] { matrix(LOOM_TAB_SELECTED, dark: dark, color: color) }

    public static func blend(_ matrix: [Double], from color: [Double], by amount: Double) -> [Double] {
        guard color.count >= 3, matrix.count == 20 else { return matrix }
        return Self.matrix(LOOM_TAB_BLEND, color: color, source: matrix, amount: amount)
    }
}
