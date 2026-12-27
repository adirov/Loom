import CLoomBridge

public enum LoomTextPress {
    public enum Unit: UInt8 { case character, word, paragraph, whole }

    public static func unit(clicks: Int, selectsWhole: Bool) -> Unit {
        if loomRustControls { return Unit(rawValue: loom_shown_unit(clicks, selectsWhole)) ?? .character }
        return clicks < 2 ? .character : clicks == 3 ? .paragraph : selectsWhole ? .whole : .word
    }

    public static func extended(_ range: Range<Int>, to index: Int) -> Range<Int> {
        if loomRustControls { let r = loom_shown_extend(range.lowerBound, range.upperBound, index); return r.start..<r.end }
        return index < 0 ? range : min(range.lowerBound, index)..<max(range.upperBound, index)
    }
}
