import Foundation
import LoomGeometry

public enum ColorRef: Hashable {
    case token(String)
    case rgba(UInt32)
    indirect case themed(ColorRef, ColorRef)
    indirect case alpha(ColorRef, Double)
    indirect case shade(ColorRef, Double)
    indirect case mix(ColorRef, ColorRef, Double)
    indirect case mixColors(ColorRef, ColorRef, Double)
    indirect case mixHSB(ColorRef, ColorRef, Double)
    indirect case fixed(ColorRef, Double)

    public static let maxLength = 64
    public static let maxMixedLength = 160
    public static let shadeAmount = 0.15

    public init?(_ v: Value) {
        guard case let .string(s) = v else { return nil }
        self.init(string: s)
    }

    static func fits(_ s: String) -> Bool {
        s.utf8.count <= maxLength || (s.utf8.count <= maxMixedLength && (s.hasPrefix("mix") || s.contains("|mix")))
    }

    public static func hexRGBA(_ text: String) -> UInt32? {
        let count = text.utf8.count
        guard count == 7 || count == 9 else { return nil }
        return packedHex(text)
    }

    private static func packedHex(_ text: String) -> UInt32? {
        let count = text.utf8.count
        guard count == 9 || count == 7 || count == 4 else { return nil }
        var bytes = text.utf8.makeIterator()
        guard bytes.next() == UInt8(ascii: "#") else { return nil }
        var packed: UInt32 = 0
        while let byte = bytes.next() {
            let digit: UInt8
            switch byte {
            case UInt8(ascii: "0")...UInt8(ascii: "9"): digit = byte - UInt8(ascii: "0")
            case UInt8(ascii: "A")...UInt8(ascii: "F"): digit = byte - UInt8(ascii: "A") + 10
            case UInt8(ascii: "a")...UInt8(ascii: "f"): digit = byte - UInt8(ascii: "a") + 10
            default: return nil
            }
            packed = packed << 4 | UInt32(digit)
        }
        return count == 9 ? packed : opaque(packed, digits: count - 1)
    }

    private static func opaque(_ hex: UInt32, digits: Int) -> UInt32 {
        guard digits == 3 else { return hex << 8 | 0xff }
        let red = (hex >> 8) & 0xf, green = (hex >> 4) & 0xf, blue = hex & 0xf
        return (red * 17) << 24 | (green * 17) << 16 | (blue * 17) << 8 | 0xff
    }

    private static func isClear(_ text: String) -> Bool {
        text.utf8.count <= 5 && (text == "clear" || text == "none")
    }

    private static func number(_ text: Substring) -> Double? {
        var digits: UInt64 = 0, scale: UInt64 = 1, count = 0, dotted = false
        for byte in text.utf8 {
            switch byte {
            case UInt8(ascii: "0")...UInt8(ascii: "9"):
                digits = digits &* 10 &+ UInt64(byte - UInt8(ascii: "0"))
                if dotted { scale = scale &* 10 }
                count += 1
            case UInt8(ascii: ".") where count > 0 && !dotted: dotted = true
            default: return Double(text)
            }
        }
        guard count > 0, count <= 15, dotted == (scale > 1) else { return Double(text) }
        return Double(digits) / Double(scale)
    }

    private struct Marks: OptionSet {
        let rawValue: UInt8

        static let bar = Marks(rawValue: 1 << 0)
        static let bracket = Marks(rawValue: 1 << 1)
        static let plus = Marks(rawValue: 1 << 2)
        static let at = Marks(rawValue: 1 << 3)
        static let equals = Marks(rawValue: 1 << 4)
        static let star = Marks(rawValue: 1 << 5)
        static let hash = Marks(rawValue: 1 << 6)

        init(rawValue: UInt8) { self.rawValue = rawValue }

        init(of text: String) {
            var found: Marks = []
            for byte in text.utf8 {
                switch byte {
                case UInt8(ascii: "|"): found.insert(.bar)
                case UInt8(ascii: "("): found.insert(.bracket)
                case UInt8(ascii: "+"): found.insert(.plus)
                case UInt8(ascii: "@"): found.insert(.at)
                case UInt8(ascii: "="): found.insert(.equals)
                case UInt8(ascii: "*"): found.insert(.star)
                case UInt8(ascii: "#"): found.insert(.hash)
                default: break
                }
            }
            self = found
        }
    }

    public init?(string s: String) {
        if let packed = ColorRef.packedHex(s) {
            self = .rgba(packed)
            return
        }
        guard !s.isEmpty, !ColorRef.isClear(s), ColorRef.fits(s) else { return nil }
        let marks = Marks(of: s)
        if marks.isEmpty {
            self = .token(s)
            return
        }
        if marks.contains(.bar), let bar = s.utf8.firstIndex(of: UInt8(ascii: "|")) {
            let rest = s[s.utf8.index(after: bar)...]
            guard !rest.utf8.contains(UInt8(ascii: "|")), let light = ColorRef(side: s[..<bar], marks), let dark = ColorRef(side: rest, marks) else { return nil }
            self = .themed(light, dark)
            return
        }
        guard let side = ColorRef(side: Substring(s), marks) else { return nil }
        self = side
    }

    private init?(side: Substring, _ marks: Marks) {
        let hsb = marks.contains(.bracket) && side.hasPrefix("mixhsb(")
        if hsb || marks.contains(.bracket) && side.hasPrefix("mix(") {
            var arguments = side.dropFirst(hsb ? 7 : 4)
            func nextColor() -> ColorRef? {
                var depth = 0
                for index in arguments.utf8.indices {
                    switch arguments.utf8[index] {
                    case UInt8(ascii: "("): depth += 1
                    case UInt8(ascii: ")"):
                        guard depth > 0 else { return nil }
                        depth -= 1
                    case UInt8(ascii: ",") where depth == 0:
                        let part = arguments[..<index]
                        arguments = arguments[arguments.utf8.index(after: index)...]
                        return ColorRef(side: part, marks)
                    default: break
                    }
                }
                return nil
            }
            guard let from = nextColor(), let to = nextColor(), let close = arguments.utf8.firstIndex(of: UInt8(ascii: ")")),
                  let fraction = ColorRef.number(arguments[..<close]), fraction.isFinite else { return nil }
            let rest = arguments[arguments.utf8.index(after: close)...]
            let clamped = Swift.max(0, Swift.min(1, fraction))
            let mixed = hsb ? ColorRef.mixHSB(from, to, clamped) : ColorRef.mixColors(from, to, clamped)
            if rest.isEmpty {
                self = mixed
                return
            }
            guard rest.hasPrefix("@"), let made = ColorRef.faded(mixed, rest.dropFirst(), marks) else { return nil }
            self = made
            return
        }
        if marks.contains(.plus), let plus = side.utf8.firstIndex(of: UInt8(ascii: "+")) {
            let rest = side[side.utf8.index(after: plus)...]
            guard !rest.utf8.contains(UInt8(ascii: "+")), let tilde = rest.utf8.lastIndex(of: UInt8(ascii: "~")),
                  let a = ColorRef(operand: side[..<plus], marks), let b = ColorRef(operand: rest[..<tilde], marks),
                  !a.isMix, !b.isMix,
                  let t = ColorRef.number(rest[rest.utf8.index(after: tilde)...]), t.isFinite,
                  let mixed = ColorRef.mixed(a, b, t) else { return nil }
            self = mixed
            return
        }
        guard let operand = ColorRef(operand: side, marks) else { return nil }
        self = operand
    }

    private init?(operand: Substring, _ marks: Marks) {
        if marks.contains(.at), let at = operand.utf8.firstIndex(of: UInt8(ascii: "@")) {
            guard let base = ColorRef(shaded: operand[..<at], marks), let made = ColorRef.faded(base, operand[operand.utf8.index(after: at)...], marks) else { return nil }
            self = made
            return
        }
        guard let base = ColorRef(shaded: operand, marks) else { return nil }
        self = base
    }

    private init?(shaded: Substring, _ marks: Marks) {
        guard marks.contains(.star), let star = shaded.utf8.firstIndex(of: UInt8(ascii: "*")) else {
            guard let base = ColorRef(base: shaded, marks) else { return nil }
            self = base
            return
        }
        guard let base = ColorRef(base: shaded[..<star], marks), let k = ColorRef.number(shaded[shaded.utf8.index(after: star)...]),
              let made = ColorRef.shaded(base, k) else { return nil }
        self = made
    }

    var isMix: Bool {
        switch self {
        case .mix, .mixColors, .mixHSB: return true
        case let .alpha(base, _), let .fixed(base, _), let .shade(base, _): return base.isMix
        case let .themed(l, d): return l.isMix || d.isMix
        case .rgba, .token: return false
        }
    }

    public static func operand(_ v: Value) -> ColorRef? {
        guard case let .string(s) = v else { return nil }
        return ColorRef(string: s) ?? (isClear(s) ? .rgba(0) : nil)
    }

    public static func shaded(_ c: ColorRef, _ factor: Double) -> ColorRef? {
        guard factor.isFinite else { return nil }
        let k = Swift.max(0, Swift.min(4, factor))
        if k == 1 { return c }
        switch c {
        case let .rgba(v): return .rgba(packed(scaledBrightness(components(v), k)))
        case .token: return .shade(c, k)
        case let .shade(base, existing): return shaded(base, existing * k)
        case let .alpha(base, o): return shaded(base, k).map { withOpacity($0, o) }
        case let .fixed(base, o): return shaded(base, k).flatMap { withAlpha($0, o) }
        case let .themed(l, d):
            guard let light = shaded(l, k), let dark = shaded(d, k) else { return nil }
            return .themed(light, dark)
        case let .mix(a, b, t):
            guard let a = shaded(a, k), let b = shaded(b, k) else { return nil }
            return mixed(a, b, t)
        case let .mixColors(a, b, t):
            guard let a = shaded(a, k), let b = shaded(b, k) else { return nil }
            return .mixColors(a, b, t)
        case let .mixHSB(a, b, t):
            guard let a = shaded(a, k), let b = shaded(b, k) else { return nil }
            return .mixHSB(a, b, t)
        }
    }

    public static func mixed(_ a: ColorRef, _ b: ColorRef, _ amount: Double) -> ColorRef? {
        guard amount.isFinite else { return nil }
        let t = Swift.max(0, Swift.min(1, amount))
        switch (a, b) {
        case let (.themed(al, ad), .themed(bl, bd)):
            guard let light = mixed(al, bl, t), let dark = mixed(ad, bd, t) else { return nil }
            return .themed(light, dark)
        case let (.themed(al, ad), _):
            guard let light = mixed(al, b, t), let dark = mixed(ad, b, t) else { return nil }
            return .themed(light, dark)
        case let (_, .themed(bl, bd)):
            guard let light = mixed(a, bl, t), let dark = mixed(a, bd, t) else { return nil }
            return .themed(light, dark)
        default: break
        }
        if t == 0 { return a }
        if t == 1 { return b }
        if case let .rgba(x) = a, case let .rgba(y) = b { return .rgba(packed(mixedComponents(components(x), components(y), t))) }
        guard !a.isMix, !b.isMix else { return nil }
        return .mix(a, b, t)
    }

    public static func mixedComponents(_ a: SIMD4<Double>, _ b: SIMD4<Double>, _ t: Double) -> SIMD4<Double> {
        let alpha = a.w + (b.w - a.w) * t
        guard alpha > 0 else { return .zero }
        let from = a * a.w
        var mixed = (from + (b * b.w - from) * t) / alpha
        mixed.w = alpha
        return mixed
    }

    public static func scaledBrightness(_ c: SIMD4<Double>, _ k: Double) -> SIMD4<Double> {
        let value = Swift.max(c.x, c.y, c.z)
        guard value > 0 else { return c }
        var scaled = c * (Swift.min(1, value * k) / value)
        scaled.w = c.w
        return scaled
    }

    public static func components(_ v: UInt32) -> SIMD4<Double> {
        SIMD4(Double(v >> 24), Double(v >> 16 & 0xff), Double(v >> 8 & 0xff), Double(v & 0xff)) / 255
    }

    public static func packed(_ c: SIMD4<Double>) -> UInt32 {
        func byte(_ v: Double) -> UInt32 { UInt32((Swift.max(0, Swift.min(1, v)) * 255).rounded()) }
        return byte(c.x) << 24 | byte(c.y) << 16 | byte(c.z) << 8 | byte(c.w)
    }

    private init?(base: Substring, _ marks: Marks) {
        guard !base.isEmpty else { return nil }
        if marks.contains(.hash), base.hasPrefix("#") {
            let hex = base.dropFirst()
            guard let value = UInt32(hex, radix: 16) else { return nil }
            switch hex.count {
            case 3, 6: self = .rgba(ColorRef.opaque(value, digits: hex.count))
            case 8: self = .rgba(value)
            default: return nil
            }
        } else {
            self = .token(String(base))
        }
    }

    private static func faded(_ base: ColorRef, _ text: Substring, _ marks: Marks) -> ColorRef? {
        if marks.contains(.equals), text.hasPrefix("=") { return number(text.dropFirst()).flatMap { withAlpha(base, $0) } }
        guard let o = number(text), o.isFinite else { return nil }
        return withOpacity(base, o)
    }

    public static func withAlpha(_ c: ColorRef, _ alpha: Double) -> ColorRef? {
        guard alpha.isFinite else { return nil }
        let a = Swift.max(0, Swift.min(1, alpha))
        switch c {
        case let .rgba(v):
            let byte = a * 255
            return byte == byte.rounded() ? .rgba(v & 0xffffff00 | UInt32(byte)) : .fixed(c, a)
        case let .alpha(base, _), let .fixed(base, _): return withAlpha(base, a)
        case let .themed(l, d):
            guard let light = withAlpha(l, a), let dark = withAlpha(d, a) else { return nil }
            return .themed(light, dark)
        case .token, .shade, .mixColors, .mixHSB: return .fixed(c, a)
        case .mix: return nil
        }
    }

    public static func withOpacity(_ c: ColorRef, _ opacity: Double) -> ColorRef {
        let o = opacity.isFinite ? Swift.max(0, Swift.min(1, opacity)) : 1
        switch c {
        case let .rgba(v):
            let a = (Double(v & 0xff) * o).rounded()
            return .rgba(v & 0xffffff00 | UInt32(a))
        case let .alpha(base, existing): return o == 1 ? c : .alpha(base, existing * o)
        case let .fixed(base, existing): return o == 1 ? c : .fixed(base, existing * o)
        case let .themed(l, d): return .themed(withOpacity(l, o), withOpacity(d, o))
        case .token, .shade, .mixColors, .mixHSB: return o == 1 ? c : .alpha(c, o)
        case let .mix(a, b, t): return .mix(withOpacity(a, o), withOpacity(b, o), t)
        }
    }

    public static func mixedGenericRGB(_ from: ColorRef, _ to: ColorRef, _ fraction: Double, hsb: Bool = false) -> ColorRef {
        let f = fraction.isFinite ? Swift.max(0, Swift.min(1, fraction)) : 0
        switch (from, to) {
        case let (.themed(light, dark), _):
            let other = to
            if case let .themed(otherLight, otherDark) = other { return .themed(mixedGenericRGB(light, otherLight, f, hsb: hsb), mixedGenericRGB(dark, otherDark, f, hsb: hsb)) }
            return .themed(mixedGenericRGB(light, other, f, hsb: hsb), mixedGenericRGB(dark, other, f, hsb: hsb))
        case let (_, .themed(light, dark)): return .themed(mixedGenericRGB(from, light, f, hsb: hsb), mixedGenericRGB(from, dark, f, hsb: hsb))
        default: return f == 0 ? from : (f == 1 ? to : (hsb ? .mixHSB(from, to, f) : .mixColors(from, to, f)))
        }
    }

    public var string: String {
        switch self {
        case let .token(t): return t
        case let .rgba(v): return ColorRef.hex(v)
        case let .themed(l, d): return l.string + "|" + d.string
        case let .alpha(base, o): return base.string + "@" + ColorRef.format(o)
        case let .fixed(base, o): return base.string + "@=" + ColorRef.format(o)
        case let .shade(base, k): return base.string + "*" + ColorRef.format(k)
        case let .mix(a, b, t): return a.string + "+" + b.string + "~" + ColorRef.format(t)
        case let .mixColors(from, to, f): return "mix(" + from.string + "," + to.string + "," + ColorRef.format(f) + ")"
        case let .mixHSB(from, to, f): return "mixhsb(" + from.string + "," + to.string + "," + ColorRef.format(f) + ")"
        }
    }

    static func hex(_ v: UInt32) -> String {
        let digits = String(v, radix: 16)
        return "#" + String(repeating: "0", count: 8 - digits.utf8.count) + digits
    }

    static func format(_ o: Double) -> String {
        let r = (o * 10000).rounded() / 10000
        return r == r.rounded() ? String(Int(r)) : String(r)
    }

    public static func hsl(_ h: Double, _ s: Double, _ l: Double, _ a: Double = 1) -> UInt32 {
        func clamp(_ x: Double) -> Double { x.isFinite ? Swift.max(0, Swift.min(1, x)) : 0 }
        let hue = h.isFinite ? (h.truncatingRemainder(dividingBy: 360) + 360).truncatingRemainder(dividingBy: 360) / 360 : 0
        let sat = clamp(s / 100), lig = clamp(l / 100)
        let q = lig < 0.5 ? lig * (1 + sat) : lig + sat - lig * sat
        let p = 2 * lig - q
        func channel(_ t0: Double) -> UInt32 {
            var t = t0
            if t < 0 { t += 1 }
            if t > 1 { t -= 1 }
            let v: Double
            if t < 1.0 / 6 { v = p + (q - p) * 6 * t } else if t < 0.5 { v = q } else if t < 2.0 / 3 { v = p + (q - p) * (2.0 / 3 - t) * 6 } else { v = p }
            return UInt32((clamp(v) * 255).rounded())
        }
        return channel(hue + 1.0 / 3) << 24 | channel(hue) << 16 | channel(hue - 1.0 / 3) << 8 | UInt32((clamp(a) * 255).rounded())
    }
}

public enum Align: UInt8 {
    case start, center, end, stretch

    init(_ v: Value, default d: Align) {
        self = Align.named(v.text) ?? d
    }

    package static func named(_ name: String) -> Align? {
        switch name {
        case "leading", "top", "start": return .start
        case "center", "middle": return .center
        case "trailing", "bottom", "end": return .end
        case "stretch", "fill": return .stretch
        default: return nil
        }
    }

    static func isBaseline(_ v: Value) -> Bool {
        guard case let .string(t) = v else { return false }
        return t == "firstBaseline" || t == "baseline" || t == "lastBaseline"
    }

    init(_ v: Value, axis: Int) {
        if case let .string(raw) = v, let known = Align.common(raw, axis: axis) {
            self = known
            return
        }
        let t = v.text.lowercased()
        if t.isEmpty { self = .start; return }
        if t == "center" || t == "middle" { self = .center; return }
        if t == "stretch" || t == "fill" { self = .stretch; return }
        if axis == 0 {
            self = t.contains("leading") || t.contains("start") || t.contains("left") ? .start : (t.contains("trailing") || t.contains("end") || t.contains("right") ? .end : .center)
        } else {
            self = t.contains("top") ? .start : (t.contains("bottom") ? .end : .center)
        }
    }

    private static func common(_ raw: String, axis: Int) -> Align? {
        switch raw {
        case "": return .start
        case "center", "middle": return .center
        case "stretch", "fill": return .stretch
        case "leading": return axis == 0 ? .start : .center
        case "trailing": return axis == 0 ? .end : .center
        case "top": return axis == 0 ? .center : .start
        case "bottom": return axis == 0 ? .center : .end
        case "topLeading": return .start
        case "topTrailing": return axis == 0 ? .end : .start
        case "bottomLeading": return axis == 0 ? .start : .end
        case "bottomTrailing": return .end
        default: return nil
        }
    }
}

public enum LoomFontFeatures {
    static let limit = 1024
    private static let lock = NSLock()
    private static var sets: [String] = [""]
    private static var index: [String: UInt16] = [:]

    public static func set(of v: Value) -> UInt16 {
        let tags: [String]
        switch v {
        case let .list(items): tags = items.compactMap { $0.asString }
        case let .string(text): tags = text.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
        default: tags = []
        }
        var valid: [String] = []
        for tag in tags where isTag(tag) && !valid.contains(tag) { valid.append(tag) }
        guard !valid.isEmpty else { return 0 }
        let joined = valid.joined(separator: ",")
        lock.lock()
        defer { lock.unlock() }
        if let known = index[joined] { return known }
        guard sets.count < limit else { return 0 }
        let set = UInt16(sets.count)
        sets.append(joined)
        index[joined] = set
        return set
    }

    public static func tags(of set: UInt16) -> String? {
        guard set != 0 else { return nil }
        lock.lock()
        defer { lock.unlock() }
        return Int(set) < sets.count ? sets[Int(set)] : nil
    }

    static func isTag(_ tag: String) -> Bool {
        tag.utf8.count == 4 && tag.utf8.allSatisfy { (0x30...0x39).contains($0) || (0x41...0x5a).contains($0) || (0x61...0x7a).contains($0) }
    }
}

public struct FontSpec: Hashable {
    public var style: String? = nil
    public var size: CGFloat? = nil
    public var familyIndex: UInt8 = 0
    public var featureSet: UInt16 = 0
    public var weight: String? = nil
    public var monospaced: Bool? = nil
    public var digits: Bool? = nil
    public var lineHeightBits: UInt16 = 0
    public var design: UInt8 = 0

    public var family: String? {
        get { LoomFontFamilies.name(of: familyIndex) }
        set { familyIndex = newValue.map { LoomFontFamilies.index(of: $0) } ?? 0 }
    }

    public init(style: String? = nil, size: CGFloat? = nil, weight: String? = nil, monospaced: Bool? = nil, digits: Bool? = nil, lineHeightBits: UInt16 = 0, design: UInt8 = 0, features: String? = nil) {
        self.style = style
        self.size = size
        self.weight = weight
        self.monospaced = monospaced
        self.digits = digits
        self.lineHeightBits = lineHeightBits
        self.design = design
        self.featureSet = features.map { LoomFontFeatures.set(of: .string($0)) } ?? 0
    }

    public func merged(with parent: FontSpec) -> FontSpec {
        var merged = FontSpec(style: style ?? parent.style, size: size ?? (style == nil ? parent.size : nil), weight: weight ?? (style == nil ? parent.weight : nil), monospaced: monospaced ?? parent.monospaced, digits: monospaced == nil ? digits ?? parent.digits : digits, lineHeightBits: lineHeightBits != 0 ? lineHeightBits : parent.lineHeightBits, design: design != 0 ? design : parent.design)
        merged.featureSet = featureSet != 0 ? featureSet : parent.featureSet
        merged.familyIndex = familyIndex != 0 || monospaced == true ? familyIndex : parent.familyIndex
        return merged
    }

    public var features: String? { LoomFontFeatures.tags(of: featureSet) }

    public static let designNames = ["default", "rounded", "serif", "monospaced", "app"]

    public static func designCode(_ v: Value) -> UInt8 {
        guard case let .string(name) = v else { return 0 }
        if name == "mono" { return 4 }
        return designNames.firstIndex(of: name).map { UInt8($0 + 1) } ?? 0
    }

    public var designName: String? {
        design > 1 && Int(design) <= FontSpec.designNames.count ? FontSpec.designNames[Int(design) - 1] : nil
    }

    public var lineHeightMultiple: CGFloat? {
        get { lineHeightBits != 0 && lineHeightBits & 0x8000 == 0 ? CGFloat(lineHeightBits) / 1000 : nil }
        set { lineHeightBits = newValue.map { UInt16(max(1, min(32767, ($0 * 1000).rounded()))) } ?? 0 }
    }

    public var lineHeightPoints: CGFloat? {
        get { lineHeightBits & 0x8000 != 0 ? CGFloat(lineHeightBits & 0x7fff) / 16 : nil }
        set { lineHeightBits = newValue.map { 0x8000 | UInt16(max(1, min(32767, ($0 * 16).rounded()))) } ?? 0 }
    }

    public func lineHeight(pointSize: CGFloat) -> CGFloat? {
        if let m = lineHeightMultiple { return pointSize * m }
        return lineHeightPoints
    }
}

public struct Insets: Hashable {
    public var top: CGFloat = 0, leading: CGFloat = 0, bottom: CGFloat = 0, trailing: CGFloat = 0
    public init(top: CGFloat = 0, leading: CGFloat = 0, bottom: CGFloat = 0, trailing: CGFloat = 0) {
        self.top = top
        self.leading = leading
        self.bottom = bottom
        self.trailing = trailing
    }
    public var horizontal: CGFloat { leading + trailing }
    public var vertical: CGFloat { top + bottom }
}

protocol StylePart: Hashable {
    static var defaults: Self { get }
}

final class StyleBox<Part: StylePart>: Hashable {
    var v: Part
    init(_ v: Part) { self.v = v }
    static func == (a: StyleBox, b: StyleBox) -> Bool { a === b || a.v == b.v }
    func hash(into h: inout Hasher) { h.combine(v) }
}

private func uniqueBox<Part: StylePart>(_ box: inout StyleBox<Part>?) -> StyleBox<Part> {
    if isKnownUniquelyReferenced(&box), let box { return box }
    let fresh = StyleBox(box?.v ?? Part.defaults)
    box = fresh
    return fresh
}

struct Rare: StylePart {
    var tint: ColorRef? = nil
    var borderColor: ColorRef? = nil
    var borderWidth: CGFloat = 0
    var shadow: CGFloat = 0
    var animation: Double = 0
    var offsetX: CGFloat = 0
    var offsetY: CGFloat = 0
    var scale: CGFloat = 1
    var scaleX: CGFloat = 1
    var scaleY: CGFloat = 1
    var rotation: CGFloat = 0
    var id: String = ""
    var pixelCenter: Bool = false
    var fractionalFrame: Bool = false
    var layoutDirection: UInt8 = 0
    var flipsForRightToLeft: Bool = false
    var roundCenter: Bool = false
    var roundCenterX: Bool = false
    var pixelShares: Bool = false
    var ceilShares: Bool = false
    var aboveNatives: Bool = false
    var aboveNativesInScroll: Bool = false
    var belowNatives: Bool = false
    var scrollIndicators: Bool = true
    var bendsBottom: Bool = false
    var yieldsToControls: Bool = false
    var declinesFocus: Bool = false
    var dragThreshold: CGFloat? = nil
    var longPressDelay: Double? = nil
    var onAppear: Int32? = nil
    var onDisappear: Int32? = nil
    var flightSource: String = ""
    var flightTarget: Value = .null
    var rowPin: Value = .null
    var scrollPath: Value = .null
    var onFlight: Int32? = nil
    var embedState: Value = .null
    var symbol: Value = .null
    var skipsTab: Bool = false
    var busy: Bool = false
    var hitThrough: Bool = false
    var roundHit: Bool = false
    var holdsFirst: Bool = false
    var linearGray: Bool = false
    var originalColors: Bool = false
    var greyTint: Bool = false
    var windowPointerPress: Bool = false
    var caretColor: ColorRef? = nil
    var morphRadius: Value = .null
    var alignsOverflow: Bool = false
    var stripWheel: Bool = false
    var stripPassesWheel: Bool = false
    var blocksPaging: Bool = false
    var swallowsScroll: Bool = false
    var controlled: Bool = false
    var hardEdges: Bool = false
    var hold: Bool = false
    var fx: StyleBox<RareFx>? = nil
    var text: StyleBox<RareText>? = nil
    var control: StyleBox<RareControl>? = nil
    var access: StyleBox<RareAccess>? = nil
    var motion: StyleBox<RareMotion>? = nil
    var interact: StyleBox<RareInteract>? = nil
    var layout: StyleBox<RareLayout>? = nil
    static let defaults = Rare()

    var hasPhysics: Bool {
        guard let f = fx else { return false }
        if case .null = f.v.body, case .null = f.v.physics, case .null = f.v.joint, case .null = f.v.panel3d, case .null = f.v.game { return false }
        return true
    }
}

struct RareFx: StylePart {
    var contentTransition: String = ""
    var gradient: Value = .null
    var shadowStyle: Value = .null
    var blur: CGFloat = 0
    var alphaMorphology: Value = .null
    var pointerTransform: Value = .null
    var rotation3D: Value = .null
    var mask: Value = .null
    var pathData: String = ""
    var particles: Value = .null
    var replicate: Value = .null
    var transform: Value = .null
    var anchor: Value = .null
    var blend: String = ""
    var sampling: String = ""
    var backdrop: Value = .null
    var stroke: Value = .null
    var dash: Value = .null
    var lineCap: String = ""
    var lineJoin: String = ""
    var fillRule: String = ""
    var speed: CGFloat = 1
    var timeOffset: CGFloat = 0
    var beginTime: CGFloat = 0
    var scrub: CGFloat? = nil
    var maskContent: Bool = false
    var preventsCapture: Bool = false
    var hidesBackface: Bool = false
    var cube: Value = .null
    var vector: LoomVector? = nil
    var rasterize: Value = .null
    var shader: Value = .null
    var physics: Value = .null
    var body: Value = .null
    var joint: Value = .null
    var scene3d: Value = .null
    var node3d: Value = .null
    var panel3d: Value = .null
    var game: Value = .null
    var sound: Value = .null
    var audio: Value = .null
    var snapshotSource: Value = .null
    static let defaults = RareFx()
}

struct RareText: StylePart {
    var placeholder: String = ""
    var markdown: String = ""
    var markdownInk: ColorRef? = nil
    var markdownLink: String = ""
    var markdownLinkInk: ColorRef? = nil
    var placeholderLines: Int = 1
    var strikethrough: Bool = false
    var underline: Bool = false
    var legacyStrike: Bool = false
    var selectable: Bool = false
    var selectWhole: Bool = false
    var justify: String = ""
    var secure: Bool = false
    var limit: Int = 0
    var secretField: String = ""
    var secretText: String = ""
    var secretFormat: String = ""
    var allow: String = ""
    var prefix: String = ""
    var suffix: String = ""
    var contentType: String = ""
    var compact: Bool = false
    var overlapping: Bool = false
    var fit: Bool = false
    var glassSize: String = ""
    var spans: Value = .null
    var contentMode: String = ""
    var crossfade: Double = 0
    var crossfadesHosted: Bool = false
    var counter: String = ""
    var counterCount: String? = nil
    var counterKerned: Bool = false
    var counterReversed: Bool = false
    var roll: Value = .null
    var alongPath: Value = .null
    var truncation: UInt8 = 0
    var firstLineIndent: CGFloat = 0
    var kerning: CGFloat = 0
    var glyphRange: Value = .null
    var smoothFonts: Bool = false
    var rich: Value = .null
    static let defaults = RareText()
}

struct RareControl: StylePart {
    var minValue: Double = 0
    var maxValue: Double = 1
    var columns: Int = 2
    var onChange: Int32? = nil
    var onDrag: Int32? = nil
    var onMove: Int32? = nil
    var steps: Value = .null
    var markers: Value = .null
    var progress: Double? = nil
    var progressUpdateID: Int? = nil
    var finishRingFadeOnUpdate: Bool = false
    var pager: Bool = false
    var elastic: LoomElastic? = nil
    var position: Double? = nil
    var lineWidth: CGFloat? = nil
    var twist: Bool = true
    var clockwise: Bool = true
    var vertical: Bool = false
    var cancelIcon: String = ""
    var iconOffset: CGPoint = .zero
    var inset: CGFloat = 0
    var cutout: Bool = false
    var badge: CGRect? = nil
    var animated: Bool = true
    var force: Bool = false
    var loading: Bool = false
    var step: Double? = nil
    var reveal: Value = .null
    var loadMore: Value = .null
    var scrollBinding: Int32? = nil
    var geometryBinding: Int32? = nil
    var menuPoint: Bool = false
    var tapPoint: Bool = false
    var hoverPoint: Bool = false
    var onReveal: Int32? = nil
    var checkmark: String = ""
    var offTint: ColorRef? = nil
    var disabledTint: ColorRef? = nil
    var blobs: Value = .null
    var gridMode: Bool = false
    var rowSpacing: CGFloat? = nil
    var minCellWidth: CGFloat = 0
    var cellHeight: CGFloat = 0
    var glassWave: Value = .null
    var glassGroup: CGFloat = -1
    var linear: Value = .null
    var playback: Value = .null
    var knob: CGFloat? = nil
    var origin: Double? = nil
    var chart: StyleBox<RareChart>?

    static let defaults = RareControl()
}

struct RareChart: StylePart {
    var chartType: String = "line"
    var series: Value = .null
    var axisX: Value = .null
    var chartRange: Value = .null
    var chartVisible: Value = .null
    var chartOptions: Value = .null
    var chartRangeBinding: Int32? = nil
    var chartVisibleBinding: Int32? = nil
    var onZoom: Int32? = nil
    var onZoomOut: Int32? = nil
    static let defaults = RareChart()
}

struct RareAccess: StylePart {
    var accessibilityLabel: String = ""
    var accessibilityRole: String = ""
    var accessibilityValue: Value = .null
    var accessibilityHelp: String = ""
    var accessibilitySelected: Bool? = nil
    var accessibilityAction: String = ""
    var accessibilityActions: [String] = []
    var onAccessibilityAction: Int32? = nil
    var onAccessibilityPress: Int32? = nil
    var onAccessibilityAdjust: Int32? = nil
    var accessibilityUnclippedFrame = false
    static let defaults = RareAccess()
}

struct RareMotion: StylePart {
    var colorCurve: LoomCurve? = nil
    var animationCurve: LoomCurve? = nil
    var animationAppear: String = ""
    var keyframes: LoomKeyframes? = nil
    var matchedGeometry: String = ""
    var transition: String = ""
    var zIndex: Double = 0
    static let defaults = RareMotion()
}

struct RareInteract: StylePart {
    var onMenu: Int32? = nil
    var onLink: Int32? = nil
    var pressColor: ColorRef? = nil
    var tapOnPress: Bool = false
    var moveDisabled: Bool = false
    var pressScale: CGFloat = 1
    var hoverColor: ColorRef? = nil
    var ripple: ColorRef? = nil
    var pressOpacity: CGFloat = 0.6
    var onLongPress: Int32? = nil
    var onSwipe: Int32? = nil
    var onHover: Int32? = nil
    var onRemove: Int32? = nil
    var onScrub: Int32? = nil
    var onPage: Int32? = nil
    var hoverImage: String = ""
    var pressImage: String = ""
    var hoverTint: ColorRef? = nil
    var pressTint: ColorRef? = nil
    var cursor: String = ""
    var tooltip: String = ""
    var onDrop: Int32? = nil
    var onDropHover: Int32? = nil
    var onFocus: Int32? = nil
    var dropKinds: UInt8 = DropKinds.all
    var onDoubleTap: Int32? = nil
    var onTextAction: Int32? = nil
    var onMagnify: Int32? = nil
    var onRotate: Int32? = nil
    var onPress: Int32? = nil
    var onScroll: Int32? = nil
    var onLook: Int32? = nil
    static let defaults = RareInteract()
}

struct RareLayout: StylePart {
    var aspect: CGFloat? = nil
    var priority: CGFloat = 0
    var minWidth: CGFloat? = nil
    var minHeight: CGFloat? = nil
    var margin: Insets? = nil
    var widthPercent: CGFloat? = nil
    var heightPercent: CGFloat? = nil
    var corners: Value = .null
    var borderSides: Value = .null
    var alignSelf: Value = .null
    var contentInsets: Value = .null
    var scrollerInsets: Value = .null
    static let defaults = RareLayout(aspect: nil)
}

@dynamicMemberLookup public struct Style: Hashable {
    var rare: StyleBox<Rare>? = nil

    private mutating func ownRare() -> StyleBox<Rare> { uniqueBox(&rare) }
    @inline(__always)
    private mutating func own<Part: StylePart>(_ part: WritableKeyPath<Rare, StyleBox<Part>?>) -> StyleBox<Part> {
        let rare = ownRare()
        var box: StyleBox<Part>?
        swap(&box, &rare.v[keyPath: part])
        let own = uniqueBox(&box)
        rare.v[keyPath: part] = own
        return own
    }
    private mutating func ownFx() -> StyleBox<RareFx> { own(\.fx) }
    private mutating func ownText() -> StyleBox<RareText> { own(\.text) }
    private mutating func ownControl() -> StyleBox<RareControl> { own(\.control) }
    private mutating func ownAccess() -> StyleBox<RareAccess> { own(\.access) }
    private mutating func ownMotion() -> StyleBox<RareMotion> { own(\.motion) }
    private mutating func ownInteract() -> StyleBox<RareInteract> { own(\.interact) }
    private mutating func ownLayout() -> StyleBox<RareLayout> { own(\.layout) }
    private mutating func ownChart() -> StyleBox<RareChart> {
        let control = ownControl()
        var chart: StyleBox<RareChart>?
        swap(&chart, &control.v.chart)
        let own = uniqueBox(&chart)
        control.v.chart = own
        return own
    }

    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<Rare, T>) -> T {
        @inline(__always) get { rare?.v[keyPath: part] ?? Rare.defaults[keyPath: part] }
        @inline(__always) set { if rare != nil || newValue != Rare.defaults[keyPath: part] { ownRare().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareFx, T>) -> T {
        @inline(__always) get { rare?.v.fx?.v[keyPath: part] ?? RareFx.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.fx != nil || newValue != RareFx.defaults[keyPath: part] { ownFx().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareText, T>) -> T {
        @inline(__always) get { rare?.v.text?.v[keyPath: part] ?? RareText.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.text != nil || newValue != RareText.defaults[keyPath: part] { ownText().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareControl, T>) -> T {
        @inline(__always) get { rare?.v.control?.v[keyPath: part] ?? RareControl.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.control != nil || newValue != RareControl.defaults[keyPath: part] { ownControl().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareAccess, T>) -> T {
        @inline(__always) get { rare?.v.access?.v[keyPath: part] ?? RareAccess.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.access != nil || newValue != RareAccess.defaults[keyPath: part] { ownAccess().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareMotion, T>) -> T {
        @inline(__always) get { rare?.v.motion?.v[keyPath: part] ?? RareMotion.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.motion != nil || newValue != RareMotion.defaults[keyPath: part] { ownMotion().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareInteract, T>) -> T {
        @inline(__always) get { rare?.v.interact?.v[keyPath: part] ?? RareInteract.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.interact != nil || newValue != RareInteract.defaults[keyPath: part] { ownInteract().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareLayout, T>) -> T {
        @inline(__always) get { rare?.v.layout?.v[keyPath: part] ?? RareLayout.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.layout != nil || newValue != RareLayout.defaults[keyPath: part] { ownLayout().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareChart, T>) -> T {
        @inline(__always) get { rare?.v.control?.v.chart?.v[keyPath: part] ?? RareChart.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.control?.v.chart != nil || newValue != RareChart.defaults[keyPath: part] { ownChart().v[keyPath: part] = newValue } }
    }

    package var isPlainLeaf: Bool {
        if hidden { return false }
        guard let b = rare else { return true }
        if let f = b.v.fx, f.v.mask != .null || hasNonShapeEffects { return false }
        if let c = b.v.control, c.v.glassGroup >= 0 || c.v.reveal != .null { return false }
        if let k = b.v.motion?.v.keyframes, !k.onlyMovesLayer { return false }
        if let i = b.v.interact, i.v.hoverColor != nil || i.v.pressColor != nil || i.v.ripple != nil || !i.v.hoverImage.isEmpty || !i.v.pressImage.isEmpty || i.v.hoverTint != nil || i.v.pressTint != nil { return false }
        return true
    }
    package var isDirectText: Bool {
        guard isPlainLeaf, rare?.v.layoutDirection != Style.rightToLeftDirection else { return false }
        guard let t = rare?.v.text else { return true }
        return t.v.counter.isEmpty && t.v.roll == .null && t.v.alongPath == .null && t.v.glyphRange == .null
    }
    package var hasCounter: Bool { !(rare?.v.text?.v.counter.isEmpty ?? true) }
    package var leafText: (spans: Value, strike: Bool, underline: Bool, legacyStrike: Bool, smooth: Bool, firstLineIndent: CGFloat, secretText: String, secretFormat: String, markdownLinkInk: ColorRef?, markdown: String, markdownInk: ColorRef?, markdownLink: String, truncation: UInt8, kerning: CGFloat)? {
        rare?.v.text.map { ($0.v.spans, $0.v.strikethrough, $0.v.underline, $0.v.legacyStrike, $0.v.smoothFonts, $0.v.firstLineIndent, $0.v.secretText, $0.v.secretFormat, $0.v.markdownLinkInk, $0.v.markdown, $0.v.markdownInk, $0.v.markdownLink, $0.v.truncation, $0.v.kerning) }
    }
    package var leafImage: (mode: String, symbol: Value, checkmark: String, linearGray: Bool, originalColors: Bool, greyTint: Bool) {
        guard let b = rare else { return ("", .null, "", false, false, false) }
        return (b.v.text?.v.contentMode ?? "", b.v.symbol, b.v.control?.v.checkmark ?? "", b.v.linearGray, b.v.originalColors, b.v.greyTint)
    }

    public var tint: ColorRef? { get { self[dynamicMember: \Rare.tint] } set { self[dynamicMember: \Rare.tint] = newValue } }
    public var markdown: String { get { self[dynamicMember: \RareText.markdown] } set { self[dynamicMember: \RareText.markdown] = newValue } }
    public var markdownInk: ColorRef? { get { self[dynamicMember: \RareText.markdownInk] } set { self[dynamicMember: \RareText.markdownInk] = newValue } }
    public var markdownLink: String { get { self[dynamicMember: \RareText.markdownLink] } set { self[dynamicMember: \RareText.markdownLink] = newValue } }
    public var truncation: UInt8 { get { self[dynamicMember: \RareText.truncation] } set { self[dynamicMember: \RareText.truncation] = newValue } }
    public var kerning: CGFloat { get { self[dynamicMember: \RareText.kerning] } set { self[dynamicMember: \RareText.kerning] = newValue } }
    public var linear: Value { get { self[dynamicMember: \RareControl.linear] } set { self[dynamicMember: \RareControl.linear] = newValue } }
    public var playback: Value { get { self[dynamicMember: \RareControl.playback] } set { self[dynamicMember: \RareControl.playback] = newValue } }

    public var pushesContent: Bool {
        guard let f = rare?.v.fx, !f.v.contentTransition.isEmpty else { return false }
        return f.v.contentTransition.hasPrefix("push")
    }

    public var drawsInFrame: Bool {
        guard let b = rare else { return true }
        if b.v.offsetX != 0 || b.v.offsetY != 0 || b.v.scale != 1 || b.v.scaleX != 1 || b.v.scaleY != 1 || b.v.rotation != 0 || b.v.animation != 0 { return false }
        if let f = b.v.fx {
            func null(_ v: Value) -> Bool {
                if case .null = v { return true }
                return false
            }
            if f.v.maskContent || f.v.preventsCapture || f.v.hidesBackface || f.v.cube != .null || !null(f.v.transform) || !null(f.v.alphaMorphology) || !null(f.v.pointerTransform) || !null(f.v.rotation3D) || !null(f.v.mask) || !null(f.v.physics) || !null(f.v.body) || !null(f.v.game) || !null(f.v.shader) || !null(f.v.particles) || !null(f.v.replicate) { return false }
        }
        if let m = b.v.motion, m.v.keyframes != nil || !m.v.matchedGeometry.isEmpty || (!m.v.transition.isEmpty && m.v.transition != "none") { return false }
        return true
    }

    var hasKeyframes: Bool { rare?.v.motion?.v.keyframes != nil }
    var hasColorCurve: Bool { rare?.v.motion?.v.colorCurve != nil }
    public var hasStateContent: Bool {
        guard let i = rare?.v.interact else { return false }
        return !i.v.hoverImage.isEmpty || !i.v.pressImage.isEmpty || i.v.hoverTint != nil || i.v.pressTint != nil
    }
    public static let inheritedDirection: UInt8 = 0
    public static let leftToRightDirection: UInt8 = 1
    public static let rightToLeftDirection: UInt8 = 2
    static func direction(_ v: Value) -> UInt8 {
        switch v.text {
        case "leftToRight", "ltr": return leftToRightDirection
        case "rightToLeft", "rtl": return rightToLeftDirection
        default: return inheritedDirection
        }
    }

    public var layoutBox: (margin: Insets?, width: CGFloat?, height: CGFloat?)? {
        guard let l = rare?.v.layout else { return nil }
        let m = l.v.margin, w = l.v.widthPercent, h = l.v.heightPercent
        if m == nil && w == nil && h == nil { return nil }
        return (m, w, h)
    }
    public var alignSelfValue: Value? {
        guard let l = rare?.v.layout, case .string = l.v.alignSelf else { return nil }
        return l.v.alignSelf
    }
    public var hasBoxShape: Bool {
        guard let b = rare else { return false }
        if let l = b.v.layout, l.v.corners != .null || l.v.borderSides != .null { return true }
        guard b.v.borderWidth > 0, let f = b.v.fx else { return false }
        return f.v.dash != .null && f.v.pathData.isEmpty

    }
    public var elastic: LoomElastic {
        get { rare?.v.control?.v.elastic ?? .both }
        set { ownControl().v.elastic = newValue }
    }
    public var stripElastic: LoomElastic { rare?.v.control?.v.elastic ?? .none }

    public var hasEffects: Bool {
        guard rare != nil else { return false }
        return hasNonShapeEffects || hasBoxShape
    }

    public var hasNonShapeEffects: Bool {
        guard let f = rare?.v.fx else { return false }
        return f.v.preventsCapture || f.v.hidesBackface || Style.paints(f)
    }
    var paintsEffects: Bool { rare?.v.fx.map(Style.paints) == true || hasBoxShape }
    static func paints(_ f: StyleBox<RareFx>) -> Bool {
        f.v.shader != .null || f.v.gradient != .null || f.v.shadowStyle != .null || f.v.blur > 0 || f.v.rotation3D != .null || (f.v.mask != .null && f.v.mask != .string("row") && f.v.mask != .string("thumb")) || f.v.cube != .null || !f.v.pathData.isEmpty || surface(f)
    }
    public var hasSurface: Bool { rare?.v.fx.map(Style.surface) == true }
    static func surface(_ f: StyleBox<RareFx>) -> Bool {
        f.v.alphaMorphology != .null || f.v.pointerTransform != .null || f.v.particles != .null || f.v.replicate != .null || f.v.transform != .null || f.v.anchor != .null || !f.v.blend.isEmpty || !f.v.sampling.isEmpty || f.v.backdrop != .null
            || f.v.stroke != .null || f.v.dash != .null || !f.v.lineCap.isEmpty || !f.v.lineJoin.isEmpty || !f.v.fillRule.isEmpty
            || f.v.speed != 1 || f.v.timeOffset != 0 || f.v.beginTime != 0 || f.v.scrub != nil || f.v.maskContent
    }
    public var flightTargetId: String? {
        let id: String?
        switch self.flightTarget {
        case let .string(name): id = name
        case let .record(fields): id = fields["id"]?.asString
        default: id = nil
        }
        return id?.isEmpty == false ? id : nil
    }
    public var needsLayer: Bool {
        if background != nil || opacity < 1 || clip { return true }
        guard let b = rare else { return false }
        if flightTargetId != nil || b.v.rowPin != .null || b.v.scrollPath != .null { return true }
        if b.v.borderWidth > 0 || b.v.shadow > 0 || b.v.scale != 1 || b.v.scaleX != 1 || b.v.scaleY != 1 || b.v.rotation != 0 || b.v.offsetX != 0 || b.v.offsetY != 0 || b.v.animation > 0 { return true }
        if let i = b.v.interact, i.v.pressColor != nil || i.v.hoverColor != nil || i.v.ripple != nil || i.v.pressScale != 1 { return true }
        if let m = b.v.motion, m.v.colorCurve != nil || (!m.v.transition.isEmpty && m.v.transition != "none") || m.v.keyframes != nil || !m.v.matchedGeometry.isEmpty || m.v.zIndex != 0 { return true }
        if let f = b.v.fx, !f.v.contentTransition.isEmpty || b.v.hasPhysics { return true }
        if let c = b.v.control, c.v.glassGroup >= 0 || c.v.onReveal != nil && c.v.reveal != .null { return true }
        return hasEffects
    }
    public var stepCount: Int { self.steps.asList?.count ?? 0 }
    public var stepsTitled: Bool {
        guard let list = self.steps.asList else { return false }
        return list.contains {
            if case let .record(r) = $0 { return r["title"] != nil }
            return true
        }
    }

    public var rawText = ""
    public var text: String {
        get {
            if !rawText.isEmpty { return rawText }
            let s = self.spans
            return s.isNull ? "" : LoomSpans.plainText(s)
        }
        set { rawText = newValue }
    }
    public var spacing: CGFloat? = nil
    private(set) var alignCode: UInt8 = 0
    public var align: Value = .null {
        didSet {
            if case .null = align { alignCode = 0 } else { alignCode = Style.alignUnparsed }
        }
    }
    public var padding = Insets()
    public var width: CGFloat? = nil
    public var height: CGFloat? = nil
    public var maxWidth: CGFloat? = nil
    public var maxHeight: CGFloat? = nil
    public var grow: CGFloat = 0
    public var background: ColorRef? = nil
    public var foreground: ColorRef? = nil
    public var cornerRadius: CGFloat = 0
    public var opacity: CGFloat = 1
    public var font = FontSpec()
    public var fontSet = false
    public var lineLimit = 0
    public var textAlign: Align = .start
    public var naturalTextAlignment = false
    public var image = ""
    public var value: Double = 0
    public var onTap: Int32? = nil
    public var binding: Int32? = nil
    public var hidden = false
    public var clip = false
    public var disabled = false

    static let alignUnparsed: UInt8 = 0x40

    static func alignCode(_ v: Value) -> UInt8 {
        if case .null = v { return 0 }
        return 0x80 | Align(v, axis: 0).rawValue | Align(v, axis: 1).rawValue << 2 | (Align.isBaseline(v) ? 0x10 : 0)
    }

    mutating func cacheAlignCode(_ code: UInt8) {
        alignCode = code
    }

    public init() {}

    mutating func applyFont(_ key: PropKey, _ v: Value) { Style.applyFont(key, v, to: &font) }

    static func applyFont(_ key: PropKey, _ v: Value, to font: inout FontSpec) {
        switch key {
        case .font:
            if let size = v.asDouble, v.asString == nil { font.size = Style.fontSize(size) } else { font.style = v == .null ? nil : v.text }
        case .fontSize: font.size = v.asDouble.flatMap { Style.fontSize($0) }
        case .fontWeight: font.weight = v == .null ? nil : v.text
        case .fontDesign: font.design = FontSpec.designCode(v)
        case .fontFeatures: font.featureSet = LoomFontFeatures.set(of: v)
        default:
            if v.asString == "digits" { font.monospaced = false; font.digits = true }
            else { font.monospaced = v == .null ? nil : v.isTruthy; font.digits = nil }
        }
    }

    package static func applyInherited(_ key: PropKey, _ v: Value, font: inout FontSpec, fontSet: inout Bool, foreground: inout ColorRef?) {
        switch key {
        case .foreground: foreground = ColorRef.operand(v)
        case .font, .fontSize, .fontWeight, .monospaced, .fontDesign, .fontFeatures: fontSet = true; applyFont(key, v, to: &font)
        case .lineHeight, .lineHeightPoints:
            fontSet = true
            let n = v.asDouble.map { CGFloat($0) }.flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
            if key == .lineHeight { font.lineHeightMultiple = n } else { font.lineHeightPoints = n }
        default: break
        }
    }

    private mutating func editMargin(_ f: (inout Insets) -> Void) {
        var m = self.margin ?? Insets()
        f(&m)
        self.margin = m == Insets() ? nil : m
    }

    static func percent(_ v: Value) -> CGFloat? {
        guard case let .string(s) = v, s.hasSuffix("%"), let n = Double(String(s.dropLast())), n.isFinite, n >= 0 else { return nil }
        return CGFloat(min(n, 1000)) / 100
    }

    static func length(_ v: Value) -> CGFloat? {
        if case let .string(s) = v, s == "infinity" || s == "fill" || s == "inf" { return .infinity }
        guard let d = v.asDouble, !d.isNaN else { return nil }
        return d == .infinity ? .infinity : CGFloat(max(-LoomRuntimeLimits.coordinate, min(LoomRuntimeLimits.coordinate, d)))
    }

    static func number(_ v: Value) -> Double? {
        guard let d = v.asDouble, !d.isNaN else { return nil }
        return d
    }

    static func finite(_ v: Value) -> CGFloat? {
        guard let d = v.asDouble, d.isFinite else { return nil }
        return CGFloat(max(-LoomRuntimeLimits.coordinate, min(LoomRuntimeLimits.coordinate, d)))
    }

    static func fontSize(_ d: Double) -> CGFloat? {
        d.isFinite ? CGFloat(max(0, min(LoomRuntimeLimits.fontSize, d))) : nil
    }

    static func opacity(_ v: Value) -> CGFloat { finite(v) ?? 1 }

    static func applyPose(_ key: PropKey, _ v: Value, to rare: inout StyleBox<Rare>?) {
        let number = finite(v)
        let own = uniqueBox(&rare)
        switch key {
        case .offsetX: own.v.offsetX = number ?? 0
        case .offsetY: own.v.offsetY = number ?? 0
        case .scale: own.v.scale = number ?? 1
        case .scaleX: own.v.scaleX = number ?? 1
        case .scaleY: own.v.scaleY = number ?? 1
        case .rotation: own.v.rotation = number ?? 0
        default: break
        }
    }

    package mutating func apply(_ key: PropKey, _ v: Value, vectors: [LoomVector] = []) {
        switch key {
        case .text: text = v.text
        case .spacing: spacing = Style.finite(v)
        case .align: align = v
        case .padding:
            let p = Style.finite(v) ?? 0
            padding = Insets(top: p, leading: p, bottom: p, trailing: p)
        case .paddingH: let p = Style.finite(v) ?? 0; padding.leading = p; padding.trailing = p
        case .paddingV: let p = Style.finite(v) ?? 0; padding.top = p; padding.bottom = p
        case .paddingTop: padding.top = Style.finite(v) ?? 0
        case .paddingBottom: padding.bottom = Style.finite(v) ?? 0
        case .paddingLeading: padding.leading = Style.finite(v) ?? 0
        case .paddingTrailing: padding.trailing = Style.finite(v) ?? 0
        case .width:
            if let pct = Style.percent(v) { width = nil; self.widthPercent = pct } else { width = Style.length(v); if self.widthPercent != nil { self.widthPercent = nil } }
        case .height:
            if let pct = Style.percent(v) { height = nil; self.heightPercent = pct } else { height = Style.length(v); if self.heightPercent != nil { self.heightPercent = nil } }
        case .minWidth: self.minWidth = Style.length(v)
        case .maxWidth: maxWidth = Style.length(v)
        case .minHeight: self.minHeight = Style.length(v)
        case .maxHeight: maxHeight = Style.length(v)
        case .grow: grow = Style.finite(v) ?? (v.isTruthy ? 1 : 0)
        case .background: background = ColorRef(v)
        case .foreground: foreground = ColorRef.operand(v)
        case .tint: self.tint = ColorRef(v)
        case .cornerRadius: cornerRadius = Style.finite(v) ?? 0
        case .borderColor: self.borderColor = ColorRef.operand(v)
        case .borderWidth: self.borderWidth = Style.finite(v) ?? 0
        case .opacity: opacity = Style.opacity(v)
        case .shadow: self.shadow = Style.finite(v) ?? 0
        case .font, .fontSize, .fontWeight, .monospaced, .fontDesign, .fontFeatures:
            fontSet = true
            applyFont(key, v)
        case .lineLimit: lineLimit = max(0, v.asInt ?? 0)
        case .textAlign:
            textAlign = Align(v, default: .start)
            naturalTextAlignment = v.text == "natural"
        case .image: image = v.text
        case .value: value = Style.number(v) ?? 0
        case .minValue: self.minValue = Style.number(v) ?? 0
        case .maxValue: self.maxValue = Style.number(v) ?? 1
        case .placeholder: self.placeholder = v.text
        case .columns:
            self.columns = max(1, min(64, v.asInt ?? 2))
            self.gridMode = true
        case .rowSpacing: self.rowSpacing = Style.finite(v)
        case .minCellWidth:
            self.minCellWidth = max(0, Style.finite(v) ?? 0)
            self.gridMode = true
        case .cellHeight: self.cellHeight = max(0, Style.finite(v) ?? 0)
        case .hidden: hidden = v.isTruthy
        case .clip: clip = v.isTruthy
        case .animation:
            let (duration, curve) = LoomCurve.parse(v)
            self.animation = duration
            if curve != nil || self.animationCurve != nil { self.animationCurve = curve }
            var appear = ""
            if case let .record(r) = v, let a = r["appear"] { appear = a.text }
            if appear != self.animationAppear { self.animationAppear = appear }
        case .offsetX, .offsetY, .scale, .scaleX, .scaleY, .rotation: Style.applyPose(key, v, to: &rare)
        case .colorAnimation:
            let (duration, curve) = LoomCurve.parse(v)
            self.colorCurve = duration > 0 ? (curve ?? LoomCurve(kind: .timing("default"), duration: duration, delay: 0)) : nil
        case .contentTransition:
            let name = v.text
            if !name.isEmpty || !self.contentTransition.isEmpty { self.contentTransition = name }
        case .placeholderLines: self.placeholderLines = max(0, v.asInt ?? 1)
        case .rich: self.rich = v
        case .blobs: self.blobs = v
        case .glassWave: self.glassWave = v
        case .glassGroup: self.glassGroup = v == .null || v == .bool(false) ? -1 : max(0, Style.finite(v) ?? 0)
        case .linear: self.linear = v
        case .playback: self.playback = v
        case .id: self.id = v.text
        case .accessibilityLabel: self.accessibilityLabel = v.text
        case .accessibilityRole: self.accessibilityRole = v.text
        case .accessibilityValue: self.accessibilityValue = v
        case .accessibilityHelp: self.accessibilityHelp = v.text
        case .accessibilitySelected: self.accessibilitySelected = v == .null ? nil : v.isTruthy
        case .accessibilityUnclippedFrame: self.accessibilityUnclippedFrame = v.isTruthy
        case .keyframes: self.keyframes = LoomKeyframes.parse(v)
        case .matchedGeometry: self.matchedGeometry = v.text
        case .transition:
            self.transition = v.text
            if !LoomExitLifting.used, self.transition.utf8.contains(UInt8(ascii: "+")), self.transition.contains("+lift") { LoomExitLifting.used = true }
        case .zIndex: self.zIndex = max(-1000, min(1000, v.asDouble ?? 0))
        case .aspect: self.aspect = Style.finite(v)
        case .strikethrough: self.strikethrough = v.isTruthy
        case .underline: self.underline = v.isTruthy
        case .strikeStyle: self.legacyStrike = v.asString == "legacy"
        case .selectable:
            self.selectable = v.isTruthy
            self.selectWhole = v.asString == "all"
        case .priority: self.priority = Style.finite(v) ?? 0
        case .disabled: disabled = v.isTruthy
        case .pressColor: self.pressColor = ColorRef(v)
        case .tapOnPress: self.tapOnPress = v.isTruthy
        case .moveDisabled: self.moveDisabled = v.isTruthy
        case .pressScale: self.pressScale = Style.finite(v) ?? 1
        case .hoverColor: self.hoverColor = ColorRef(v)
        case .ripple: self.ripple = ColorRef(v)
        case .pressOpacity: self.pressOpacity = Style.finite(v) ?? 0.6
        case .justify: self.justify = v.text
        case .markdown:
            switch v {
            case let .bool(on):
                self.markdown = on ? "semibold" : ""
                self.markdownInk = nil
                self.markdownLink = ""
                self.markdownLinkInk = nil
            case let .record(r):
                self.markdown = r["links"]?.isTruthy == true ? "links" : r["weight"].map { $0.text } ?? "semibold"
                self.markdownInk = r["color"].flatMap(ColorRef.init)
                self.markdownLink = r["link"].map { $0.text } ?? ""
                self.markdownLinkInk = r["linkColor"].flatMap(ColorRef.init)
            default:
                self.markdown = v.text
                self.markdownInk = nil
                self.markdownLink = ""
                self.markdownLinkInk = nil
            }
        case .steps: self.steps = v
        case .markers: self.markers = v
        case .gradient: self.gradient = v
        case .shadowStyle: self.shadowStyle = v
        case .blur: self.blur = Style.finite(v) ?? 0
        case .alphaMorphology: self.alphaMorphology = v
        case .pointerTransform: self.pointerTransform = v
        case .rotation3D: self.rotation3D = v
        case .mask: self.mask = v
        case .pathData: self.pathData = v.text
        case .particles: self.particles = v
        case .replicate: self.replicate = v
        case .transform: self.transform = v
        case .anchor: self.anchor = v
        case .blend: self.blend = v.text
        case .sampling: self.sampling = v.text
        case .pixelSnap: self.fractionalFrame = v == .bool(false)
        case .layoutDirection: self.layoutDirection = Style.direction(v)
        case .flipsForRightToLeft: self.flipsForRightToLeft = v == .null ? false : v.isTruthy
        case .backdrop: self.backdrop = v
        case .stroke: self.stroke = v
        case .dash: self.dash = v
        case .lineCap: self.lineCap = v.text
        case .lineJoin: self.lineJoin = v.text
        case .fillRule: self.fillRule = v.text
        case .speed: self.speed = Style.finite(v) ?? 1
        case .timeOffset: self.timeOffset = Style.finite(v) ?? 0
        case .beginTime: self.beginTime = Style.finite(v) ?? 0
        case .scrub:
            switch v {
            case .null: self.scrub = nil
            case let .record(r): self.scrub = (r["by"] ?? r["value"]).flatMap(Style.length) ?? 0
            default: self.scrub = Style.finite(v) ?? 0
            }
        case .maskContent: self.maskContent = v.isTruthy
        case .preventsCapture: self.preventsCapture = v.isTruthy
        case .backface: self.hidesBackface = v == .null ? false : !v.isTruthy
        case .cube: self.cube = v
        case .compact: self.compact = v.isTruthy
        case .overlapping: self.overlapping = v.isTruthy
        case .fit: self.fit = v.isTruthy
        case .glassSize: self.glassSize = v.asString ?? ""
        case .progress:
            if case let .record(options) = v, let value = options["value"]?.asDouble {
                self.progress = value
                self.progressUpdateID = options["updateID"]?.asInt
                self.finishRingFadeOnUpdate = options["finishFadeOnUpdate"] == .bool(true)
            } else {
                self.progress = v.asDouble
                if self.progressUpdateID != nil { self.progressUpdateID = nil }
                if self.finishRingFadeOnUpdate { self.finishRingFadeOnUpdate = false }
            }
        case .pager: self.pager = v.isTruthy
        case .elastic: elastic = LoomElastic(v)
        case .position: self.position = v == .null ? nil : v.asDouble.flatMap { $0.isFinite ? $0 : nil }
        case .lineWidth: self.lineWidth = v.asCoordinate
        case .knob: self.knob = Style.finite(v).flatMap { $0 > 0 ? CGFloat($0) : nil }
        case .origin: self.origin = Style.finite(v).map { Double($0) }
        case .step: self.step = Style.number(v)
        case .accessibilityAction:
            if let names = v.asList {
                self.accessibilityActions = names.map { $0.text }
                self.accessibilityAction = self.accessibilityActions.first ?? ""
            } else {
                if !self.accessibilityActions.isEmpty { self.accessibilityActions = [] }
                self.accessibilityAction = v.text
            }
        case .twist: self.twist = v.isTruthy
        case .clockwise: self.clockwise = v.isTruthy
        case .vertical: self.vertical = v.isTruthy
        case .cancelIcon: self.cancelIcon = v.asString ?? ""
        case .iconOffset:
            let l = v.asList ?? []
            self.iconOffset = CGPoint(x: l.first?.asCoordinate ?? 0, y: l.dropFirst().first?.asCoordinate ?? 0)
        case .inset: self.inset = v.asCoordinate ?? 0
        case .cutout: self.cutout = v.isTruthy
        case .animated: self.animated = v.isTruthy
        case .force: self.force = v.isTruthy
        case .loading: self.loading = v.isTruthy
        case .badge:
            let l = (v.asList ?? []).map { $0.asCoordinate ?? 0 }
            self.badge = l.count == 4 ? CGRect(x: l[0], y: l[1], width: l[2], height: l[3]) : nil
        case .ceilShares: self.ceilShares = v.isTruthy
        case .aboveNatives:
            if case let .record(r) = v {
                self.aboveNatives = r["value"]?.isTruthy ?? true
                self.aboveNativesInScroll = self.aboveNatives && (r["inScroll"]?.isTruthy ?? false)
            } else {
                self.aboveNatives = v.isTruthy
                if self.aboveNativesInScroll { self.aboveNativesInScroll = false }
            }
        case .belowNatives: self.belowNatives = v.isTruthy
        case .scrollIndicators: self.scrollIndicators = v == .null || v.isTruthy
        case .bendsBottom: self.bendsBottom = v.isTruthy
        case .yieldsToControls: self.yieldsToControls = v.isTruthy
        case .takesFocus: self.declinesFocus = v != .null && !v.isTruthy
        case .dragThreshold: self.dragThreshold = Style.finite(v).map { max(0, $0) }
        case .longPressDelay: self.longPressDelay = Style.finite(v).map { min(10, max(0, Double($0))) }
        case .focusable: self.skipsTab = v != .null && !v.isTruthy
        case .busy: if v.isTruthy || self.busy { self.busy = v.isTruthy }
        case .hitThrough: self.hitThrough = v.isTruthy
        case .grayscale: if v.isTruthy || self.linearGray { self.linearGray = v.isTruthy }
        case .greyTint: if v.isTruthy || self.greyTint { self.greyTint = v.isTruthy }
        case .caretColor: if v != .null || self.caretColor != nil { self.caretColor = ColorRef(v) }
        case .morphRadius:
            let next: Value
            switch v {
            case .null: next = .bool(true)
            case .int, .double: next = .double(max(0, v.asDouble ?? 0))
            default: next = .bool(v.isTruthy)
            }
            if next != .bool(false) || self.morphRadius != .null { self.morphRadius = next == .bool(false) ? .null : next }
        case .windowPointerPress: if v == .null || v.isTruthy || self.windowPointerPress { self.windowPointerPress = v == .null || v.isTruthy }
        case .renderingMode: if v == .string("original") || self.originalColors { self.originalColors = v == .string("original") }
        case .holdsFirst:
            let holds = v == .null || v.isTruthy
            if holds || self.holdsFirst { self.holdsFirst = holds }
        case .hitShape: if v == .string("circle") || self.roundHit { self.roundHit = v == .string("circle") }
        case .alignsOverflow: self.alignsOverflow = v.isTruthy
        case .stripWheel:
            self.stripWheel = v.isTruthy
            self.stripPassesWheel = v.asString == "pass"
        case .blocksPaging: self.blocksPaging = v.isTruthy
        case .swallowsScroll: self.swallowsScroll = v.isTruthy
        case .controlled: self.controlled = v.isTruthy
        case .scrollBinding: self.scrollBinding = v.asInt.flatMap { Int32(exactly: $0) }
        case .geometryBinding: self.geometryBinding = v.asInt.flatMap { Int32(exactly: $0) }
        case .menuPoint: self.menuPoint = v.isTruthy
        case .tapPoint: self.tapPoint = v.isTruthy
        case .hoverPoint: self.hoverPoint = v.isTruthy
        case .pixelCenter:
            self.pixelCenter = v.isTruthy
            self.roundCenter = v.asString == "round"
            self.roundCenterX = v.asString == "roundX"
            self.pixelShares = v.asString == "shares"
        case .margin:
            let p = Style.finite(v) ?? 0
            self.margin = p == 0 ? nil : Insets(top: p, leading: p, bottom: p, trailing: p)
        case .marginH: let p = Style.finite(v) ?? 0; editMargin { $0.leading = p; $0.trailing = p }
        case .marginV: let p = Style.finite(v) ?? 0; editMargin { $0.top = p; $0.bottom = p }
        case .marginTop: let p = Style.finite(v) ?? 0; editMargin { $0.top = p }
        case .marginBottom: let p = Style.finite(v) ?? 0; editMargin { $0.bottom = p }
        case .marginLeading: let p = Style.finite(v) ?? 0; editMargin { $0.leading = p }
        case .marginTrailing: let p = Style.finite(v) ?? 0; editMargin { $0.trailing = p }
        case .lineHeight, .lineHeightPoints:
            fontSet = true
            let n = v.asDouble.map { CGFloat($0) }.flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
            if key == .lineHeight { font.lineHeightMultiple = n } else { font.lineHeightPoints = n }
        case .corners: self.corners = v
        case .borderSides: self.borderSides = v
        case .contentInsets: self.contentInsets = v
        case .scrollerInsets: self.scrollerInsets = v
        case .alignSelf: self.alignSelf = v
        case .rasterize: self.rasterize = v
        case .svg: self.vector = v.asInt.flatMap { vectors.indices.contains($0) ? vectors[$0] : nil }
        case .spans:
            self.spans = v
            if !rawText.isEmpty { rawText = "" }
        case .contentMode: self.contentMode = v.text
        case .crossfade:
            var seconds = v
            var hosted = false
            if case let .record(r) = v {
                seconds = r["value"] ?? .null
                hosted = r["hosted"]?.isTruthy ?? false
            }
            switch seconds {
            case .null: self.crossfade = 0.2
            case let .bool(on): self.crossfade = on ? 0.2 : 0
            default: self.crossfade = max(0, seconds.asDouble ?? 0.2)
            }
            if hosted || self.crossfadesHosted { self.crossfadesHosted = hosted }
        case .counter:
            if case let .string(mode) = v { self.counter = mode } else { self.counter = v.isTruthy ? "numeric" : "" }
        case .counterCount: self.counterCount = v == .null ? nil : (v.asString ?? v.asInt.map { String($0) })
        case .counterKerned: self.counterKerned = v.isTruthy
        case .counterReversed: self.counterReversed = v.isTruthy
        case .roll: self.roll = v
        case .alongPath: self.alongPath = v
        case .shader: self.shader = v
        case .physics: self.physics = v
        case .body: self.body = v
        case .joint: self.joint = v
        case .scene3d: self.scene3d = v
        case .node3d: self.node3d = v
        case .panel3d: self.panel3d = v
        case .game: self.game = v
        case .sound: self.sound = v
        case .audio: self.audio = v
        case .snapshotSource: self.snapshotSource = v
        case .reveal: self.reveal = v
        case .loadMore: self.loadMore = v
        case .firstLineIndent: self.firstLineIndent = max(0, Style.finite(v) ?? 0)
        case .kerning: self.kerning = max(-100, min(100, Style.finite(v) ?? 0))
        case .glyphRange: self.glyphRange = v
        case .truncation:
            switch v.text {
            case "middle": self.truncation = 1
            case "head", "start": self.truncation = 2
            case "balance": self.truncation = 3
            case "clip": self.truncation = 4
            default: self.truncation = 0
            }
        case .checkmark: self.checkmark = v.asString ?? ""
        case .hoverImage: self.hoverImage = v.text
        case .pressImage: self.pressImage = v.text
        case .hoverTint: self.hoverTint = ColorRef(v)
        case .pressTint: self.pressTint = ColorRef(v)
        case .cursor: self.cursor = v.text
        case .tooltip: self.tooltip = v.text
        case .secure: self.secure = v.isTruthy
        case .smoothFonts: self.smoothFonts = v.isTruthy
        case .hardEdges: self.hardEdges = v.isTruthy
        case .hold: self.hold = v.isTruthy
        case .offTint: self.offTint = ColorRef(v)
        case .disabledTint: self.disabledTint = ColorRef(v)
        case .limit: self.limit = max(0, v.asInt ?? 0)
        case .secretField: self.secretField = v.text
        case .secretText: self.secretText = v.text
        case .secretFormat: self.secretFormat = v.text
        case .allow: self.allow = v.text
        case .prefix: self.prefix = v.text
        case .suffix: self.suffix = v.text
        case .contentType: self.contentType = v.text
        case .dropKinds: self.dropKinds = DropKinds.parse(v)
        case .chartType: self.chartType = v.text
        case .series: self.series = v
        case .axisX: self.axisX = v
        case .chartRange: self.chartRange = v
        case .chartVisible: self.chartVisible = v
        case .chartOptions: self.chartOptions = v
        case .onAppear, .onDisappear, .onFlight: break
        case .flightSource: self.flightSource = v.text
        case .flightTarget: self.flightTarget = v
        case .rowPin: self.rowPin = v
        case .scrollPath: self.scrollPath = v
        case .embedState: self.embedState = v
        case .symbol: self.symbol = v
        case .changeOf, .onChangeOf: break
        case .onTap, .onChange, .onMenu, .onLink, .onTextAction, .onDrag, .onMove, .onLongPress, .onSwipe, .onHover, .onRemove, .onScrub, .onAccessibilityAction, .onAccessibilityPress, .onAccessibilityAdjust, .onReveal, .binding, .condition, .items, .key, .rowHeight, .sticky, .section, .onDrop, .onDropHover, .onPage, .onDoubleTap, .onMagnify, .onRotate, .onPress, .onScroll, .onLook, .onFocus, .onZoom, .onZoomOut: break
        }
    }
}

public enum DropKinds {
    public static let files: UInt8 = 1
    public static let image: UInt8 = 2
    public static let text: UInt8 = 4
    public static let all: UInt8 = 7
    public static let names: [(String, UInt8)] = [("files", files), ("image", image), ("text", text)]

    public static func parse(_ v: Value) -> UInt8 {
        var names: [String] = []
        switch v {
        case let .list(items): names = items.compactMap { $0.asString }
        case let .string(s): names = s.split(whereSeparator: { $0 == "," || $0 == " " }).map(String.init)
        default: return all
        }
        var mask: UInt8 = 0
        for n in names {
            switch n {
            case "files", "file": mask |= files
            case "image", "images": mask |= image
            case "text", "string": mask |= text
            default: break
            }
        }
        return mask == 0 ? all : mask
    }

    public static func list(_ mask: UInt8) -> Value {
        .list(names.filter { mask & $0.1 != 0 }.map { .string($0.0) })
    }
}

public enum LoomElastic: UInt8, Hashable {
    case both, top, bottom, none

    public init(_ v: Value) {
        switch v {
        case .bool(let on): self = on ? .both : .none
        case .null: self = .both
        default:
            switch v.text {
            case "none", "false", "off": self = .none
            case "top", "leading": self = .top
            case "bottom", "trailing": self = .bottom
            default: self = .both
            }
        }
    }

    public var top: Bool { self == .both || self == .top }
    public var bottom: Bool { self == .both || self == .bottom }
}

public enum LoomExitLifting {
    public static var used = false
}
