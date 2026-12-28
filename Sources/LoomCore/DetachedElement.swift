import CLoomBridge
import Foundation

package struct LoomElementRow {
    package let kind: NodeKind
    package let properties: [(PropKey, Value)]

    package init(kind: NodeKind, properties: [(PropKey, Value)]) { (self.kind, self.properties) = (kind, properties) }
}

package struct LoomBackdropStyle {
    package let backdrop: Value, mask: Value, corners: Value, pathData: String, glassSize: String
    package let cornerRadius: CGFloat, glassGroup: CGFloat

    package init(_ s: borrowing Style) {
        (backdrop, mask, corners, pathData, glassSize, cornerRadius, glassGroup) = (s.backdrop, s.mask, s.corners, s.pathData, s.glassSize, s.cornerRadius, s.glassGroup)
    }
}

extension Element {
    package static func isBoxKey(_ key: PropKey) -> Bool {
        switch key {
        case .padding, .paddingH, .paddingV, .paddingTop, .paddingBottom, .paddingLeading, .paddingTrailing, .minWidth, .maxWidth, .minHeight, .maxHeight, .grow,
             .background, .cornerRadius, .mask, .preventsCapture, .borderColor, .borderWidth, .opacity, .shadow, .shadowStyle, .offsetX, .offsetY, .scale, .scaleX, .scaleY, .rotation, .blur: true
        default: false
        }
    }

    package static func hostedLeaf(kind: NodeKind, style: Style, font: FontSpec, foreground: ColorRef?, size: CGSize) -> Element {
        let element = Element(node: 0, kind: kind, scope: LocalScope.make(capacity: 0))
        element.updateStyle { $0 = style; $0.font = font; $0.foreground = foreground }
        element.place(size)
        return element
    }

    package static func hostedTarget(_ previous: Element?, node: Int32, props: [Prop], locals: [Value], style: Style, font: FontSpec, foreground: ColorRef?, kind: NodeKind = .textField) -> Element {
        let field = previous ?? Element(node: node, kind: kind, scope: LocalScope.make(locals))
        field.updateStyle { s in
            s = style; s.font = font; s.foreground = foreground
            for prop in props {
                switch (prop.key, prop.value) {
                case let (.binding, .binding(slot)): s.binding = slot
                case let (.onChange, .action(action)): s.onChange = action
                case let (.onRemove, .action(action)): s.onRemove = action
                case let (.onFocus, .action(action)): s.onFocus = action
                case let (.onTap, .action(action)): s.onTap = action
                case let (.onHover, .action(action)): s.onHover = action
                case let (.onLongPress, .action(action)): s.onLongPress = action
                case let (.onMenu, .action(action)): s.onMenu = action
                case let (.onLink, .action(action)): s.onLink = action
                case let (.onTextAction, .action(action)): s.onTextAction = action
                case let (.onReveal, .action(action)): s.onReveal = action
                case let (.onSwipe, .action(action)): s.onSwipe = action
                case let (.onScroll, .action(action)): s.onScroll = action
                case let (.onMagnify, .action(action)): s.onMagnify = action
                case let (.onRotate, .action(action)): s.onRotate = action
                case let (.onAccessibilityAction, .action(action)): s.onAccessibilityAction = action
                case let (.onAccessibilityAdjust, .action(action)): s.onAccessibilityAdjust = action
                case let (.onAccessibilityPress, .action(action)): s.onAccessibilityPress = action
                default: break
                }
            }
        }
        if !field.scope.elementsEqual(locals) { field.scope.assign(locals) }
        field.styleStamp &+= 1
        return field
    }

    package static func pinned(_ element: Element?, node: Int32, spec: Value, frame: CGRect) -> Element {
        let pin = element ?? Element(node: node, kind: .zstack, scope: .empty)
        if pin.style.rowPin != spec { pin.updateStyle { $0.rowPin = spec } }
        pin.frame = frame
        return pin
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
                        if row.kind == .text || row.kind == .textField || row.kind.isFieldInput { style.apply(.text, value) }
                    case .svg:
                        style.vector = value.asInt.flatMap { vectors.indices.contains($0) ? vectors[$0] : nil }
                    default: style.apply(key, value)
                    }
                }
            }
            if row.kind == .text || row.kind == .stepSlider || row.kind == .segments, element.storedStyle.layoutDirection == Style.rightToLeftDirection { element.storedDirection = Element.directionRTL }
            if let child = chain.last { element.children = [child]; child.parent = element }
            chain.append(element)
        }
        return chain.first.map { ($0, Array(chain.dropFirst())) }
    }

    package func take(_ next: Element) {
        let holder = next.parent
        styleStamp &+= 1; textLayout = nil; measuredFor = nil; hitFlags = next.hitFlags
        updateStyle { $0 = next.storedStyle }
        holder?.children = [self]
        parent = holder
        touched = true; uniformPaint = false; dirty = [.layout, .paint]
    }

    package func place(_ size: CGSize) {
        frame = CGRect(origin: .zero, size: size)
        (needsLayout, subtreeNeedsLayout) = (false, false)
    }

    package func adoptPageFrames(_ reader: inout LoomRustReader, ancestors: Bool = false, runtime: LoomRuntime? = nil, pose: ((Element) -> Void)? = nil) -> Bool {
        guard reader.count() == Int(node), reader.byte() == kind.rawValue,
              let flags = reader.byte(), let choice = reader.count(), let frame = reader.rect() else { return false }
        adoptRustFrame(frame, direction: flags, choice: choice)
        if ancestors, style.disabled != (flags & 8 != 0) { updateStyle { $0.disabled = flags & 8 != 0 } }
        if hasExtendedStyle { pose?(self) }
        if ancestors { return reader.isAtEnd || parent?.adoptPageFrames(&reader, ancestors: true, pose: pose) == true }
        #if LOOM_NO_SWIFT_ENGINE && LOOM_PORTABLE
        rendered = true
        if flags & 4 != 0 {
            guard let content = reader.size(), let x = reader.double(), let y = reader.double(), let lead = reader.double() else { return false }
            _ = adoptRustScroll(content: content, size: frame.size, offset: CGPoint(x: x, y: y))
            if kind == .scroll { sticksToBottom = flags & 16 != 0 }
            contentLead = lead
        }
        if flags & 8 != 0 {
            guard let runtime, let lo = reader.count(), let hi = reader.count(), lo <= hi, let pin = reader.count(),
                  let dy = reader.double(), let count = reader.count() else { return false }
            renderedRange = lo..<hi
            headerPin = pin < rowCount ? (pin, CGFloat(dy)) : nil
            var indices: [Int] = []
            for _ in 0..<count {
                guard let index = reader.count() else { return false }
                indices.append(index)
            }
            if isLazy {
                let kept = Set(indices)
                for row in children {
                    if let index = reorderIndex(of: row), !kept.contains(index) { runtime.unrealize(self, row: index) }
                }
            }
            for index in indices {
                let row = isLazy ? runtime.realize(self, row: index) : children.indices.contains(index) ? children[index] : nil
                guard row?.adoptPageFrames(&reader, runtime: runtime) == true else { return false }
            }
            return true
        }
        #endif
        return children.allSatisfy { $0.adoptPageFrames(&reader, runtime: runtime, pose: pose) }
    }

    package func adoptRustFrame(_ rect: CGRect, direction: UInt8, choice: Int? = nil, rendered: Bool? = nil, proposal: CGSize? = nil) {
        frame = rect
        storedDirection = (direction & 1 == 0 ? 0 : Element.directionRTL) | (direction & 2 == 0 ? 0 : Element.directionMirrored)
        if kind == .fits, let choice { fitsChoice = choice }
        guard let rendered else { return }
        self.rendered = rendered
        (needsLayout, subtreeNeedsLayout, measuredFor) = (proposal == nil, false, proposal)
    }

    package func lendSlot() -> () -> Void {
        let (style, above) = (storedStyle, parent)
        return { [unowned self] in (storedStyle, parent) = (style, above); invalidateLayout() }
    }

    package func adoptSlot(_ rect: CGRect, under above: Element?) { frame = rect; rendered = true; parent = above }

    package static func slotAncestor(_ kind: NodeKind, _ rect: CGRect, corners: Value, path: Value = .null, radius: CGFloat, clips: Bool, opacity: CGFloat = 1) -> Element {
        let element = Element(node: 0, kind: kind, scope: .empty)
        element.updateStyle { ($0.clip, $0.corners, $0.cornerRadius, $0.opacity, $0.mask) = (clips, corners, radius, opacity, path == .null ? .null : .record(["path": path])) }
        element.frame = rect
        return element
    }

    package func adoptRustScroll(content: CGSize, size: CGSize, offset: CGPoint) -> (moved: Bool, resized: Bool) {
        let bounce = kind == .scroll ? overscroll : 0, old = (scrollOffset, contentSize)
        rendered = true; frame.size = size; contentSize = content
        if content.height > size.height { contentLead = 0 }
        if loomRustControls { scrollOffset = CGPoint(x: offset.x, y: loom_slide_adopt(offset.y, bounce, kind == .scroll)) }
        else { scrollOffset = kind == .scroll ? CGPoint(x: offset.x, y: offset.y + bounce) : offset }
        if kind == .scroll { sticksToBottom = isAtBottom }; return (scrollOffset != old.0, contentSize != old.1)
    }
}

extension Document {
    package func withoutBehaviour() -> Document {
        var copy = self
        copy.actions = actions.map { _ in Action(ops: []) }
        (copy.handlers, copy.sources) = ([], [])
        for name in ["widthState", "heightState"] where meta[name] != nil { copy.meta[name] = nil }
        return copy
    }
}
