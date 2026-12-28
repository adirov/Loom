import LoomGeometry

enum MeasureWidthRange: UInt8 {
    case exact, narrower, idealRow, idealBox

    var isIdeal: Bool { self == .idealRow || self == .idealBox }
}

final class MeasureMemo {
    var count: UInt8 = 0
    var recalled = false
    var range1 = MeasureWidthRange.exact, range2 = MeasureWidthRange.exact
    private var roundedTextFloor = Float.nan
    var textWidth = CGFloat.nan
    var proposal1 = CGSize.zero, answer1 = CGSize.zero
    var proposal2 = CGSize.zero, answer2 = CGSize.zero

    var textFloor: CGFloat {
        get { CGFloat(roundedTextFloor) }
        set {
            let rounded = Float(newValue)
            roundedTextFloor = CGFloat(rounded) < newValue ? rounded.nextUp : rounded
        }
    }

    func reset() {
        count = 0
        recalled = false
    }

    static let overflowed: UInt8 = 3
}

struct SavedMeasures {
    var p0 = CGSize.zero, a0 = CGSize.zero
    var p1 = CGSize.zero, a1 = CGSize.zero
    var p2 = CGSize.zero, a2 = CGSize.zero
    var count: UInt8 = 0
    var range0 = MeasureWidthRange.exact
    var range1 = MeasureWidthRange.exact
    var range2 = MeasureWidthRange.exact

    init?(_ e: Element) {
        guard e.bit(Element.measuredBit) else { return nil }
        (range0, p0, a0) = (e.widthRange, e.storedProposal, e.measured)
        count = 1
        guard let m = e.measureMemo, m.count > 0 else { return }
        guard m.count < MeasureMemo.overflowed else { return nil }
        (range1, p1, a1) = (m.range1, m.proposal1, m.answer1)
        count = 2
        guard m.count > 1 else { return }
        (range2, p2, a2) = (m.range2, m.proposal2, m.answer2)
        count = 3
    }

    var asksWiderSecond: Bool { count > 1 && p1.height == p0.height && p1.width > p0.width && p1.width.isFinite }
    var asksInfiniteWidthSecond: Bool { count > 1 && p1.height == p0.height && !p1.width.isFinite && p0.width.isFinite }

    static func intrinsic(_ e: Element, depth: Int) -> Bool {
        let w = e.storedStyle.width, h = e.storedStyle.height
        let plain = e.storedStyle.rare == nil
        if let w = w, let h = h, w.isFinite, h.isFinite { return plain || e.storedStyle.layoutBox == nil }
        guard w == nil, h == nil, e.storedStyle.maxWidth == nil, e.storedStyle.maxHeight == nil, plain || e.storedStyle.layoutBox == nil else { return false }
        switch e.kind {
        case .text:
            return plain || canReuseTextWidth(e)
        case .image, .toggle, .spinner, .radialProgress, .infiniteProgress, .voiceBlob, .fireTimer, .timePicker, .codeField:
            return true
        case .zstack:
            guard depth < 4 else { return false }
            var all = true
            Element.withEach(e.layoutChildren) { c in
                if all, c.storedStyle.rare == nil || !c.storedStyle.maskContent, !intrinsic(c, depth: depth + 1) { all = false }
            }
            return all
        default:
            return false
        }
    }

    static func canReuseTextWidth(_ e: Element) -> Bool {
        e.storedStyle.counter.isEmpty && e.storedStyle.firstLineIndent == 0
    }
}
