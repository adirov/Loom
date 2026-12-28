import Foundation

extension RowDrag {
    public struct Plate<Color> {
        public let color: Color
        public let gap: (card: Element, color: Color)?
    }

    public static let followCurve = LoomSlideMotion.curve(over: 0.2)
    public static let cornersCurve = LoomCurve(kind: .timing("easeOut"), duration: 0.18, delay: 0)
    private static let heldSlideCurve = LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0)
    private static let plainSlideCurve = LoomCurve(kind: .timing("default"), duration: 0.25, delay: 0)

    public static func leavesPress(to control: NodeKind) -> Bool {
        switch control {
        case .toggle, .slider, .stepSlider, .segments, .colorPicker, .timePicker, .textField, .searchField, .tokenField, .codeField, .keyEntry: return true
        default: return false
        }
    }

    public static func row(isInteractive: @escaping (Element) -> Bool, hit: ((Element) -> Bool) -> Element?) -> (loop: Element, row: Element)? {
        if let control = hit(isInteractive), leavesPress(to: control.kind) { return nil }
        return hit { $0.reorderableRow != nil || isInteractive($0) || $0.stopsClick(interactive: isInteractive) }?.reorderableRow
    }

    public var slideCurve: LoomCurve { drag.hold ? Self.heldSlideCurve : Self.plainSlideCurve }

    public var scroll: Element? { ancestor { $0.kind == (drag.horizontal ? .hscroll : .scroll) } }

    public var roundedCard: Element? { ancestor { $0.style.clip && $0.style.cornerRadius > 0 } }

    public func plate<Color>(otherwise background: Color, color: (ColorRef?) -> Color?) -> Plate<Color>? {
        guard !drag.hold, !drag.horizontal else { return nil }
        func shown(from first: Element?) -> (card: Element, color: Color)? {
            var node = first
            while let e = node {
                if let found = color(e.style.background) { return (e, found) }
                node = e.parent
            }
            return nil
        }
        guard let own = shown(from: container) else { return Plate(color: background, gap: nil) }
        return Plate(color: own.color, gap: (own.card, shown(from: own.card.parent)?.color ?? background))
    }

    private func ancestor(where matches: (Element) -> Bool) -> Element? {
        var node: Element? = container
        while let e = node, !matches(e) { node = e.parent }
        return node
    }
}
