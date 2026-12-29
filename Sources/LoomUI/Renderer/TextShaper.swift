import CLoomHost
import Foundation
import LoomCore

#if os(Linux) || os(Windows)
final class DesktopFonts: LoomFontSource {
    func register(_ file: URL) { loom_text_register(file.path) }

    func metrics(of face: LoomFontFace, size: CGFloat) -> LoomFontMetrics? { resolve(face.name, size: size)?.metrics }

    func resolve(_ name: String, size: CGFloat) -> (face: LoomFontFace, metrics: LoomFontMetrics)? {
        guard name != LoomFontFace.systemName else { return nil }
        let info = loom_text_registered(name)
        guard info.weight > 0 else { return nil }
        var face = LoomFontFace(name: name, weight: .init(number: Double(info.weight)))
        face.isItalic = info.italic
        let metrics = info.metrics
        return (face, .measured(size: size, ascender: CGFloat(metrics.ascent) * size, descender: -CGFloat(metrics.descent) * size,
                                capHeight: CGFloat(metrics.cap_height) * size, xHeight: CGFloat(metrics.x_height) * size))
    }
}
#endif

final class HostTextShaper: LoomTextShaper {
    struct Cut: Hashable {
        let face: Face
        let italic: Bool
    }

    typealias Metrics = (ascent: Double, descent: Double, font: LoomFont)

    private var cuts: [Cut] = []
    private var metrics: [Metrics] = []
    private var indices: [Cut: Int] = [:]
    let paragraphs = loom_paragraphs_open()
    private var converted: [LoomGlyphCluster] = []
    private var remembers = true
    let measuredTexts = LoomMeasuredTexts()

    deinit { loom_paragraphs_close(paragraphs) }

    func withoutRemembering<T>(_ body: () -> T) -> T {
        let before = remembers
        remembers = false
        defer {
            remembers = before
            loom_text_begin()
            _ = loom_text_breaks("")
        }
        return body()
    }

    func index(_ cut: Cut) -> Int {
        if let index = indices[cut] { return index }
        let face = cut.face
        let host = withFonts(for: face) { loom_text_face(face.family, Float(face.size), Float(face.weight), Self.flags(cut)) }
        #if canImport(AppKit)
        let made = host
        let font = LoomFont.systemFont(ofSize: CGFloat(face.size))
        #else
        var made = host
        if face.family == Palette.system {
            made.ascent = Float(face.size * 1950 / 2048)
            made.descent = Float(face.size * 494 / 2048)
        }
        let font = LoomFont(name: face.family, size: CGFloat(face.size), ascender: CGFloat(made.ascent), descender: -CGFloat(made.descent),
                            capHeight: CGFloat(made.cap_height))
        #endif
        cuts.append(cut)
        metrics.append((Double(made.ascent), Double(made.descent), font))
        indices[cut] = cuts.count - 1
        return cuts.count - 1
    }

    func metrics(_ face: Face) -> Metrics { metrics[index(Cut(face: face, italic: false))] }

    func style(_ face: Face, italic: Bool = false, kern: Double = 0, attachment: Double? = nil, gap: Double = 0) -> LoomClusterStyle {
        let index = index(Cut(face: face, italic: italic))
        var style = LoomClusterStyle(font: metrics[index].font, kern: CGFloat(kern))
        style.face = index
        style.attachment = attachment.map { CGFloat($0) }
        style.gap = CGFloat(gap)
        return style
    }

    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        guard !text.isEmpty else { return [] }
        let cut = cuts[style.face]
        let result = loom_paragraphs_shape(paragraphs, Self.plain(text), cut.face.family, Float(cut.face.size), Float(cut.face.weight),
                                           Self.flags(cut), Float(style.kern), LoomFontFeatures.tags(of: cut.face.features) ?? "", remembers)
        if result.reused { return converted }
        converted = []
        guard result.count > 0 else { return [] }
        var output = [LoomTextCluster](repeating: LoomTextCluster(), count: result.count)
        guard loom_paragraphs_copy(paragraphs, &output, result.count) else { return [] }
        let clusters = output.map { cluster in
            LoomGlyphCluster(range: NSRange(location: Int(cluster.start), length: Int(cluster.length)),
                             advance: CGFloat(cluster.advance), hasColor: cluster.color)
        }
        if result.retained { converted = clusters }
        return clusters
    }

    func mask(of text: String, _ face: Face, italic: Bool, scale: Float, x: Float) -> LoomTextMask? {
        withFonts(for: face) {
            let cut = Cut(face: face, italic: italic)
            let made = loom_label_mask(Self.plain(text), face.family, Float(face.size), Float(face.weight), Self.flags(cut), scale, x, 0, true)
            var bytes = [UInt8](repeating: 0, count: Int(made.width) * Int(made.height))
            guard !bytes.isEmpty, loom_label_mask_copy(&bytes, bytes.count) else { return nil }
            return LoomTextMask(x: Int(made.x), y: Int(made.y), width: Int(made.width), height: Int(made.height), bytes: bytes)
        }
    }

    func width(of text: String, style: LoomClusterStyle) -> Double {
        clusters(of: text, style: style).reduce(0) { $0 + Double($1.advance) }
    }

    func lineBreaks(in text: String) -> [Int]? { Self.breaks(in: text) }

    static func breaks(in text: String) -> [Int] { (0..<loom_text_breaks(plain(text))).map { Int(loom_text_break($0)) } }

    func readingParts(of text: String) -> [LoomReadingPart] {
        (0..<loom_text_levels(Self.plain(text))).map { index in
            let part = loom_text_level(index)
            return LoomReadingPart(end: Int(part.end), level: Int(part.level), paragraph: Int(part.paragraph))
        }
    }

    static func plain(_ text: String) -> String { text.utf8.contains(0) ? String(decoding: text.utf8.map { $0 == 0 ? 0x20 : $0 }, as: UTF8.self) : text }

    private static func flags(_ cut: Cut) -> UInt32 { (cut.italic ? 1 : 0) | cut.face.flags }

    func withFonts<T>(for face: Face, _ body: () -> T) -> T {
        let borrows = loom_ink_begin()
        defer { if borrows { loom_ink_end() } }
        if let tags = LoomFontFeatures.tags(of: face.features) { loom_text_features(UInt32(face.features), tags) }
        return body()
    }
}
