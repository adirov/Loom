import Foundation

enum LoomUnicode {
    static let zeroWidthJoiner: Unicode.Scalar = "\u{200D}"
    private static let handshake: Unicode.Scalar = "\u{1F91D}"

    static func glyphCount(_ text: String) -> Int { text.reduce(0) { $0 + glyphCount(of: $1) } }

    private static func glyphCount(of character: Character) -> Int {
        let parts = character.unicodeScalars.split(separator: zeroWidthJoiner)
        var people = 0, toned = 0, loose = 0
        for part in parts {
            var base: Unicode.Scalar?
            for scalar in part {
                let takesTone = base.map { $0.properties.isEmojiModifierBase && (parts.count == 1 || $0 != handshake) } ?? false
                if scalar.properties.isEmojiModifier, base != nil {
                    if takesTone { toned += 1 } else { loose += 1 }
                }
                base = scalar
            }
            if let first = part.first, first != handshake, first.properties.isEmojiModifierBase { people += 1 }
        }
        let joins = loose == 0 && (toned == 0 || parts.count == 1 || toned == people && people <= 2)
        return joins ? 1 : parts.count + loose
    }
}

#if !(canImport(AppKit) && canImport(CoreText))
extension LoomTextMeasure {
    public static func glyphCount(_ text: String) -> Int? {
        text.utf16.count <= glyphCountLimit ? LoomUnicode.glyphCount(text) : nil
    }
}
#endif

private let longMarkRunThreshold = 4

private func combiningClass(_ scalar: Unicode.Scalar) -> UInt8 {
    scalar.value < 0x0300 ? 0 : scalar.properties.canonicalCombiningClass.rawValue
}

public extension String {
    var normalizedMarkOrder: String {
        guard utf16.contains(where: { $0 >= 0x0300 }) else { return self }
        var run = 0
        var previous: UInt8 = 0
        var unordered = false
        for scalar in unicodeScalars {
            let current = combiningClass(scalar)
            if current == 0 {
                run = 0
                unordered = false
            } else {
                run += 1
                unordered = unordered || previous > current
                if unordered && run > longMarkRunThreshold { return sortingLongMarkRuns() }
            }
            previous = current
        }
        return self
    }

    private func sortingLongMarkRuns() -> String {
        var scalars = Array(unicodeScalars)
        var start = 0
        for end in 0 ... scalars.count where end == scalars.count || combiningClass(scalars[end]) == 0 {
            if end - start > longMarkRunThreshold {
                scalars[start ..< end].sort { combiningClass($0) < combiningClass($1) }
            }
            start = end + 1
        }
        return String(String.UnicodeScalarView(scalars))
    }

    static var previewCharactersPerLine: Int { 400 }
    static var previewMarksPerLine: Int { 400 }

    func previewPrefix(lines: Int) -> String {
        let count = max(1, lines)
        let (end, removals) = previewBounds(visibleCharacters: count * String.previewCharactersPerLine, markBudget: count * String.previewMarksPerLine)
        let source = self as NSString
        if removals.isEmpty { return end == source.length ? self : source.substring(to: end) }
        let result = NSMutableString(string: source.substring(to: end))
        for range in removals.reversed() { result.replaceExactly(in: range, with: "") }
        return result as String
    }

    func previewBounds(visibleCharacters limit: Int, markBudget: Int, embeddedRange: (Int) -> NSRange? = { _ in nil }) -> (end: Int, removals: [NSRange]) {
        let string = self as NSString
        let length = string.length
        guard limit > 0, length > 0 else { return (length, []) }
        let previewMarksPerCluster = 4

        let scalars = unicodeScalars
        var cursor = scalars.startIndex
        func scan(_ cluster: NSRange, removals: inout [NSRange]) -> (keptMarks: Int, isVisible: Bool) {
            var index = cluster.location
            var baseIsVisible = false
            var isVisible = false
            var keptMarks = 0
            var removalStart: Int?
            lazy var embedded = embeddedRange(cluster.location)?.intersection(cluster)
            while index < cluster.upperBound {
                let scalar = scalars[cursor]
                scalars.formIndex(after: &cursor)
                let properties = scalar.properties
                let category = properties.generalCategory
                let visible = !properties.isWhitespace && category != .control && !properties.isDefaultIgnorableCodePoint
                let variation = (0xFE00...0xFE0F).contains(scalar.value) || (0xE0100...0xE01EF).contains(scalar.value)
                let mark = (category == .nonspacingMark || category == .enclosingMark) && !variation
                if index == cluster.location { baseIsVisible = visible && !mark }
                if mark && (!baseIsVisible || keptMarks >= previewMarksPerCluster) && embedded?.contains(index) != true {
                    if removalStart == nil { removalStart = index }
                } else {
                    if let start = removalStart {
                        removals.append(NSRange(location: start, length: index - start))
                        removalStart = nil
                    }
                    if mark { keptMarks += 1 }
                    if visible { isVisible = true }
                }
                index += scalar.utf16.count
            }
            if let start = removalStart {
                removals.append(NSRange(location: start, length: cluster.upperBound - start))
            }
            return (keptMarks, isVisible)
        }

        var end = 0
        var visible = 0
        var keptMarks = 0
        var removals: [NSRange] = []
        while end < length, visible < limit {
            let cluster = NSRange(end ..< NSMaxRange(string.rangeOfComposedCharacterSequence(at: end)))
            let removalsBefore = removals.count
            let result = scan(cluster, removals: &removals)
            if keptMarks + result.keptMarks > markBudget {
                removals.removeLast(removals.count - removalsBefore)
                break
            }
            keptMarks += result.keptMarks
            if result.isVisible { visible += 1 }
            end = cluster.upperBound
        }
        if end < length, end > 0, let embedded = embeddedRange(end - 1) {
            end = max(end, embedded.upperBound)
        }
        return (end, removals)
    }
}
