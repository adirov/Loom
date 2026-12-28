public struct LoomNativeCover {
    private let isPossible: Bool
    private let isRaised: (Element) -> Bool
    private var covers: [Element] = []

    public init(in document: Document, isRaised: @escaping (Element) -> Bool = { _ in true }) {
        isPossible = document.uses(.aboveNatives)
        self.isRaised = isRaised
    }

    public mutating func hides(_ e: Element) -> Bool {
        guard isPossible else { return false }
        if !covers.isEmpty, LoomInputLookup.isInput(e) || e.kind == .colorPicker, covers.contains(where: { $0 !== e && !e.isDescendant(of: $0) }) { return true }
        if let cover = raisedView(around: e), !covers.contains(where: { $0 === cover }) { covers.append(cover) }
        return false
    }

    private func raisedView(around e: Element) -> Element? {
        guard e.paintsItself else { return nil }
        var found: Element?
        for x in sequence(first: e, next: \.parent) {
            if x.style.hitThrough || x.style.opacity <= 0 { return nil }
            if found == nil, x.style.aboveNatives, isRaised(x) { found = x }
        }
        return found
    }
}

public extension Element {
    var paintsItself: Bool {
        let s = style
        switch kind {
        case .spacer:
            return false
        case .vstack, .hstack, .zstack, .list, .hlist, .grid, .wrap, .fits:
            return s.background != nil || s.borderWidth > 0 || s.shadow > 0 || storedStyle.paintsEffects || s.onTap != nil || s.onDoubleTap != nil || s.onLongPress != nil
                || s.onPress != nil || s.onDrag != nil || s.onMenu != nil
        default:
            return true
        }
    }
}
