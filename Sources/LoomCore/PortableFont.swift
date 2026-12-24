#if !canImport(AppKit)
import Foundation

public struct LoomFontWeight: Hashable, Comparable, Sendable {
    public let rawValue: CGFloat

    public init(rawValue: CGFloat) { self.rawValue = rawValue }

    public static let ultraLight = LoomFontWeight(rawValue: -0.8)
    public static let thin = LoomFontWeight(rawValue: -0.6)
    public static let light = LoomFontWeight(rawValue: -0.4)
    public static let regular = LoomFontWeight(rawValue: 0)
    public static let medium = LoomFontWeight(rawValue: 0.23)
    public static let semibold = LoomFontWeight(rawValue: 0.3)
    public static let bold = LoomFontWeight(rawValue: 0.4)
    public static let heavy = LoomFontWeight(rawValue: 0.56)
    public static let black = LoomFontWeight(rawValue: 0.62)

    public static func < (lhs: Self, rhs: Self) -> Bool { lhs.rawValue < rhs.rawValue }
}

public struct LoomFontFace: Hashable, Sendable {
    public static let systemName = "system"

    public var name: String
    public var weight: LoomFontWeight
    public var isItalic = false
    public var isMonospaced = false
    public var hasFixedDigits = false
    public var design = ""
    public var features = ""
    public fileprivate(set) var hasColorGlyphs = false

    public init(name: String = LoomFontFace.systemName, weight: LoomFontWeight = .regular) {
        self.name = name
        self.weight = weight
    }
}

public struct LoomFontMetrics: Hashable, Sendable {
    public var ascender: CGFloat
    public var descender: CGFloat
    public var leading: CGFloat
    public var capHeight: CGFloat
    public var xHeight: CGFloat
    public var underlinePosition: CGFloat
    public var underlineThickness: CGFloat

    public init(ascender: CGFloat, descender: CGFloat, leading: CGFloat = 0, capHeight: CGFloat, xHeight: CGFloat, underlinePosition: CGFloat, underlineThickness: CGFloat) {
        self.ascender = ascender
        self.descender = descender
        self.leading = leading
        self.capHeight = capHeight
        self.xHeight = xHeight
        self.underlinePosition = underlinePosition
        self.underlineThickness = underlineThickness
    }

    public static func system(size: CGFloat) -> LoomFontMetrics {
        LoomFontMetrics(ascender: size * 0.967, descender: size * -0.211, capHeight: size * 0.705, xHeight: size * 0.526,
                        underlinePosition: size * -0.1, underlineThickness: size * 0.05)
    }
}

public protocol LoomFontSource: AnyObject {
    func metrics(of face: LoomFontFace, size: CGFloat) -> LoomFontMetrics?
    func register(_ file: URL)
}

public final class LoomFont: LoomAttributeValue {
    public let face: LoomFontFace
    public let pointSize: CGFloat
    public let metrics: LoomFontMetrics

    private static let lock = NSLock()
    private static var installed: LoomFontSource?

    public static var source: LoomFontSource? {
        get { lock.withLock { installed } }
        set { lock.withLock { installed = newValue } }
    }

    public init(face: LoomFontFace, size: CGFloat, metrics: LoomFontMetrics? = nil) {
        self.face = face
        pointSize = size
        self.metrics = metrics ?? Self.source?.metrics(of: face, size: size) ?? .system(size: size)
        super.init()
    }

    public convenience init(name: String, size: CGFloat, ascender: CGFloat, descender: CGFloat, leading: CGFloat = 0, capHeight: CGFloat) {
        self.init(name: name, size: size, ascender: ascender, descender: descender, leading: leading, capHeight: capHeight, isMonospaced: false)
    }

    public convenience init(name: String, size: CGFloat, ascender: CGFloat, descender: CGFloat, leading: CGFloat = 0, capHeight: CGFloat, isMonospaced: Bool) {
        var face = LoomFontFace(name: name)
        face.isMonospaced = isMonospaced
        var metrics = LoomFontMetrics.system(size: size)
        metrics.ascender = ascender
        metrics.descender = descender
        metrics.leading = leading
        metrics.capHeight = capHeight
        self.init(face: face, size: size, metrics: metrics)
    }

    public override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? LoomFont else { return false }
        return face == other.face && pointSize == other.pointSize && metrics == other.metrics
    }

    public override var hash: Int {
        var hasher = Hasher()
        hasher.combine(face)
        hasher.combine(pointSize)
        return hasher.finalize()
    }
}

public extension LoomFont {
    static var systemFontSize: CGFloat { 13 }

    static func systemFont(ofSize size: CGFloat, weight: LoomFontWeight = .regular) -> LoomFont {
        LoomFont(face: LoomFontFace(weight: weight), size: size)
    }

    static func boldSystemFont(ofSize size: CGFloat) -> LoomFont { systemFont(ofSize: size, weight: .bold) }

    static func monospacedDigitSystemFont(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont {
        var face = LoomFontFace(weight: weight)
        face.hasFixedDigits = true
        return LoomFont(face: face, size: size)
    }

    static func monospacedSystemFont(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont {
        var face = LoomFontFace(weight: weight)
        face.isMonospaced = true
        face.design = "monospaced"
        return LoomFont(face: face, size: size)
    }

    static func fixedPitch(ofSize size: CGFloat) -> LoomFont? { monospacedSystemFont(ofSize: size, weight: .regular) }

    static func loomMonospaced(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont { monospacedSystemFont(ofSize: size, weight: weight) }

    static func named(_ name: String, size: CGFloat) -> LoomFont? {
        let face = LoomFontFace(name: name)
        return source?.metrics(of: face, size: size).map { LoomFont(face: face, size: size, metrics: $0) }
    }

    static func register(_ file: URL) { source?.register(file) }
    static func attribute(_ value: Any?) -> LoomFont? { value as? LoomFont }

    var fontName: String { face.name }
    var familyName: String? { face.name }
    var weight: LoomFontWeight { face.weight }
    var isBold: Bool { face.weight >= .semibold }
    var isItalic: Bool { face.isItalic }
    var isMonospaced: Bool { face.isMonospaced }
    var hasColorGlyphs: Bool { face.hasColorGlyphs }
    var ascender: CGFloat { metrics.ascender }
    var descender: CGFloat { metrics.descender }
    var leading: CGFloat { metrics.leading }
    var capHeight: CGFloat { metrics.capHeight }
    var xHeight: CGFloat { metrics.xHeight }
    var underlinePosition: CGFloat { metrics.underlinePosition }
    var underlineThickness: CGFloat { metrics.underlineThickness }
    var lineAscent: CGFloat { ascender }
    var lineDescent: CGFloat { -descender }

    internal static var hasNativeBaselineReference: Bool { false }
    internal var baselineLineHeight: CGFloat { floor(ascender - descender) }
    internal var baselineCapHeight: CGFloat { capHeight }
    internal var baselineReferenceFont: LoomFont? { nil }

    func italicized() -> LoomFont { changed { $0.isItalic = true } }

    func designed(_ design: String, size: CGFloat) -> LoomFont {
        changed(size: size) {
            $0.design = design
            $0.isMonospaced = design == "monospaced"
        }
    }

    func featured(_ features: String, size: CGFloat) -> LoomFont {
        changed(size: size) { $0.features = $0.features.isEmpty ? features : $0.features + "," + features }
    }

    func resized(_ size: CGFloat) -> LoomFont { changed(size: size) { _ in } }

    func loomRounded(size: CGFloat) -> LoomFont? { designed("rounded", size: size) }

    private func changed(size: CGFloat? = nil, _ change: (inout LoomFontFace) -> Void) -> LoomFont {
        var face = face
        change(&face)
        return LoomFont(face: face, size: size ?? pointSize)
    }
}

package extension LoomFont {
    var coloringGlyphs: LoomFont {
        var face = face
        face.hasColorGlyphs = true
        return LoomFont(face: face, size: pointSize, metrics: metrics)
    }

    var hasItalicDescriptor: Bool { face.isItalic }
}
#endif
