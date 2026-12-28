import LoomGeometry

enum MeasureWidthRange: UInt8 {
    case exact, narrower, idealRow, idealBox

    var isIdeal: Bool { self == .idealRow || self == .idealBox }
}

enum SavedMeasures {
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
