#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

public enum LoomLabelAlignment: Int {
    case left, right, center, justified, natural

    var text: LoomTextAlignment {
        switch self {
        case .left, .justified: return .leading
        case .right: return .trailing
        case .center: return .center
        case .natural: return .natural
        }
    }
}

public enum LoomLabelLineBreak: Int {
    case byWordWrapping, byCharWrapping, byClipping, byTruncatingHead, byTruncatingTail, byTruncatingMiddle
}

public struct LoomLabelAttachment {}

extension LoomCoreTextBackend {
    static let alignmentKey = NSAttributedString.Key("LoomAlignment")
    static let hostLayoutVouchedKeys: Set<String> = []
    #if canImport(CoreText)
    static let colorKey = NSAttributedString.Key("CTForegroundColor")
    #else
    static let colorKey = NSAttributedString.Key.foregroundColor
    #endif
    static var storedColorKey: NSAttributedString.Key { colorKey }

    static func storedColor(_ value: Any?) -> LoomColor? { LoomColor.attribute(value) }

    public static func line(_ text: String, font: LoomFont? = nil, ink: LoomColor? = nil, kern: CGFloat? = nil, fromContext: Bool = false) -> LoomShapedLine {
        Label(text, font: font ?? .systemFont(ofSize: 12), color: fromContext ? nil : ink, kern: kern).line
    }

    static func label(from source: LoomSpanStorage) -> Label { Label(input: source) }
}

extension LoomCoreTextBackend.Label {
    public var size: CGSize { stacked(width: .greatestFiniteMagnitude)?.size ?? .zero }
    public var typesetter: LoomTypesetter.Breaker { breaker }
}

extension LoomCoreTextBackend.Label.Span {
    func applyPlatformFields(into fields: inout [NSAttributedString.Key: Any], fallback: LoomColor?, usesDefault: Bool) {
        fields[LoomCoreTextBackend.colorKey] = inkFromContext ? nil : color ?? fallback ?? (usesDefault ? .black : nil)
        fields[LoomCoreTextBackend.alignmentKey] = alignment?.rawValue
        fields[.backgroundColor] = background
        fields[.link] = (linkValue ?? link).map(LoomAttributeValue.stored)
    }
}
#endif
