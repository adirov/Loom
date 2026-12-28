import CLoomBridge
import Foundation
import LoomCore

enum LoomLazyTextFindSupport {
    static let maxSupportedNodes = 2048

    static func place(_ runtime: LoomRuntime, width: CGFloat, with layout: LoomHostLayout) -> CGSize? {
        let measured = layout.measurePage(runtime, CGSize(width: width, height: .infinity))
        guard loom_find_measure(measured.width, measured.height) else { return nil }
        let size = CGSize(width: width, height: measured.height)
        guard layout.placePage(runtime, in: size) else { return nil }
        return size
    }

    static func supportsKind(_ kind: NodeKind, isPager: Bool, width: Double?, height: Double?) -> Bool {
        loom_find_supports(kind.rawValue, isPager, width ?? .nan, height ?? .nan)
    }

    static func supportsStyle(
        secretTextEmpty: Bool, counterEmpty: Bool, rollIsNull: Bool, hasNonShapeEffects: Bool,
        hasKeyframes: Bool, aboveNatives: Bool, belowNatives: Bool
    ) -> Bool {
        loom_find_style(secretTextEmpty, counterEmpty, rollIsNull, hasNonShapeEffects, hasKeyframes, aboveNatives, belowNatives)
    }

    static func supports(_ root: Element, hasImage: (String) -> Bool, isHostText: (Value) -> Bool) -> Bool {
        var count = 0
        func visit(_ element: Element) -> Bool {
            count += 1
            let style = element.style, width = style.width.map { Double($0) }, height = style.height.map { Double($0) }
            let plain = supportsStyle(secretTextEmpty: style.secretText.isEmpty, counterEmpty: style.counter.isEmpty, rollIsNull: style.roll == .null,
                                      hasNonShapeEffects: style.hasNonShapeEffects, hasKeyframes: style.keyframes != nil, aboveNatives: style.aboveNatives, belowNatives: style.belowNatives)
            let node = loom_find_node(count, element.kind.rawValue, style.pager, width ?? .nan, height ?? .nan, plain, !style.spans.isNull)
            guard node != 0 else { return false }
            if node == 2 {
                let images = LoomSpans.parse(style.spans).runs.allSatisfy { $0.image.map(hasImage) ?? true }
                guard loom_find_runs(images, isHostText(style.spans)) else { return false }
            }
            return element.children.allSatisfy(visit)
        }
        return visit(root)
    }
}
