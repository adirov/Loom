import LoomCore

private enum PictureSizeCheck {
    static let iconModifierKeys: Set<PropKey> = [
        .symbol, .foreground, .tint, .greyTint, .font, .fontSize, .fontWeight,
        .checkmark, .flipsForRightToLeft, .hoverTint, .pressTint, .disabledTint,
        .hoverImage, .pressImage
    ]

    static let pictureExtensions = [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".heic", ".avif", ".bmp"
    ]

    static let placeholderKinds: Set<NodeKind> = [
        .rect, .circle, .spinner, .radialProgress, .infiniteProgress, .media
    ]

    static let hostContentModes: Set<String> = [
        "fill", "fit", "aspect", "aspectFill", "stretch", "center"
    ]

    static func isBundledIconName(_ name: String) -> Bool {
        name.isEmpty || name.hasPrefix("theme:") || name.hasPrefix("icon.") || name.hasPrefix("symbol:")
    }

    static func isHostName(_ name: String) -> Bool {
        if isBundledIconName(name) { return false }
        let lower = name.lowercased()
        return lower.contains(":") || lower.contains("/") || pictureExtensions.contains { lower.hasSuffix($0) }
    }

    static func message(hasWidth: Bool, hasHeight: Bool) -> String {
        if hasWidth {
            return "a picture without a height or a placeholder: its height starts at zero and shifts the layout when it arrives. Give it .frame(width: …, height: …), .aspect(…), or .fillHeight() inside a sized container"
        }
        if hasHeight {
            return "a picture without a width or a placeholder: its width starts at zero and shifts the layout when it arrives. Give it .frame(width: …, height: …), .aspect(…), or .fillWidth() inside a sized container"
        }
        return "a picture without a size or a placeholder: it starts at zero and flashes or shifts the layout when it arrives. Give it .frame(width: …, height: …), .fillWidth().aspect(…), or a sized ZStack placeholder behind it"
    }
}

extension Codegen {
    mutating func warnAboutUnsizedPictures(_ root: Int32, state: [StateSlot]) {
        var found: [(node: Int32, message: String)] = []
        var pending: [(index: Int32, parentKind: NodeKind?, parentFixedBox: Bool, zstackBacked: Bool)] = [(root, nil, false, false)]
        while let current = pending.popLast() {
            let node = nodes[Int(current.index)]
            if isInvisiblePictureNode(node) { continue }
            if node.kind == .image {
                if !current.zstackBacked && !current.parentFixedBox {
                    let dims = pictureDimensions(of: node, parentKind: current.parentKind)
                    let sized = (dims.width && dims.height) || (dims.aspect && (dims.width || dims.height))
                    if !sized && isProvablyHostPicture(node, state: state) {
                        found.append((current.index, PictureSizeCheck.message(hasWidth: dims.width, hasHeight: dims.height)))
                    }
                }
                continue
            }
            guard !node.children.isEmpty else { continue }
            if node.kind.isTransparent {
                for child in node.children.reversed() {
                    pending.append((child, current.parentKind, current.parentFixedBox, current.zstackBacked))
                }
                continue
            }
            let dims = pictureDimensions(of: node, parentKind: current.parentKind)
            let nodeFixed = (dims.width && dims.height) || (dims.aspect && (dims.width || dims.height))
            if node.kind == .zstack {
                let backed = nodeFixed || zstackHasSizedPlaceholder(node.children.array)
                for child in node.children.reversed() {
                    pending.append((child, .zstack, nodeFixed, backed))
                }
            } else {
                let singleFixed = nodeFixed && node.children.count == 1
                for child in node.children.reversed() {
                    pending.append((child, node.kind, singleFixed, false))
                }
            }
        }
        warnAtNodeSites(found)
    }

    private func isInvisiblePictureNode(_ node: Node) -> Bool {
        for prop in node.props {
            switch (prop.key, prop.value) {
            case let (.hidden, .constant(value)) where value.isTruthy: return true
            case let (.opacity, .constant(value)) where value.asFiniteDouble == 0: return true
            default: break
            }
        }
        return false
    }

    private func pictureDimensions(of node: Node, parentKind: NodeKind?) -> (width: Bool, height: Bool, aspect: Bool) {
        var width = false, height = false, aspect = false
        for prop in node.props {
            switch prop.key {
            case .width:
                if isPositiveOrDynamicDimension(prop.value) { width = true }
            case .height:
                if isPositiveOrDynamicDimension(prop.value) { height = true }
            case .maxWidth:
                if case let .constant(value) = prop.value, value == .string("infinity") { width = true }
            case .maxHeight:
                if case let .constant(value) = prop.value, value == .string("infinity") { height = true }
            case .aspect:
                if isPositiveOrDynamicDimension(prop.value) { aspect = true }
            case .grow:
                let grows: Bool
                if case let .constant(value) = prop.value {
                    grows = value.asFiniteDouble.map { $0 > 0 } ?? value.isTruthy
                } else {
                    grows = true
                }
                if grows {
                    if parentKind == .hstack { width = true }
                    else if parentKind == .vstack { height = true }
                }
            default: break
            }
        }
        return (width, height, aspect)
    }

    private func isPositiveOrDynamicDimension(_ value: PropValue) -> Bool {
        switch value {
        case let .constant(v):
            if v == .null { return false }
            if let number = v.asFiniteDouble { return number > 0 }
            if case let .string(text) = v { return !text.isEmpty }
            return false
        case .expr: return true
        default: return false
        }
    }

    private func zstackHasSizedPlaceholder(_ children: [Int32]) -> Bool {
        var stack = children
        while let index = stack.popLast() {
            let child = nodes[Int(index)]
            if isInvisiblePictureNode(child) { continue }
            if child.kind.isTransparent {
                stack.append(contentsOf: child.children)
                continue
            }
            if PictureSizeCheck.placeholderKinds.contains(child.kind) || child.kind == .image {
                let dims = pictureDimensions(of: child, parentKind: .zstack)
                if (dims.width && dims.height) || (dims.aspect && (dims.width || dims.height)) { return true }
            }
        }
        return false
    }

    private func isProvablyHostPicture(_ node: Node, state: [StateSlot]) -> Bool {
        var sourceProp: Prop?
        var hasHostContentMode = false
        var hasHostedCrossfade = false
        for prop in node.props {
            if prop.key == .holdsFirst { return false }
            if PictureSizeCheck.iconModifierKeys.contains(prop.key) { return false }
            switch prop.key {
            case .image: sourceProp = prop
            case .contentMode:
                if case let .constant(.string(mode)) = prop.value {
                    if mode.hasPrefix("slice") { return false }
                    if PictureSizeCheck.hostContentModes.contains(mode) {
                        hasHostContentMode = true
                    }
                }
            case .crossfade:
                if isHostedCrossfade(prop.value) { hasHostedCrossfade = true }
            default: break
            }
        }
        guard let sourceProp else { return false }
        if case let .constant(value) = sourceProp.value {
            guard case let .string(name) = value, !PictureSizeCheck.isBundledIconName(name) else { return false }
            if hasHostedCrossfade || hasHostContentMode { return true }
            return PictureSizeCheck.isHostName(name)
        }
        if hasHostedCrossfade || hasHostContentMode { return true }
        guard case let .expr(exprIndex) = sourceProp.value else { return false }
        return namesHostPicture(exprs[Int(exprIndex)].code, state: state)
    }

    private func isHostedCrossfade(_ value: PropValue) -> Bool {
        guard let choices = knownPart(value)?.choices, !choices.isEmpty else { return false }
        return choices.allSatisfy { choice in
            guard case let .record(fields) = choice, case .value(.bool(true))? = fields.last(where: { $0.0 == "hosted" })?.1 else { return false }
            return true
        }
    }

    private func namesHostPicture(_ code: [Instr], state: [StateSlot]) -> Bool {
        let isBundled = code.contains { if case let .push(.string(text)) = $0 { !text.isEmpty && PictureSizeCheck.isBundledIconName(text) } else { false } }
        return !isBundled && code.contains { instruction in
            switch instruction {
            case let .push(.string(text)): return PictureSizeCheck.isHostName(text)
            case let .slot(index):
                guard state.indices.contains(Int(index)), case let .string(text) = state[Int(index)].initial else { return false }
                return PictureSizeCheck.isHostName(text)
            default: return false
            }
        }
    }
}
