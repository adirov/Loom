import CLoomBridge
import Foundation

package enum TextMorphDiff {
    package enum Kind {
        case word, space, mark
    }

    package struct Window {
        package let a: NSRange
        package let b: NSRange
    }

    package static func isPlain(_ u: unichar) -> Bool {
        switch u {
        case 0x00...0x7E, 0xA0...0xAC, 0xAE...0x2FF, 0x370...0x3FF, 0x400...0x482, 0x48A...0x52F,
             0x2010...0x2027, 0x2030...0x205E, 0x20A0...0x20BF, 0x2116: return true
        default: return false
        }
    }

    private static func isHint(_ u: unichar) -> Bool { u >= 0xF860 && u <= 0xF86B }

    package static func clusters(_ s: NSString, in range: NSRange, _ body: (String, NSRange) -> Void) {
        let n = range.length
        guard n > 0 else { return }
        var units = [unichar](repeating: 0, count: n)
        s.getCharacters(&units, range: range)
        let lead = min(4, range.location)
        var before = [unichar](repeating: 0, count: lead)
        s.getCharacters(&before, range: NSRange(location: range.location - lead, length: lead))
        let open = before.last.map(isPlain) ?? true
        let close = NSMaxRange(range) == s.length || isPlain(s.character(at: NSMaxRange(range)))
        let hasHints = before.contains(where: isHint) || units.contains(where: isHint)
        func hinted(_ k: Int) -> Bool {
            guard hasHints else { return false }
            for back in 1...4 {
                let index = k - back
                guard index >= -lead else { break }
                if isHint(index >= 0 ? units[index] : before[lead + index]) { return true }
            }
            return false
        }
        func boundary(_ k: Int) -> Bool {
            guard k == 0 ? open && isPlain(units[0]) : k == n ? close && isPlain(units[n - 1]) : isPlain(units[k - 1]) && isPlain(units[k]) else { return false }
            return !hinted(k)
        }
        var i = 0
        var starts = boundary(0)
        while i < n {
            let ends = boundary(i + 1)
            if starts, ends, let scalar = Unicode.Scalar(units[i]) {
                body(String(Character(scalar)), NSRange(location: range.location + i, length: 1))
                i += 1
                continue
            }
            #if canImport(Darwin)
            var j = i + 1
            while j < n, !boundary(j) { j += 1 }
            withoutActuallyEscaping(body) { other in
                s.enumerateSubstrings(in: NSRange(location: range.location + i, length: j - i), options: .byComposedCharacterSequences) { sub, r, _, _ in
                    other(sub ?? "", r)
                }
            }
            i = j
            #else
            let j = min(n, max(i + 1, NSMaxRange(s.rangeOfComposedCharacterSequence(at: range.location + i)) - range.location))
            let r = NSRange(location: range.location + i, length: j - i)
            body(s.substring(with: r), r)
            i = j
            #endif
            starts = boundary(i)
        }
    }

    private static let kinds: [Kind] = (0 ..< 0x530).map { Unicode.Scalar(UInt16($0)).map(scannedKind) ?? .mark }

    package static func kind(_ g: String) -> Kind {
        g.unicodeScalars.first.map(kind) ?? .space
    }

    static func kind(_ u: Unicode.Scalar) -> Kind {
        u.value < 0x530 ? kinds[Int(u.value)] : scannedKind(u)
    }

    private static func scannedKind(_ u: Unicode.Scalar) -> Kind {
        if CharacterSet.whitespacesAndNewlines.contains(u) { return .space }
        if CharacterSet.alphanumerics.contains(u) { return .word }
        return .mark
    }

    private static func units(_ text: NSString) -> [UInt16] {
        var units = [UInt16](repeating: 0, count: text.length)
        text.getCharacters(&units, range: NSRange(0..<text.length))
        return units
    }

    package static func window(_ a: NSString, _ b: NSString, expandToSpace: Bool = false) -> Window {
        let old = units(a), new = units(b)
        let w = loom_text_window(old, old.count, new, new.count, expandToSpace)
        return Window(a: NSRange(w.old_start..<w.old_end), b: NSRange(w.new_start..<w.new_end))
    }

    package static func pairs(_ a: NSString, _ b: NSString) -> [Int: Int] {
        guard a.length > 0, b.length > 0 else { return [:] }
        let old = units(a), new = units(b)
        let whole = LoomTextWindow(old_start: 0, old_end: old.count, new_start: 0, new_end: new.count)
        var matches = [UInt32](repeating: 0, count: old.count)
        guard loom_text_pairs(old, old.count, new, new.count, whole, true, &matches, matches.count) == LOOM_BRIDGE_DONE else { return [:] }
        var result: [Int: Int] = [:]
        result.reserveCapacity(min(old.count, new.count))
        for i in matches.indices where matches[i] != 0 {
            result[i] = Int(matches[i]) - 1
        }
        return result
    }
}
