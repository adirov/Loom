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
    func actionLocals(_ action: Int32, _ arguments: [Value]) -> [Value] {
        if storedStyle.onTap == action, storedStyle.onChange != action, !storedStyle.tapPoint { return Array(locals) }
        return Array(locals) + arguments
    }

    package static func isBoxKey(_ key: PropKey) -> Bool {
        switch key {
        case .padding, .paddingH, .paddingV, .paddingTop, .paddingBottom, .paddingLeading, .paddingTrailing, .minWidth, .maxWidth, .minHeight, .maxHeight, .grow,
             .background, .cornerRadius, .mask, .preventsCapture, .borderColor, .borderWidth, .opacity, .shadow, .shadowStyle, .offsetX, .offsetY, .scale, .scaleX, .scaleY, .rotation, .blur: true
        default: false
        }
    }

    package static func hostedLeaf(kind: NodeKind, style: Style, font: FontSpec, foreground: ColorRef?, size: CGSize) -> Element {
        let element = Element(node: 0, kind: kind)
        element.updateStyle { $0 = style; $0.font = font; $0.foreground = foreground }
        element.place(size)
        return element
    }

    package static func hostedTarget(_ previous: Element?, node: Int32, props: [Prop], locals: [Value], style: Style, font: FontSpec, foreground: ColorRef?, kind: NodeKind = .textField) -> Element {
        let field = previous ?? Element(node: node, kind: kind, locals: locals)
        field.updateStyle { s in
            s = style; s.font = font; s.foreground = foreground
            for prop in props {
                switch (prop.key, prop.value) {
                case let (.binding, .binding(slot)): s.binding = slot
                case let (.chartRange, .binding(slot)): s.chartRangeBinding = slot
                case let (.chartVisible, .binding(slot)): s.chartVisibleBinding = slot
                case let (key, .action(action)): s.action(key, action)
                default: break
                }
            }
        }
        if previous != nil { field.locals = locals }
        field.styleStamp &+= 1
        return field
    }

    package static func pinned(_ element: Element?, node: Int32, spec: Value, frame: CGRect) -> Element {
        let pin = element ?? Element(node: node, kind: .zstack)
        if pin.style.rowPin != spec { pin.updateStyle { $0.rowPin = spec } }
        pin.frame = frame
        return pin
    }

    package static func detached(_ rows: [LoomElementRow], vectors: [LoomVector], contentOnly: Bool) -> (element: Element, ancestors: [Element])? {
        var chain: [Element] = []
        for (index, row) in rows.enumerated() {
            let element = Element(node: 0, kind: row.kind)
            element.updateStyle { style in
                for (key, value) in row.properties where !(contentOnly && index == 0 && isBoxKey(key) && !(row.kind == .radialProgress && key == .background)) {
                    switch key {
                    case .binding:
                        style.apply(.value, value)
                        if row.kind == .text || row.kind == .textField || row.kind.isFieldInput { style.apply(.text, value) }
                    default: style.apply(key, value, vectors: vectors)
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

    package func setMediaOpacity(_ value: CGFloat) {
        updateStyle { $0.opacity = value }
        styleStamp &+= 1
    }

    package func place(_ size: CGSize) {
        frame = CGRect(origin: .zero, size: size)
        (needsLayout, subtreeNeedsLayout) = (false, false)
    }

    package func adoptPageFrames(_ reader: inout LoomRustReader, ancestors: Bool = false, runtime: LoomRustSession? = nil, placed: Bool = false, pose: ((Element) -> Void)? = nil) -> Bool {
        guard reader.count() == Int(node), reader.byte() == kind.rawValue,
              let flags = reader.byte(), let choice = reader.count(), let frame = reader.rect() else { return false }
        let was = (storedDirection, self.frame)
        adoptRustFrame(frame, direction: flags, choice: choice)
        if was != (storedDirection, frame) { touchToRoot() }
        if ancestors, style.disabled != (flags & 8 != 0) { updateStyle { $0.disabled = flags & 8 != 0 } }
        if hasExtendedStyle { pose?(self) }
        if ancestors { return reader.isAtEnd || parent?.adoptPageFrames(&reader, ancestors: true, pose: pose) == true }
        if flags & 4 != 0 {
            guard let content = reader.size(), let x = reader.double(), let y = reader.double(), let lead = reader.double() else { return false }
            if placed {
                guard let id = reader.integer(8) else { return false }
                scrollInstance = id
            }
            sticksToBottom = flags & 128 != 0
            contentSize = content; scrollOffset = CGPoint(x: x, y: y)
            contentLead = lead
        }
        var measurement: (CGSize, CGSize, MeasureWidthRange)?
        if flags & 16 != 0 {
            guard let proposal = reader.size(), let answer = reader.size(), let range = reader.byte().flatMap(MeasureWidthRange.init(rawValue:)) else { return false }
            measurement = (proposal, answer, range)
        }
        var placedTextWidth: Float?
        defer {
            if placed { needsLayout = false; subtreeNeedsLayout = false }
            if let (proposal, answer, range) = measurement { setMeasurement(proposal, answer, range) }
            else if placed { measuredFor = nil }
            if let placedTextWidth { textMeasureWidth = placedTextWidth }
        }
        if placed && kind == .text {
            guard let width = reader.double() else { return false }
            placedTextWidth = Float(width)
        }
        if flags & 32 != 0 {
            guard let shown = reader.count(), let keep = reader.count(), let offset = reader.double(), let reveal = reader.double(), let shift = reader.double(), let measures = reader.byte() else { return false }
            pagerShown = Int(Int32(truncatingIfNeeded: shown))
            pagerKeep = Int(Int32(truncatingIfNeeded: keep))
            pagerOffset = offset
            revealAnimationFrom = reveal
            setPagerShift(shift)
            measuresPages = measures != 0
        }
        if flags & 64 != 0 {
            guard let columns = reader.count() else { return false }
            if columns > 0 {
                guard let cell = reader.double(), let gap = reader.double(), let rowGap = reader.double(),
                      let width = reader.double(), let height = reader.double() else { return false }
                gridGeometry = GridGeometry(columns: columns, cellWidth: cell, spacing: gap, rowSpacing: rowGap, width: width, cellHeight: height)
            } else { gridGeometry = nil }
            guard let base = reader.double(), let total = reader.double(), let estimate = reader.double(), let header = reader.double(),
                  let count = reader.count(), var positions = reader.slice(8 * count), var heights = reader.slice(8 * count),
                  let headers: [Int] = reader.items(minimum: 4, { $0.count() }) else { return false }
            if isLazy {
                guard count == rowCount, lazyState.adoptRows(count, positions: &positions, heights: &heights) else { return false }
                (lazyState.listBase, totalHeight, estimatedRowHeight, estimatedHeaderHeight) = (base, total, estimate, header)
                sectionRows = headers
                offsetsValid = true
            }
        }
        if let runtime, flags & 8 != 0 {
            if placed {
                guard let id = reader.integer(8), let pins = reader.byte(),
                      let sticky: [Int32] = reader.items(minimum: 4, { $0.count().flatMap(Int32.init(exactly:)) }) else { return false }
                stickyNodes = sticky
                lazyState.pageInstance = id
                lazyState.pinsHeaders = pins != 0
                if pins != 0 {
                    lazyState.headerPage = runtime.pageSession
                    lazyState.headerScroll = sequence(first: self, next: { $0.layoutParent }).first(where: { $0.kind.isScroll })
                    lazyState.headerOffset = lazyState.headerScroll?.scrollOffset.y ?? 0
                } else { lazyState.headerPage = nil }
            }
            guard let lo = reader.count(), let hi = reader.count(), lo <= hi, let pin = reader.count(),
                  let dy = reader.double(), let count = reader.count() else { return false }
            renderedRange = isConcealed ? 0..<0 : lo..<hi
            headerPin = pin < rowCount ? (pin, CGFloat(dy)) : nil
            var indices: [Int] = []
            for _ in 0..<count {
                guard let index = reader.count() else { return false }
                indices.append(index)
            }
            for index in indices {
                let row = isLazy ? (index < rowCount ? lazyRows?[index] : nil) : children.indices.contains(index) ? children[index] : nil
                guard row?.adoptPageFrames(&reader, runtime: runtime, placed: placed) == true else { return false }
            }
            return true
        }
        return children.allSatisfy { $0.adoptPageFrames(&reader, runtime: runtime, placed: placed, pose: pose) }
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

    package static func slotAncestor(_ kind: NodeKind, _ rect: CGRect, corners: Value, path: Value = .null, radius: CGFloat, clips: Bool, opacity: CGFloat = 1, hidden: Bool = false) -> Element {
        let element = Element(node: 0, kind: kind)
        element.updateStyle { ($0.hidden, $0.clip, $0.corners, $0.cornerRadius, $0.opacity, $0.mask) = (hidden, clips, corners, radius, opacity, path == .null ? .null : .record(["path": path])) }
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

extension Style {
    mutating func action(_ key: PropKey, _ action: Int32) {
        switch key {
        case .onChange: self.onChange = action
        case .onMenu: self.onMenu = action
        case .onLink: self.onLink = action
        case .onTextAction: self.onTextAction = action
        case .onDrag: self.onDrag = action
        case .onMove: self.onMove = action
        case .onReveal: self.onReveal = action
        case .onLongPress: self.onLongPress = action
        case .onSwipe: self.onSwipe = action
        case .onRemove: self.onRemove = action
        case .onFocus: self.onFocus = action
        case .onHover: self.onHover = action
        case .onScrub: self.onScrub = action
        case .onPage: self.onPage = action
        case .onDrop: self.onDrop = action
        case .onDropHover: self.onDropHover = action
        case .onAccessibilityAction: self.onAccessibilityAction = action
        case .onAccessibilityPress: self.onAccessibilityPress = action
        case .onAccessibilityAdjust: self.onAccessibilityAdjust = action
        case .onDoubleTap: self.onDoubleTap = action
        case .onMagnify: self.onMagnify = action
        case .onRotate: self.onRotate = action
        case .onPress: self.onPress = action
        case .onScroll: self.onScroll = action
        case .onLook: self.onLook = action
        case .onZoom: self.onZoom = action
        case .onZoomOut: self.onZoomOut = action
        case .onAppear: self.onAppear = action
        case .onFlight: self.onFlight = action
        case .onDisappear: self.onDisappear = action
        case .onChangeOf: break
        default: self.onTap = action
        }
    }
}

extension LoomRustReader {
    package mutating func target(_ document: Document, _ node: Int, _ previous: Element?, _ inspecting: Bool, locals given: [Value]? = nil, recycling: ((Int, NodeKind) -> Element?)? = nil) -> Element? {
        var style = Style()
        guard document.nodes.indices.contains(node), let locals = given ?? values(),
              let leaf = readLeaf(into: &style, keepsRounding: true, inspecting: inspecting, vectors: document.vectors) else { return nil }
        let old = previous.flatMap { $0.node == node && $0.kind == leaf.kind ? $0 : nil } ?? recycling?(node, leaf.kind)
        return Element.hostedTarget(old, node: Int32(node), props: document.nodes[node].props, locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: leaf.kind)
    }

    package mutating func readTree(_ document: Document, reusing prior: [Element?] = [], keepingFrames: Bool = false, keepingChildren: Bool = false, recycling: ((Int, NodeKind) -> Element?)? = nil, visit: ((Element) -> Void)? = nil, pose: ((Element) -> Void)? = nil) -> Element? {
        var elements: [Element] = [], lists: [Value] = []
        while !self.isAtEnd {
            let previous = prior.indices.contains(elements.count) ? prior[elements.count] : nil
            guard let parent = self.count(), elements.isEmpty || elements.indices.contains(parent), let node = self.count() else { return nil }
            let item: Element
            let hidden = previous?.storedStyle.hidden
            if node == UInt32.max {
                guard let previous else { return nil }
                item = previous
            } else {
                guard let kind = self.byte(), let direction = self.byte(), let choice = self.count(), let rect = self.rect(),
                      let size = self.count(), var target = self.slice(size),
                      let locals = target.treeLocals(&lists), let fresh = target.target(document, node, previous, true, locals: locals, recycling: recycling), fresh.kind.rawValue == kind else { return nil }
                item = fresh
                if !keepingFrames { item.adoptRustFrame(rect, direction: direction, choice: choice, rendered: true) }
            }
            if keepingChildren {
                guard item === previous else { return nil }
                if hidden != item.storedStyle.hidden { item.forgetLayoutChildren() }
            } else {
                if item === previous {
                    item.dropLayoutChildren()
                    item.storedChildren.removeAll(keepingCapacity: true)
                }
                if !elements.isEmpty { item.attach(to: elements[parent]) }
            }
            visit?(item)
            if item.hasExtendedStyle { pose?(item) }
            elements.append(item)
        }
        return elements.first
    }

    package mutating func readLeaf(into style: inout Style, keeping kept: LoomRustSpans? = nil, keepsRounding: Bool = false, inspecting: Bool = false, vectors: [LoomVector] = []) -> (kind: NodeKind, font: FontSpec, foreground: ColorRef?)? {
        guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let own = count() else { return nil }
        for _ in 0 ..< own {
            guard let code = integer(2) else { return nil }
            guard let key = PropKey(rawValue: UInt16(code)), inspecting || kind == .searchField || kind == .textField || !Element.isBoxKey(key) || (keepsRounding && key == .cornerRadius) || (kind == .media && (key == .mask || key == .scaleX || key == .scaleY)) || (kind == .radialProgress && key == .background) else {
                guard skipValue() else { return nil }; continue
            }
            guard let v = key == .spans && kept != nil ? spans(kept!) : value() else { return nil }
            if key == .binding { style.apply(.value, v); if kind == .text || kind == .textField || kind.isFieldInput { style.apply(.text, v) } }
            else { style.apply(key, v, vectors: vectors) }
        }
        var font = style.font, foreground = style.foreground
        while !isAtEnd {
            guard byte().flatMap(NodeKind.init(rawValue:)) != nil, let n = count() else { return nil }
            var ancFont = FontSpec(), ancFontSet = false, ancFg: ColorRef?
            for _ in 0 ..< n {
                guard let code = integer(2) else { return nil }
                if let key = PropKey(rawValue: UInt16(code)) { guard let v = value() else { return nil }; Style.applyInherited(key, v, font: &ancFont, fontSet: &ancFontSet, foreground: &ancFg) }
                else if !skipValue() { return nil }
            }
            if ancFontSet { font = font.merged(with: ancFont) }
            if foreground == nil { foreground = ancFg }
        }
        return (kind, font, foreground)
    }
}
