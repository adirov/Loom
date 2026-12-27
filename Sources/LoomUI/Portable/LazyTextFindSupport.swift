import CLoomBridge
import Foundation
import LoomCore

enum LoomLazyTextFindSupport {
    static let maxSupportedNodes = 2048
    private static let maxRowHeight: CGFloat = 32_768

    static func place(_ root: Element, width: CGFloat, with layout: LayoutEngine) -> CGSize? {
        let measured = layout.size(root, CGSize(width: width, height: .infinity))
        guard loomRustControls ? loom_find_measure(measured.width, measured.height) : (measured.width.isFinite && measured.height.isFinite && measured.height > 0 && measured.height <= maxRowHeight) else { return nil }
        let size = CGSize(width: width, height: measured.height)
        layout.place(root, CGRect(origin: .zero, size: size))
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
            guard count <= maxSupportedNodes else { return false }
            let style = element.style
            guard supportsKind(element.kind, isPager: style.pager, width: style.width.map { Double($0) }, height: style.height.map { Double($0) }),
                  supportsStyle(secretTextEmpty: style.secretText.isEmpty, counterEmpty: style.counter.isEmpty, rollIsNull: style.roll == .null,
                                hasNonShapeEffects: style.hasNonShapeEffects, hasKeyframes: style.keyframes != nil,
                                aboveNatives: style.aboveNatives, belowNatives: style.belowNatives) else { return false }
            if element.kind == .text, !style.spans.isNull {
                guard LoomSpans.parse(style.spans).runs.allSatisfy({ $0.image.map(hasImage) ?? true }), !isHostText(style.spans) else { return false }
            }
            return element.children.allSatisfy(visit)
        }
        return visit(root)
    }
}
