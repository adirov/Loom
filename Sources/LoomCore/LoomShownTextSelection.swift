import CLoomBridge
import LoomBridge
import Foundation

public enum LoomShownTextSelection {
    private static func range(_ text: String, _ offset: Int, utf16: Bool, paragraph: Bool) -> Range<Int>? {
        let r = loom_shown_range(Array(text.utf8), text.utf8.count, offset, utf16, paragraph)
        return r.start < 0 ? nil : r.start..<r.end
    }

    private static func copied(_ text: String, _ range: Range<Int>, utf16: Bool) -> String? {
        let answer = loom_shown_copy(Array(text.utf8), text.utf8.count, range.lowerBound, range.upperBound, utf16)
        return (try? answer.bytes()).map { String(decoding: $0, as: UTF8.self) }
    }

    private static func isWordUnit(_ unit: UInt16, alphanumerics: CharacterSet) -> Bool {
        if unit < 0x80 {
            switch unit {
            case 0x30...0x39, 0x41...0x5A, 0x5F, 0x61...0x7A: return true
            default: return false
            }
        }
        let scalar = Unicode.Scalar(unit) ?? "\u{FFFD}"
        return scalar == "\u{FFFD}" || alphanumerics.contains(scalar)
    }

    private static func mayJoinWords(_ unit: UInt16) -> Bool {
        Unicode.Scalar(unit).map { LoomTextEdit.joinsWords(Character($0)) } ?? false
    }

    private static func joinsWords(_ text: String, _ at: String.Index) -> Bool {
        at.samePosition(in: text).map { LoomTextEdit.isWord(text, $0) } ?? false
    }

    public static func word(in string: NSString, atUTF16 offset: Int) -> NSRange? {
        if loomRustControls { return range(string as String, offset, utf16: true, paragraph: false).map { NSRange($0) } }
        let length = string.length
        guard offset >= 0, offset < length else { return nil }
        let single = NSRange(location: offset, length: 1)
        let initial = string.character(at: offset)
        let alphanumerics = CharacterSet.alphanumerics
        lazy var text = string as String
        func matches(_ at: Int) -> Bool {
            let unit = string.character(at: at)
            return isWordUnit(unit, alphanumerics: alphanumerics) || mayJoinWords(unit) && joinsWords(text, text.utf16.index(text.startIndex, offsetBy: at))
        }
        guard matches(offset) else { return single }
        if Unicode.Scalar(initial) == nil, string.substring(with: single).isEmpty { return nil }
        let found = span(at: offset, in: 0..<length, before: { $0 - 1 }, after: { $0 + 1 }, matches: matches)
        return NSRange(location: found.lowerBound, length: found.count)
    }

    public static func word(in text: String, atUTF8 offset: Int) -> Range<Int> {
        if loomRustControls, let word = range(text, offset, utf16: false, paragraph: false) { return word }
        let bytes = text.utf8
        let at = bytes.index(bytes.startIndex, offsetBy: min(max(offset, 0), bytes.count))
        guard at < bytes.endIndex else { return bytes.count..<bytes.count }
        let index = text.index(before: text.index(after: at))
        let units = text.utf16
        let alphanumerics = CharacterSet.alphanumerics
        func matches(_ at: String.Index) -> Bool {
            isWordUnit(units[at], alphanumerics: alphanumerics) || mayJoinWords(units[at]) && joinsWords(text, at)
        }
        let found = matches(index)
            ? span(at: index, in: units.startIndex..<units.endIndex, before: units.index(before:), after: units.index(after:), matches: matches)
            : index..<units.index(after: index)
        let low = found.lowerBound.samePosition(in: text) ?? text.index(before: text.index(after: found.lowerBound))
        let high = found.upperBound.samePosition(in: text) ?? text.index(after: found.upperBound)
        return bytes.distance(from: bytes.startIndex, to: low)..<bytes.distance(from: bytes.startIndex, to: high)
    }

    private static func span<Index: Comparable>(at index: Index, in bounds: Range<Index>, before: (Index) -> Index, after: (Index) -> Index, matches: (Index) -> Bool) -> Range<Index> {
        var low = index, high = after(index)
        while low > bounds.lowerBound, matches(before(low)) { low = before(low) }
        while high < bounds.upperBound, matches(high) { high = after(high) }
        return low..<high
    }

    public static func paragraph(in text: String, atUTF16 offset: Int) -> NSRange {
        if loomRustControls, let span = range(text, offset, utf16: true, paragraph: true) { return NSRange(span) }
        let units = text.utf16
        let found = paragraph(in: units, at: offset)
        return NSRange(location: units.distance(from: units.startIndex, to: found.lowerBound), length: units.distance(from: found.lowerBound, to: found.upperBound))
    }

    public static func paragraph(in text: String, atUTF8 offset: Int) -> Range<Int> {
        if loomRustControls, let span = range(text, offset, utf16: false, paragraph: true) { return span }
        let units = text.utf8
        let found = paragraph(in: units, at: offset)
        return units.distance(from: units.startIndex, to: found.lowerBound)..<units.distance(from: units.startIndex, to: found.upperBound)
    }

    private static func paragraph<Units: BidirectionalCollection>(in units: Units, at offset: Int) -> Range<Units.Index> where Units.Element: BinaryInteger {
        let at = units.index(units.startIndex, offsetBy: min(max(offset, 0), units.count))
        guard at < units.endIndex else { return at..<at }
        if units[at] == 10 {
            let next = units.index(after: at)
            return next..<next
        }
        var low = at, high = units.index(after: at)
        while low > units.startIndex, units[units.index(before: low)] != 10 { low = units.index(before: low) }
        while high < units.endIndex, units[high] != 10 { high = units.index(after: high) }
        return low..<high
    }

    public static func holds(_ range: NSRange, length: Int) -> Bool {
        if loomRustControls { return loom_shown_holds(range.location, range.length, length) }
        return range.location >= 0 && range.location <= length && range.length >= 0 && range.length <= length - range.location
    }

    public static func copy(in string: NSString, utf16 range: NSRange) -> String? {
        let length = string.length
        guard holds(range, length: length) else { return nil }
        let end = range.location + range.length
        if loomRustControls { return copied(string as String, range.location..<end, utf16: true) }
        func scalarBoundary(_ offset: Int) -> Bool {
            offset == 0 || offset == length || !UTF16.isTrailSurrogate(string.character(at: offset))
        }
        guard scalarBoundary(range.location), scalarBoundary(end) else { return nil }
        return string.substring(with: range)
    }

    public static func copy(in text: String, utf8 range: Range<Int>) -> String? {
        if loomRustControls { return copied(text, range, utf16: false) }
        let units = text.utf8
        guard range.lowerBound >= 0, range.upperBound <= units.count else { return nil }
        let low = units.index(units.startIndex, offsetBy: range.lowerBound)
        let high = units.index(low, offsetBy: range.count)
        guard low == units.endIndex || units[low] & 0xc0 != 0x80, high == units.endIndex || units[high] & 0xc0 != 0x80 else { return nil }
        return String(decoding: units[low..<high], as: UTF8.self)
    }
}
