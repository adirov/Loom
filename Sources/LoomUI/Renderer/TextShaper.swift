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

    struct Paragraph: Hashable {
        let text: String
        let face: Int
        let kern: Double

        static func == (lhs: Self, rhs: Self) -> Bool {
            lhs.face == rhs.face && lhs.kern == rhs.kern && lhs.text.utf8.elementsEqual(rhs.text.utf8)
        }
    }

    struct ParagraphCache {
        private let byteLimit: Int
        private var bytes = 0
        private(set) var known: [Paragraph: [LoomGlyphCluster]] = [:]
        private(set) var kept: [Paragraph: [LoomGlyphCluster]] = [:]

        init(byteLimit: Int = 4 * 1024 * 1024) {
            self.byteLimit = byteLimit
        }

        mutating func clusters(for key: Paragraph, remember: Bool, make: () -> [LoomGlyphCluster]) -> [LoomGlyphCluster] {
            if let made = known[key] { return made }
            let made = kept[key] ?? make()
            guard remember else { return made }
            let cost = key.text.utf8.count + made.count * MemoryLayout<LoomGlyphCluster>.stride
            guard cost <= byteLimit else { return made }
            if known.count >= HostTextShaper.capacity || bytes > byteLimit - cost {
                kept = known
                known = [:]
                bytes = 0
            }
            known[key] = made
            bytes += cost
            return made
        }
    }

    private var cuts: [Cut] = []
    private var metrics: [Metrics] = []
    private var indices: [Cut: Int] = [:]
    private(set) var paragraphs = ParagraphCache()
    private var remembers = true
    let measuredTexts = LoomMeasuredTexts()
    static let capacity = 1024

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
        let kern = Double(style.kern)
        let key = Paragraph(text: text, face: style.face, kern: kern)
        if let made = paragraphs.known[key] { return made }
        let bytes = text.utf8
        var start = bytes.startIndex
        var result: [LoomGlyphCluster] = []
        var location = 0
        func appendLine(through end: String.Index) {
            let string = String(text[start..<end])
            let shaped = paragraph(Paragraph(text: string, face: style.face, kern: kern))
            if location == 0 {
                result = shaped
            } else {
                for cluster in shaped {
                    result.append(LoomGlyphCluster(range: NSRange(location: location + cluster.range.location, length: cluster.range.length),
                                                   advance: cluster.advance, hasColor: cluster.hasColor))
                }
            }
            location += string.utf16.count
        }
        var cursor = start
        while let newline = bytes[cursor...].firstIndex(of: 0x0A) {
            cursor = bytes.index(after: newline)
            if newline != start && bytes[bytes.index(before: newline)] == 0x0D { continue }
            appendLine(through: newline)
            let space = paragraph(Paragraph(text: " ", face: style.face, kern: kern)).first?.advance ?? 0
            result.append(LoomGlyphCluster(range: NSRange(location: location, length: 1), advance: space))
            location += 1
            start = cursor
        }
        if start == bytes.startIndex { return paragraph(key) }
        appendLine(through: text.endIndex)
        return result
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

    private func paragraph(_ key: Paragraph) -> [LoomGlyphCluster] {
        guard !key.text.isEmpty else { return [] }
        return remembers ? paragraphs.clusters(for: key, remember: true) { shape(key) } : shape(key)
    }

    private func shape(_ key: Paragraph) -> [LoomGlyphCluster] {
        let cut = cuts[key.face]
        return withFonts(for: cut.face) {
            let count = (remembers ? loom_text_shape : loom_text_private_shape)(Self.plain(key.text), cut.face.family, Float(cut.face.size), Float(cut.face.weight), Self.flags(cut), Float(key.kern))
            return (0..<count).map { index in
                let cluster = loom_text_cluster(index)
                return LoomGlyphCluster(range: NSRange(location: Int(cluster.start), length: Int(cluster.length)), advance: CGFloat(cluster.advance), hasColor: cluster.color)
            }
        }
    }

    func withFonts<T>(for face: Face, _ body: () -> T) -> T {
        let borrows = loom_ink_begin()
        defer { if borrows { loom_ink_end() } }
        if let tags = LoomFontFeatures.tags(of: face.features) { loom_text_features(UInt32(face.features), tags) }
        return body()
    }
}
