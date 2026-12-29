import LoomGeometry

public struct LoomElementReach {
    public enum Obstacle: Equatable {
        case hidden(around: String?)
        case empty
        case outside
        case clipped(by: String)
        case covered
    }

    public struct Advice {
        public let outside: String
        public let clipped: String

        public init(outside: String, clipped: String) {
            self.outside = outside
            self.clipped = clipped
        }
    }

    public let element: Element
    public let bounds: CGRect
    public let frame: (Element) -> CGRect

    public init(_ element: Element, in bounds: CGRect, frame: @escaping (Element) -> CGRect) {
        self.element = element
        self.bounds = bounds
        self.frame = frame
    }

    public var visibleFrame: CGRect {
        var shown = frame(element).intersection(bounds)
        var ancestor: Element? = element
        while let current = ancestor {
            if Self.isHidden(current) { return .null }
            if current !== element && Self.clips(current) { shown = shown.intersection(frame(current)) }
            ancestor = current.parent
        }
        return shown
    }

    public var isVisible: Bool {
        let shown = visibleFrame
        return !shown.isNull && !shown.isEmpty
    }

    public var obstacle: Obstacle? {
        guard !isVisible else { return nil }
        var ancestor: Element? = element
        while let current = ancestor {
            if Self.isHidden(current) { return .hidden(around: current === element ? nil : current.style.id.isEmpty ? "a view" : "#\(current.style.id)") }
            ancestor = current.parent
        }
        let whole = frame(element)
        if whole.isEmpty { return .empty }
        if whole.intersection(bounds).isEmpty { return .outside }
        ancestor = element.parent
        while let current = ancestor {
            if Self.clips(current), whole.intersection(frame(current)).isEmpty {
                let name = current.kind.isScroll ? "its scroll view" : "a clipping view around it"
                return .clipped(by: current.style.id.isEmpty ? name : "#\(current.style.id)")
            }
            ancestor = current.parent
        }
        return .covered
    }

    public func hiddenReason(_ advice: Advice) -> String? {
        guard let obstacle else { return nil }
        switch obstacle {
        case let .hidden(name): return "\(name.map { "\($0) around it" } ?? "it") is hidden or fully transparent"
        case .empty: return "it has no size (\(place))"
        case .outside: return "it is outside the \(Self.whole(bounds.width))×\(Self.whole(bounds.height)) viewport (\(place)); \(advice.outside)"
        case let .clipped(name): return "it is clipped by \(name) (\(place)); \(advice.clipped)"
        case .covered: return "it is not visible (\(place))"
        }
    }

    public func tapProblem(_ advice: Advice, responds: (Element) -> Bool) -> String? {
        if let hidden = hiddenReason(advice) { return hidden }
        guard !element.style.disabled, !responds(element) else { return nil }
        return "it does not respond to taps; give it .onTap { … }, or tap the Button, Toggle or other control itself"
    }

    private var place: String {
        let r = frame(element)
        return "x \(Self.whole(r.minX)), y \(Self.whole(r.minY)), \(Self.whole(r.width))×\(Self.whole(r.height))"
    }

    private static func whole(_ v: CGFloat) -> Int { v.isFinite ? Int(max(-1_000_000, min(1_000_000, v))) : 0 }

    static func isHidden(_ e: Element) -> Bool { e.style.hidden || e.style.opacity <= 0 }

    static func clips(_ e: Element) -> Bool { e.kind.isScroll || e.style.clip }
}
