import Foundation

package struct LoomElementRow {
    package let kind: NodeKind
    package let properties: [(PropKey, Value)]

    package init(kind: NodeKind, properties: [(PropKey, Value)]) {
        self.kind = kind
        self.properties = properties
    }
}

extension Element {
    package static func isBoxKey(_ key: PropKey) -> Bool {
        switch key {
        case .padding, .paddingH, .paddingV, .paddingTop, .paddingBottom, .paddingLeading, .paddingTrailing, .minWidth, .maxWidth, .minHeight, .maxHeight, .grow,
             .background, .cornerRadius, .mask, .borderColor, .borderWidth, .opacity, .shadow, .offsetX, .offsetY, .scale, .scaleX, .scaleY, .rotation: true
        default: false
        }
    }

    package static func tapTarget(_ row: LoomElementRow, node: Int32, locals: [Value], action: Int32, frame: CGRect) -> Element {
        let element = Element(node: node, kind: row.kind, scope: LocalScope.make(locals))
        element.updateStyle { style in
            for (key, value) in row.properties { style.apply(key, value) }
            style.onTap = action
        }
        element.frame = frame
        return element
    }

    package static func detached(_ rows: [LoomElementRow], vectors: [LoomVector], contentOnly: Bool) -> (element: Element, ancestors: [Element])? {
        var chain: [Element] = []
        for (index, row) in rows.enumerated() {
            let element = Element(node: 0, kind: row.kind, scope: LocalScope.make(capacity: 0))
            element.updateStyle { style in
                for (key, value) in row.properties where !(contentOnly && index == 0 && isBoxKey(key) && !(row.kind == .radialProgress && key == .background)) {
                    switch key {
                    case .binding:
                        style.apply(.value, value)
                        if row.kind == .text || row.kind.isFieldInput { style.apply(.text, value) }
                    case .svg:
                        style.vector = value.asInt.flatMap { vectors.indices.contains($0) ? vectors[$0] : nil }
                    default: style.apply(key, value)
                    }
                }
            }
            if let child = chain.last {
                element.children = [child]
                child.parent = element
            }
            chain.append(element)
        }
        guard let element = chain.first else { return nil }
        return (element, Array(chain.dropFirst()))
    }

    private static let glassKeys: Set<PropKey> = [.backdrop, .cornerRadius, .corners, .pathData]

    package static func detachedGlass(_ rows: [LoomElementRow], group: Bool = false) -> Element? {
        guard let row = rows.first else { return nil }
        return detached([LoomElementRow(kind: .zstack, properties: row.properties.filter { group ? $0.0 == .glassGroup : glassKeys.contains($0.0) })], vectors: [], contentOnly: false)?.element
    }

    package func place(_ size: CGSize) {
        frame = CGRect(origin: .zero, size: size)
        needsLayout = false
        subtreeNeedsLayout = false
    }

    package func adoptRustScroll(content: CGSize, size: CGSize, offset: CGPoint) {
        let bounce = kind == .scroll ? overscroll : 0
        frame.size = size
        contentSize = content
        scrollOffset = kind == .scroll ? CGPoint(x: offset.x, y: offset.y + bounce) : offset
        if kind == .scroll { sticksToBottom = isAtBottom }
    }
}

extension Document {
    package func withoutBehaviour() -> Document {
        var copy = self
        copy.actions = actions.map { _ in Action(ops: []) }
        copy.handlers = []
        copy.sources = []
        return copy
    }
}
