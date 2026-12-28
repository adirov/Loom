import CLoomBridge

public enum LoomTextPress {
    public enum Unit: UInt8 { case character, word, paragraph, whole }

    public static func unit(clicks: Int, selectsWhole: Bool) -> Unit {
        return Unit(rawValue: loom_shown_unit(clicks, selectsWhole)) ?? .character
    }

    public static func extended(_ range: Range<Int>, to index: Int) -> Range<Int> {
        let r = loom_shown_extend(range.lowerBound, range.upperBound, index)
        return r.start..<r.end
    }
}
