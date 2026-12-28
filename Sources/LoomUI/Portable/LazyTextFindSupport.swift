import CLoomBridge
import Foundation
import LoomCore

enum LoomLazyTextFindSupport {
    static let maxSupportedNodes = 2048
    private static let maxRowHeight: CGFloat = 32_768

    static func place(_ runtime: LoomRuntime, width: CGFloat, with layout: LoomHostLayout) -> CGSize? {
        let measured = layout.measurePage(runtime, CGSize(width: width, height: .infinity))
        guard loomRustControls ? loom_find_measure(measured.width, measured.height) : (measured.width.isFinite && measured.height.isFinite && measured.height > 0 && measured.height <= maxRowHeight) else { return nil }
        let size = CGSize(width: width, height: measured.height)
        #if LOOM_NO_SWIFT_ENGINE
        guard layout.placePage(runtime, in: size) else { return nil }
        #else
        layout.place(runtime.root, CGRect(origin: .zero, size: size))
        #endif
        return size
    }

    static func supportsKind(_ kind: NodeKind, isPager: Bool, width: Double?, height: Double?) -> Bool {
        if loomRustControls { return loom_find_supports(kind.rawValue, isPager, width ?? .nan, height ?? .nan) }
        switch kind {
        case .list, .hlist:
            return true
        case .hscroll:
            return !isPager
        case .group, .bind, .conditional, .forEach, .vstack, .hstack, .zstack, .spacer, .rect, .circle, .divider, .text, .button, .svg, .slider, .radialProgress:
            return true
        case .image, .media:
            guard let width, let height else { return false }
            return width.isFinite && height.isFinite
        default:
            return false
        }
    }

    static func supportsStyle(
        secretTextEmpty: Bool, counterEmpty: Bool, rollIsNull: Bool, hasNonShapeEffects: Bool,
        hasKeyframes: Bool, aboveNatives: Bool, belowNatives: Bool
    ) -> Bool {
        if loomRustControls { return loom_find_style(secretTextEmpty, counterEmpty, rollIsNull, hasNonShapeEffects, hasKeyframes, aboveNatives, belowNatives) }
        return secretTextEmpty && counterEmpty && rollIsNull && !hasNonShapeEffects && !hasKeyframes && !aboveNatives && !belowNatives
    }

    static func supports(_ root: Element, hasImage: (String) -> Bool, isHostText: (Value) -> Bool) -> Bool {
        var count = 0
        func visit(_ element: Element) -> Bool {
            count += 1
            let style = element.style, width = style.width.map { Double($0) }, height = style.height.map { Double($0) }
            let plain = supportsStyle(secretTextEmpty: style.secretText.isEmpty, counterEmpty: style.counter.isEmpty, rollIsNull: style.roll == .null,
                                      hasNonShapeEffects: style.hasNonShapeEffects, hasKeyframes: style.keyframes != nil, aboveNatives: style.aboveNatives, belowNatives: style.belowNatives)
            let node = loomRustControls ? loom_find_node(count, element.kind.rawValue, style.pager, width ?? .nan, height ?? .nan, plain, !style.spans.isNull) : nil
            guard node.map({ $0 != 0 }) ?? (count <= maxSupportedNodes && supportsKind(element.kind, isPager: style.pager, width: width, height: height) && plain) else { return false }
            if node.map({ $0 == 2 }) ?? (element.kind == .text && !style.spans.isNull) {
                let images = LoomSpans.parse(style.spans).runs.allSatisfy { $0.image.map(hasImage) ?? true }
                guard loomRustControls ? loom_find_runs(images, isHostText(style.spans)) : (images && !isHostText(style.spans)) else { return false }
            }
            return element.children.allSatisfy(visit)
        }
        return visit(root)
    }
}
