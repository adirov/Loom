import Foundation
import LoomCore

public enum LoomTextMetrics {
    public typealias HostFonts = (_ size: CGFloat, _ weight: LoomFontWeight) -> LoomFont

    private static let lock = NSLock()
    private static var fonts: [FontSpec: LoomFont] = [:]
    private static var hostFonts: HostFonts?
    private static var hostDigitFonts: HostFonts?
    private static var revision = 0
    private static let fontLimit = 64

    public static func setHostFonts(_ provider: HostFonts?, digits: HostFonts? = nil) {
        lock.lock()
        hostFonts = provider
        hostDigitFonts = digits
        revision += 1
        fonts.removeAll(keepingCapacity: true)
        lock.unlock()
        LoomTextMeasure.setHostFont(provider, digits: digits)
    }

    static func hostFont(size: CGFloat, weight: LoomFontWeight) -> LoomFont? {
        lock.lock()
        let provider = hostFonts
        lock.unlock()
        return provider?(size, weight)
    }

    public static var fontsRevision: Int {
        lock.lock()
        defer { lock.unlock() }
        return revision
    }

    static func font(_ spec: FontSpec, theme: LoomTheme? = nil) -> LoomFont {
        if let theme, theme.fontFamily != nil, spec.designName != "app" {
            return theme.font(spec)
        }
        guard spec.style == nil, let size = spec.size else { return (theme ?? .light).font(spec) }
        lock.lock()
        if let font = fonts[spec] {
            lock.unlock()
            return font
        }
        let plain = spec.monospaced != true && (spec.designName == nil || spec.designName == "app") && spec.featureSet == 0
        let provider = plain ? (spec.digits == true ? hostDigitFonts : hostFonts) : nil
        let resolvedRevision = revision
        lock.unlock()
        let font = provider.map { $0(size, LoomTheme.weight(spec.weight ?? "regular")) } ?? LoomTheme.light.font(spec)
        lock.lock()
        if revision == resolvedRevision {
            if fonts.count >= fontLimit { fonts.removeAll(keepingCapacity: true) }
            fonts[spec] = font
        }
        lock.unlock()
        return font
    }
}
