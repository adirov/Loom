import CLoomBridge
import LoomBridge
import Foundation

public enum LoomText {
    public static func fill(_ format: String, _ values: [String]) -> String? {
        var input = Array(format.utf8)
        for value in values { input.append(0xff); input.append(contentsOf: value.utf8) }
        return try? String(decoding: loom_page_fill(UInt64(values.count), input, input.count).bytes(), as: UTF8.self)
    }

    public static func isValidEmail(_ email: String) -> Bool {
        if let url = URL(string: email), url.host != nil || url.scheme != nil { return false }
        return email.range(of: #"\A[A-Z0-9a-z._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,64}\z"#, options: .regularExpression) != nil
    }

    static func changeCase(_ fn: Builtin, _ value: Value) -> Value {
        fn == .lower ? lower(value) : upper(value)
    }

    static func lower(_ value: Value) -> Value {
        guard case let .string(text) = value else { return VM.string(value.text.lowercased()) }
        if #available(macOS 26, *) {
            #if compiler(>=6.3)
            let input = text.utf8Span
            let bytes = input.span
            if input.isKnownASCII {
                var first = -1
                for i in bytes.indices {
                    if bytes[i] &- 65 < 26 {
                        first = i
                        break
                    }
                }
                if first < 0 { return same(value, text) }
                guard bytes.count <= VM.stringLimit else { return .null }
                var out = Array(text.utf8)
                for i in first ..< out.count {
                    let byte = out[i]
                    if byte &- 65 < 26 { out[i] = byte | 0x20 }
                }
                return .string(String(decoding: out, as: UTF8.self))
            }
            #else
            let bytes = text.utf8.span
            #endif
            var i = 0
            var first = -1
            let count = bytes.count
            while i < count {
                let lead = bytes[i]
                if lead < 0x80 {
                    if lead &- 65 < 26 {
                        first = i
                        break
                    }
                    i += 1
                    continue
                }
                guard i + 1 < count else { return VM.string(text.lowercased()) }
                let next = bytes[i + 1]
                switch lead {
                case 0xC2:
                    guard next >= 0x80, next < 0xC0 else { return VM.string(text.lowercased()) }
                    i += 2
                case 0xC3:
                    guard next >= 0x80, next < 0xC0 else { return VM.string(text.lowercased()) }
                    if latinCapital(next) {
                        first = i
                        break
                    }
                    i += 2
                case 0xD0:
                    if next < 0xB0 {
                        first = i
                        break
                    }
                    i += 2
                default:
                    let width = unchangedWidth(lead, next)
                    guard width > 0 else { return VM.string(text.lowercased()) }
                    i += width
                }
                if first >= 0 { break }
            }
            if first < 0 { return same(value, text) }
            guard count <= VM.stringLimit else { return .null }
            var out = Array(text.utf8)
            var j = first
            while j < count {
                let lead = out[j]
                if lead < 0x80 {
                    if lead &- 65 < 26 { out[j] = lead | 0x20 }
                    j += 1
                    continue
                }
                let next = j + 1 < count ? out[j + 1] : 0
                switch lead {
                case 0xD0:
                    if next < 0x90 {
                        out[j] = 0xD1
                        out[j + 1] = next + 0x10
                    } else if next < 0xA0 {
                        out[j + 1] = next + 0x20
                    } else if next < 0xB0 {
                        out[j] = 0xD1
                        out[j + 1] = next - 0x20
                    }
                    j += 2
                case 0xC2:
                    guard next >= 0x80, next < 0xC0 else { return VM.string(text.lowercased()) }
                    j += 2
                case 0xC3:
                    guard next >= 0x80, next < 0xC0 else { return VM.string(text.lowercased()) }
                    if latinCapital(next) { out[j + 1] = next + 0x20 }
                    j += 2
                default:
                    let width = unchangedWidth(lead, next)
                    guard width > 0 else { return VM.string(text.lowercased()) }
                    j += width
                }
            }
            return .string(String(decoding: out, as: UTF8.self))
        }
        if keeps(text, from: 65) { return same(value, text) }
        if isASCII(text) {
            guard text.utf8.count <= VM.stringLimit else { return .null }
            var bytes = Array(text.utf8)
            for i in bytes.indices {
                let byte = bytes[i]
                if byte &- 65 < 26 { bytes[i] = byte | 0x20 }
            }
            return .string(String(decoding: bytes, as: UTF8.self))
        }
        guard let (lowered, changed) = lowerScriptsResult(text) else { return VM.string(text.lowercased()) }
        return changed ? VM.string(lowered) : same(value, text)
    }

    private static func latinCapital(_ next: UInt8) -> Bool {
        (0x80 ... 0x96).contains(next) || (0x98 ... 0x9E).contains(next)
    }

    private static func unchangedWidth(_ lead: UInt8, _ next: UInt8) -> Int {
        switch lead {
        case 0xC2:
            return 2
        case 0xC3:
            return latinCapital(next) ? 0 : 2
        case 0xD0 where next >= 0xB0:
            return 2
        case 0xD1 where next < 0xA0, 0xD8 ... 0xDB:
            return 2
        case 0xE2 where next < 0x84 || (0x98 ... 0x9F).contains(next):
            return 3
        case 0xE3 ... 0xE9:
            return 3
        case 0xEF where next == 0xB8:
            return 3
        case 0xF0 where next == 0x9F:
            return 4
        default:
            return 0
        }
    }

    static func lowerScripts(_ text: String) -> String? {
        lowerScriptsResult(text)?.0
    }

    private static func lowerScriptsResult(_ text: String) -> (String, Bool)? {
        var bytes = Array(text.utf8)
        var changed = false
        var i = 0
        while i < bytes.count {
            let lead = bytes[i]
            if lead < 0x80 {
                if lead &- 65 < 26 {
                    bytes[i] = lead + 32
                    changed = true
                }
                i += 1
                continue
            }
            let next = i + 1 < bytes.count ? bytes[i + 1] : 0
            switch lead {
            case 0xD0:
                if next < 0x90 {
                    bytes[i] = 0xD1
                    bytes[i + 1] = next + 0x10
                    changed = true
                } else if next < 0xA0 {
                    bytes[i + 1] = next + 0x20
                    changed = true
                } else if next < 0xB0 {
                    bytes[i] = 0xD1
                    bytes[i + 1] = next - 0x20
                    changed = true
                }
                i += 2
            case 0xC2:
                guard next >= 0x80, next < 0xC0 else { return nil }
                i += 2
            case 0xC3:
                guard next >= 0x80, next < 0xC0 else { return nil }
                if latinCapital(next) {
                    bytes[i + 1] = next + 0x20
                    changed = true
                }
                i += 2
            default:
                let width = unchangedWidth(lead, next)
                guard width > 0 else { return nil }
                i += width
            }
        }
        return (String(decoding: bytes, as: UTF8.self), changed)
    }

    static func capitalized(_ text: String) -> String? {
        var bytes = Array(text.utf8)
        var startsWord = true
        var i = 0
        while i < bytes.count {
            let lead = bytes[i]
            switch lead {
            case 0x20, 0x0A, 0x30 ... 0x39, 0x5F:
                startsWord = true
            case 0x41 ... 0x5A:
                if !startsWord { bytes[i] = lead + 0x20 }
                startsWord = false
            case 0x61 ... 0x7A:
                if startsWord { bytes[i] = lead - 0x20 }
                startsWord = false
            case 0x21, 0x2C, 0x2E, 0x3A, 0x3B, 0x3F:
                guard i + 1 == bytes.count || bytes[i + 1] == 0x20 || bytes[i + 1] == 0x0A else { return nil }
            case 0xD0, 0xD1:
                let next = bytes[i + 1]
                guard lead == 0xD0 || next < 0xA0 else { return nil }
                let letter = Int(lead & 1) << 6 | Int(next & 0x3F)
                let cased = startsWord ? capital(letter) : small(letter)
                bytes[i] = 0xD0 | UInt8(cased >> 6)
                bytes[i + 1] = 0x80 | UInt8(cased & 0x3F)
                startsWord = false
                i += 1
            default: return nil
            }
            i += 1
        }
        return String(decoding: bytes, as: UTF8.self)
    }

    private static func capital(_ letter: Int) -> Int {
        letter < 0x30 ? letter : letter < 0x50 ? letter - 0x20 : letter - 0x50
    }

    private static func small(_ letter: Int) -> Int {
        letter < 0x10 ? letter + 0x50 : letter < 0x30 ? letter + 0x20 : letter
    }

    static func upper(_ value: Value) -> Value {
        guard case let .string(text) = value else { return VM.string(value.text.uppercased()) }
        if keeps(text, from: 97) { return same(value, text) }
        return VM.string(isKnownASCII(text) ? text.uppercased() : upperScripts(text) ?? text.uppercased())
    }

    static func upperScripts(_ text: String) -> String? {
        var bytes = Array(text.utf8)
        var i = 0
        while i < bytes.count {
            let lead = bytes[i]
            if lead < 0x80 {
                if lead &- 97 < 26 { bytes[i] = lead - 32 }
                i += 1
                continue
            }
            let next = bytes[i + 1]
            switch lead {
            case 0xC2 where next != 0xB5, 0xD8 ... 0xDB:
                i += 2
            case 0xC3 where next != 0x9F && next != 0xBF:
                if next >= 0xA0, next != 0xB7 { bytes[i + 1] = next - 0x20 }
                i += 2
            case 0xD0:
                if next >= 0xB0 { bytes[i + 1] = next - 0x20 }
                i += 2
            case 0xD1 where next < 0xA0:
                bytes[i] = 0xD0
                bytes[i + 1] = next < 0x90 ? next + 0x20 : next - 0x10
                i += 2
            case 0xE2, 0xE3 ... 0xE9, 0xEF, 0xF0:
                let width = unchangedWidth(lead, next)
                guard width > 0 else { return nil }
                i += width
            default:
                return nil
            }
        }
        return String(decoding: bytes, as: UTF8.self)
    }

    @inline(__always)
    static func same(_ value: Value, _ text: String) -> Value {
        text.utf8.count <= VM.stringLimit ? value : .null
    }

    static func keeps(_ text: String, from: UInt8) -> Bool {
        if #available(macOS 26, *) { return keeps(text.utf8.span, from: from) }
        return keeps(text.utf8, from: from)
    }

    static func keeps(_ bytes: String.UTF8View, from: UInt8) -> Bool {
        for byte in bytes where byte >= 0x80 || byte &- from < 26 { return false }
        return true
    }

    @available(macOS 26, *)
    static func keeps(_ bytes: Span<UInt8>, from: UInt8) -> Bool {
        for i in bytes.indices {
            let byte = bytes[i]
            if byte >= 0x80 || byte &- from < 26 { return false }
        }
        return true
    }

    static func isPlain(_ text: String) -> Bool {
        if #available(macOS 26, *) { return isPlain(text.utf8.span) }
        return isPlain(text.utf8)
    }

    static func isPlain(_ bytes: String.UTF8View) -> Bool {
        for byte in bytes where byte >= 0x80 || byte == 13 { return false }
        return true
    }

    @available(macOS 26, *)
    static func isPlain(_ bytes: Span<UInt8>) -> Bool {
        var flags: UInt8 = 0
        for i in bytes.indices {
            let byte = bytes[i]
            flags |= byte | (byte == 13 ? 0x80 : 0)
        }
        return flags < 0x80
    }

    static func isASCII(_ text: String) -> Bool {
        if #available(macOS 26, *) { return isASCII(text.utf8.span) }
        return text.utf8.allSatisfy { $0 < 0x80 }
    }

    @available(macOS 26, *)
    static func isASCII(_ bytes: Span<UInt8>) -> Bool {
        for i in bytes.indices where bytes[i] >= 0x80 { return false }
        return true
    }

    private static func isKnownASCII(_ text: String) -> Bool {
        #if compiler(>=6.3)
        if #available(macOS 26, *) { return text.utf8Span.isKnownASCII }
        #endif
        return isASCII(text)
    }

    package static func identical(_ a: String, _ b: String) -> Bool {
        guard a.utf8.count == b.utf8.count else { return false }
        if #available(macOS 26, *) { return identical(a.utf8.span, b.utf8.span) }
        return a.utf8.elementsEqual(b.utf8)
    }

    @available(macOS 26, *)
    static func identical(_ x: Span<UInt8>, _ y: Span<UInt8>) -> Bool {
        if x.isIdentical(to: y) { return true }
        guard x.count == y.count else { return false }
        for i in x.indices where x[i] != y[i] { return false }
        return true
    }

    static func contains(_ text: String, _ part: String) -> Bool {
        if part.isEmpty { return true }
        if #available(macOS 26, *) {
            #if compiler(>=6.3)
            let query = part.utf8Span
            let input = text.utf8Span
            let needle = query.span
            let bytes = input.span
            if query.isKnownASCII, input.isKnownASCII, needle[0] != 10, needle[needle.count - 1] != 13 {
                return search(bytes, needle)
            }
            #else
            let needle = part.utf8.span
            let bytes = text.utf8.span
            #endif
            if hasOneSpelling(needle) {
                guard let at = find(bytes, needle) else { return false }
                if isBoundary(bytes, before: at), isBoundary(bytes, after: at + needle.count) { return true }
            } else if isPlain(needle), isPlain(bytes) {
                return search(bytes, needle)
            }
        } else {
            let bytes = text.utf8
            let needle = part.utf8
            if isPlain(needle), isPlain(bytes) { return search(bytes, needle) }
            if hasOneSpelling(needle) {
                guard let at = find(bytes, needle) else { return false }
                if wholeMatch(in: text, at: at, length: needle.count) { return true }
            }
        }
        if #available(macOS 26, *), let isFound = containsBytes(text, part) { return isFound }
        return firstMatch(of: part, in: text) != nil
    }

    @available(macOS 26, *)
    private static func containsBytes(_ text: String, _ part: String) -> Bool? {
        guard let at = find(text.utf8.span, part.utf8.span) else { return areComposed(part, text) ? false : nil }
        return wholeMatch(in: text, at: text.utf8.index(text.startIndex, offsetBy: at), length: part.utf8.count) ? true : nil
    }

    @available(macOS 26, *)
    static func areComposed(_ part: String, _ text: String, before end: Int? = nil) -> Bool {
        #if compiler(>=6.3)
        let start = end.flatMap { String(text.utf8.prefix($0)) } ?? text
        var query = part.utf8Span, input = start.utf8Span
        return query.checkForNFC(quickCheck: true) && input.checkForNFC(quickCheck: true)
        #else
        return false
        #endif
    }

    static func firstMatch(of part: String, in text: String) -> Range<String.Index>? {
        #if os(Linux) || os(Android) || os(Windows)
        return text.firstRange(of: part)
        #else
        return text.range(of: part)
        #endif
    }

    static func wholeMatch(in text: String, at index: String.Index, length: Int) -> Bool {
        let end = text.utf8.index(index, offsetBy: length)
        return String.Index(index, within: text) != nil && String.Index(end, within: text) != nil
    }

    static func hasOneSpelling(_ bytes: String.UTF8View) -> Bool {
        var iterator = bytes.makeIterator()
        return hasOneSpelling { iterator.next() }
    }

    @available(macOS 26, *)
    static func hasOneSpelling(_ bytes: Span<UInt8>) -> Bool {
        var i = 0
        return hasOneSpelling {
            guard i < bytes.count else { return nil }
            defer { i += 1 }
            return bytes[i]
        }
    }

    @inline(__always)
    private static func hasOneSpelling(nextByte: () -> UInt8?) -> Bool {
        while let lead = nextByte() {
            if lead < 0x80 {
                if lead == 10 || lead == 13 || lead == 59 || lead == 75 || lead == 96 { return false }
                continue
            }
            guard lead == 0xD0 || lead == 0xD1, let next = nextByte() else { return false }
            if lead == 0xD0 ? next < 0x90 || next == 0x99 || next == 0xB9 : next > 0x8F { return false }
        }
        return true
    }

    @available(macOS 26, *)
    static func isBoundary(_ bytes: Span<UInt8>, before i: Int) -> Bool {
        if i == 0 || bytes[i - 1] < 0x80 { return true }
        return i >= 2 && startsUnjoined(bytes[i - 2])
    }

    @available(macOS 26, *)
    static func isBoundary(_ bytes: Span<UInt8>, after i: Int) -> Bool {
        i == bytes.count || bytes[i] < 0x80 || startsUnjoined(bytes[i])
    }

    private static func standsAlone(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x0A, 0x20 ... 0x7E, 0xAB, 0xBB, 0xC0 ... 0x24F, 0x400 ... 0x482, 0x48A ... 0x52F:
            return true
        case 0x5D0 ... 0x5EA, 0x60C, 0x620 ... 0x64A, 0x671 ... 0x6D3, 0x2010 ... 0x2027:
            return true
        case 0x3001, 0x3002, 0x3008 ... 0x3011, 0x3041 ... 0x3096, 0x30A1 ... 0x30FC, 0x4E00 ... 0x9FFF, 0xAC00 ... 0xD7A3, 0xFF01 ... 0xFF5E:
            return true
        case 0x1F300 ... 0x1F3FA, 0x1F400 ... 0x1F64F, 0x1F680 ... 0x1F6FF, 0x1F900 ... 0x1F9FF:
            return true
        default:
            return false
        }
    }

    @available(macOS 26, *)
    private static func hasWindowsLines(_ bytes: Span<UInt8>) -> Bool {
        var previous: UInt8 = 0
        for i in bytes.indices {
            if previous == 13, bytes[i] == 10 { return true }
            previous = bytes[i]
        }
        return false
    }

    @available(macOS 26, *)
    static func literalMatches(of part: String, in text: String) -> [Int]? {
        literalMatches(part.utf8.span, text.utf8.span, text) {
            part.unicodeScalars.first.map(standsAlone) == true && part.unicodeScalars.last.map(standsAlone) == true
        }
    }

    @available(macOS 26, *)
    private static func literalMatches(_ needle: Span<UInt8>, _ bytes: Span<UInt8>, _ text: String, standsAlone: () -> Bool) -> [Int]? {
        let length = needle.count
        let isPrintable: (UInt8) -> Bool = { (32 ... 126).contains($0) }
        guard length > 0 else { return nil }
        let startsApart = isPrintable(needle[0]) || startsUnjoined(needle[0])
        let endsApart = isPrintable(needle[length - 1]) || length > 1 && startsUnjoined(needle[length - 2])
        guard startsApart && endsApart || standsAlone() else { return nil }
        if needle[0] == 10, hasWindowsLines(bytes) { return nil }
        var matches: [Int] = []
        var start = 0
        while let at = find(bytes, needle, from: start) {
            guard isBoundary(bytes, before: at) && isBoundary(bytes, after: at + length)
                    || wholeMatch(in: text, at: text.utf8.index(text.startIndex, offsetBy: at), length: length) else { return nil }
            matches.append(at)
            start = at + length
        }
        return matches
    }

    @available(macOS 26, *)
    static func words(_ text: String) -> [Value]? { words(text.utf8.span, text) }

    @available(macOS 26, *)
    private static func words(_ bytes: Span<UInt8>, _ text: String) -> [Value]? {
        var words: [Value] = []
        var start = 0
        func add(_ end: Int) {
            guard end > start else { return }
            let from = text.utf8.index(text.startIndex, offsetBy: start)
            words.append(.string(String(text[from ..< text.utf8.index(from, offsetBy: end - start)])))
        }
        for i in bytes.indices {
            let byte = bytes[i]
            if byte < 0x80 {
                guard space(byte) else { continue }
                add(i)
                start = i + 1
            } else if byte >= 0xC0 {
                guard startsUnjoined(byte), byte != 0xC2 || bytes[i + 1] != 0x85 && bytes[i + 1] != 0xA0 else { return nil }
            }
        }
        add(bytes.count)
        return words
    }

    static func startsUnjoined(_ lead: UInt8) -> Bool { (0xC2 ... 0xCB).contains(lead) || lead == 0xD0 || lead == 0xD1 }

    static func search(_ text: String, _ part: String) -> Bool {
        if #available(macOS 26, *) { return search(text.utf8.span, part.utf8.span) }
        return search(text.utf8, part.utf8)
    }

    @available(macOS 26, *)
    private static func kmpSearch(_ text: Span<UInt8>, _ part: Span<UInt8>, from start: Int) -> Int? {
        let length = part.count
        var failure = [Int](repeating: 0, count: length)
        var k = 0
        for j in 1 ..< length {
            while k > 0, part[j] != part[k] { k = failure[k - 1] }
            if part[j] == part[k] { k += 1 }
            failure[j] = k
        }
        var matched = 0
        var i = start
        let total = text.count
        while i < total {
            let byte = text[i]
            while matched > 0, byte != part[matched] { matched = failure[matched - 1] }
            if byte == part[matched] { matched += 1 }
            if matched == length { return i + 1 - length }
            i += 1
        }
        return nil
    }

    @available(macOS 26, *)
    static func search(_ text: Span<UInt8>, _ part: Span<UInt8>) -> Bool { find(text, part) != nil }

    @available(macOS 26, *)
    static func find(_ text: Span<UInt8>, _ part: Span<UInt8>, from start: Int = 0) -> Int? {
        let length = part.count
        guard start >= 0, start <= text.count, length <= text.count - start else { return nil }
        guard length > 0 else { return start }
        let first = part[0]
        var i = start
        let last = text.count - length
        if length == 1 {
            let unrollEnd = last - 3
            while i <= unrollEnd {
                if text[i] == first { return i }
                if text[i + 1] == first { return i + 1 }
                if text[i + 2] == first { return i + 2 }
                if text[i + 3] == first { return i + 3 }
                i += 4
            }
            while i <= last {
                if text[i] == first { return i }
                i += 1
            }
            return nil
        }
        let lastOff = length - 1
        let lastByte = part[lastOff]
        let spanCount = text.count - start
        var remaining = spanCount <= Int.max / 2 ? max(spanCount * 2, 256) : Int.max
        while i <= last {
            if text[i] == first, text[i + lastOff] == lastByte {
                var k = 1
                while k < lastOff, text[i + k] == part[k] { k += 1 }
                if k == lastOff { return i }
                remaining -= k
                if remaining < 0 { return i < last ? kmpSearch(text, part, from: i + 1) : nil }
            }
            i += 1
        }
        return nil
    }

    @available(macOS 26, *)
    private static func findLowerASCII(_ text: Span<UInt8>, _ part: Span<UInt8>, knownASCII: Bool) -> Int? {
        let length = part.count
        guard length <= text.count else { return nil }
        guard length > 0 else { return 0 }
        let first = part[0]
        let firstMask: UInt8 = first &- 97 < 26 ? 0x20 : 0x00
        let last = text.count - length
        var i = 0
        if knownASCII {
            if length == 1 {
                let unrollEnd = last - 3
                while i <= unrollEnd {
                    if (text[i] | firstMask) == first { return i }
                    if (text[i + 1] | firstMask) == first { return i + 1 }
                    if (text[i + 2] | firstMask) == first { return i + 2 }
                    if (text[i + 3] | firstMask) == first { return i + 3 }
                    i += 4
                }
                while i <= last {
                    if (text[i] | firstMask) == first { return i }
                    i += 1
                }
                return nil
            }
            let lastOff = length - 1
            let lastByte = part[lastOff]
            let lastMask: UInt8 = lastByte &- 97 < 26 ? 0x20 : 0x00
            while i <= last {
                if (text[i] | firstMask) == first, (text[i + lastOff] | lastMask) == lastByte {
                    var k = 1
                    while k < lastOff {
                        let p = part[k]
                        let m: UInt8 = p &- 97 < 26 ? 0x20 : 0x00
                        if (text[i + k] | m) != p { break }
                        k += 1
                    }
                    if k == lastOff { return i }
                }
                i += 1
            }
            return nil
        }
        let total = text.count
        if length == 1 {
            while i <= last {
                let b0 = text[i]
                if b0 >= 0x80 {
                    if b0 == 0xC4, i + 1 < total, text[i + 1] == 0xB0 { return -2 }
                    if b0 == 0xE2, i + 1 < total, text[i + 1] == 0x84 { return -2 }
                } else if (b0 | firstMask) == first {
                    return i
                }
                i += 1
            }
            return nil
        }
        let lastOff = length - 1
        let lastByte = part[lastOff]
        let lastMask: UInt8 = lastByte &- 97 < 26 ? 0x20 : 0x00
        while i <= last {
            let b0 = text[i]
            if b0 >= 0x80 {
                if b0 == 0xC4, i + 1 < total, text[i + 1] == 0xB0 { return -2 }
                if b0 == 0xE2, i + 1 < total, text[i + 1] == 0x84 { return -2 }
                i += 1
                continue
            }
            if (b0 | firstMask) == first, (text[i + lastOff] | lastMask) == lastByte {
                var k = 1
                while k < lastOff {
                    let p = part[k]
                    let m: UInt8 = p &- 97 < 26 ? 0x20 : 0x00
                    if (text[i + k] | m) != p { break }
                    k += 1
                }
                if k == lastOff { return i }
            }
            i += 1
        }
        while i < total {
            let b0 = text[i]
            if b0 == 0xC4, i + 1 < total, text[i + 1] == 0xB0 { return -2 }
            if b0 == 0xE2, i + 1 < total, text[i + 1] == 0x84 { return -2 }
            i += 1
        }
        return nil
    }

    @available(macOS 26, *)
    private static func findLowerCyrillic(_ text: Span<UInt8>, _ part: Span<UInt8>) -> Int? {
        let length = part.count
        guard length <= text.count else { return nil }
        guard length > 0 else { return 0 }
        let last = text.count - length
        let p0 = part[0]
        let p1 = part[1]
        var i = 0
        while i <= last {
            let h0 = text[i]
            let match0: Bool
            if p0 == 0xD0 {
                match0 = h0 == 0xD0 && (text[i + 1] | 0x20) == p1
            } else {
                let h1 = text[i + 1]
                match0 = (h0 == 0xD1 && h1 == p1) || (h0 == 0xD0 && h1 == p1 &+ 0x20)
            }
            if match0 {
                var k = 2
                var ok = true
                while k < length {
                    let q0 = part[k]
                    let t0 = text[i + k]
                    if q0 < 0x80 {
                        if (q0 &- 97 < 26) ? ((t0 | 0x20) != q0) : (t0 != q0) {
                            ok = false
                            break
                        }
                        k += 1
                    } else if q0 == 0xD0 {
                        if t0 != 0xD0 || (text[i + k + 1] | 0x20) != part[k + 1] {
                            ok = false
                            break
                        }
                        k += 2
                    } else {
                        let q1 = part[k + 1]
                        let t1 = text[i + k + 1]
                        if !((t0 == 0xD1 && t1 == q1) || (t0 == 0xD0 && t1 == q1 &+ 0x20)) {
                            ok = false
                            break
                        }
                        k += 2
                    }
                }
                if ok { return i }
            }
            i += 1
        }
        return nil
    }

    @available(macOS 26, *)
    private static func classifyLowerNeedle(_ bytes: Span<UInt8>) -> Int {
        if bytes.count == 0 { return 0 }
        var hasCyrillic = false
        var hasKelvinLetter = false
        var i = 0
        let n = bytes.count
        while i < n {
            let lead = bytes[i]
            if lead < 0x80 {
                if lead &- 65 < 26 || lead == 10 || lead == 13 || lead == 59 || lead == 75 || lead == 96 { return -1 }
                if lead == 107 { hasKelvinLetter = true }
                i += 1
                continue
            }
            guard i + 1 < n else { return -1 }
            let next = bytes[i + 1]
            if lead == 0xD0 {
                guard next >= 0xB0, next <= 0xBF, next != 0xB9 else { return -1 }
                hasCyrillic = true
                i += 2
            } else if lead == 0xD1 {
                guard next >= 0x80, next <= 0x8F else { return -1 }
                hasCyrillic = true
                i += 2
            } else {
                return -1
            }
        }
        if !hasCyrillic { return 1 }
        return bytes[0] >= 0x80 && !hasKelvinLetter ? 2 : -1
    }

    @available(macOS 26, *)
    private static func fastLowerMatch(_ text: String, _ part: String, characterIndex: Bool) -> Int? {
        #if compiler(>=6.3)
        let query = part.utf8Span
        let input = text.utf8Span
        let needle = query.span
        let bytes = input.span
        let knownASCII = input.isKnownASCII
        #else
        let needle = part.utf8.span
        let bytes = text.utf8.span
        let knownASCII = false
        #endif
        let match: Int?
        switch classifyLowerNeedle(needle) {
        case 1:
            if knownASCII && (!characterIndex || isPlain(bytes)) {
                return findLowerASCII(bytes, needle, knownASCII: true) ?? -1
            }
            match = findLowerASCII(bytes, needle, knownASCII: knownASCII)
        case 2:
            if knownASCII { return -1 }
            match = findLowerCyrillic(bytes, needle)
        default:
            return nil
        }
        guard let at = match else { return -1 }
        guard at >= 0, isBoundary(bytes, before: at), isBoundary(bytes, after: at + needle.count) else { return nil }
        guard characterIndex else { return at }
        let idx = text.utf8.index(text.utf8.startIndex, offsetBy: at)
        guard wholeMatch(in: text, at: idx, length: needle.count) else { return nil }
        return text.distance(from: text.startIndex, to: idx)
    }

    static func containsLower(_ text: String, _ part: String) -> Bool {
        if part.isEmpty { return true }
        if #available(macOS 26, *), let result = fastLowerMatch(text, part, characterIndex: false) { return result >= 0 }
        guard case let .string(lowered) = lower(.string(text)) else { return false }
        return contains(lowered, part)
    }

    static func indexOfLower(_ text: String, _ part: String) -> Int {
        if part.isEmpty { return 0 }
        if #available(macOS 26, *), let result = fastLowerMatch(text, part, characterIndex: true) { return result }
        guard case let .string(lowered) = lower(.string(text)) else { return -1 }
        return VM.characterIndex(of: part, in: lowered, from: 0)
    }

    @available(macOS 26, *)
    private static func simpleUTF8Bounds(_ bytes: Span<UInt8>, from: Int, to: Int?) -> (start: Int, end: Int, exactEnd: Bool)? {
        let total = bytes.count
        let targetEnd = to.map { Swift.max(from, $0) }
        var i = 0
        var charIndex = 0
        var startByte = -1
        var endByte = -1
        if from == 0 { startByte = 0 }
        if let targetEnd, targetEnd == 0 { endByte = 0 }
        while i < total {
            let b = bytes[i]
            let step: Int
            if b < 0x80 {
                if b == 13 { return nil }
                step = 1
            } else if b == 0xC2 || b == 0xC3 || b == 0xD0 || b == 0xD1, i + 1 < total {
                let next = bytes[i + 1]
                if next < 0x80 || next >= 0xC0 { return nil }
                step = 2
            } else if b == 0xE2, i + 2 < total, bytes[i + 1] == 0x80 {
                let b2 = bytes[i + 2]
                if b2 < 0x90 || b2 > 0xA7 { return nil }
                step = 3
            } else {
                return nil
            }
            if endByte >= 0 {
                return (startByte, endByte, true)
            }
            i += step
            charIndex += 1
            if startByte < 0, charIndex == from { startByte = i }
            if let targetEnd, endByte < 0, charIndex == targetEnd { endByte = i }
        }
        if startByte < 0 { return (total, total, false) }
        return (startByte, endByte >= 0 ? endByte : total, endByte >= 0)
    }

    static func substring(_ text: String, from: Int, to: Int?) -> String {
        var hint: (text: String, pos: Int, byte: Int)? = nil
        return substring(text, from: from, to: to, hint: &hint)
    }

    static func substring(_ text: String, from: Int, to: Int?, hint: inout (text: String, pos: Int, byte: Int)?) -> String {
        let from = Swift.max(0, from)
        let bytes = text.utf8
        if from == 0, to == 1 {
            var iterator = bytes.makeIterator()
            if let first = iterator.next(), first < 0x80, first != 13 {
                if let second = iterator.next() {
                    if second < 0x80 { return String(UnicodeScalar(first)) }
                } else {
                    return text
                }
            }
        }
        if #available(macOS 26, *) {
            #if compiler(>=6.3)
            let utf8Span = text.utf8Span
            let span = utf8Span.span
            if utf8Span.isKnownASCII {
                let count = span.count
                guard from < count else { return "" }
                let stop = to.map { Swift.min(count, Swift.max(from, $0)) } ?? count
                if stop == from { return "" }
                var hasCR = false
                let checkEnd = Swift.min(count, stop + 1)
                for i in 0 ..< checkEnd {
                    if span[i] == 13 {
                        hasCR = true
                        break
                    }
                }
                if !hasCR {
                    if from == 0, stop == count { return text }
                    let start = bytes.index(bytes.startIndex, offsetBy: from)
                    let end = bytes.index(start, offsetBy: stop - from)
                    return String(text[start..<end])
                }
            }
            #else
            let span = text.utf8.span
            #endif
            if let cached = hint, from >= cached.pos, cached.byte <= span.count, identical(cached.text, text) {
                let base = bytes.index(bytes.startIndex, offsetBy: cached.byte)
                let start: String.Index
                if from == cached.pos {
                    start = base
                } else {
                    guard let s = text.index(base, offsetBy: from - cached.pos, limitedBy: text.endIndex) else { return "" }
                    start = s
                }
                guard let to else {
                    if from > cached.pos { hint = (text, from, bytes.distance(from: bytes.startIndex, to: start)) }
                    return String(text[start...])
                }
                if to <= from { return "" }
                if let end = text.index(start, offsetBy: to - from, limitedBy: text.endIndex) {
                    hint = (text, to, bytes.distance(from: bytes.startIndex, to: end))
                    return String(text[start..<end])
                }
                return String(text[start...])
            }
            if let bounds = simpleUTF8Bounds(span, from: from, to: to) {
                if bounds.start >= bounds.end { return "" }
                if let to, bounds.exactEnd { hint = (text, Swift.max(from, to), bounds.end) }
                if bounds.start == 0, bounds.end == span.count { return text }
                let start = bytes.index(bytes.startIndex, offsetBy: bounds.start)
                let end = bytes.index(start, offsetBy: bounds.end - bounds.start)
                return String(text[start..<end])
            }
        } else if isPlain(text) {
            let count = bytes.count
            guard from < count else { return "" }
            let stop = to.map { Swift.min(count, Swift.max(from, $0)) } ?? count
            if stop == from { return "" }
            if from == 0, stop == count { return text }
            let start = bytes.index(bytes.startIndex, offsetBy: from)
            let end = bytes.index(start, offsetBy: stop - from)
            return String(text[start..<end])
        }
        let start: String.Index
        if let cached = hint, from >= cached.pos, cached.byte <= bytes.count, identical(cached.text, text) {
            let base = bytes.index(bytes.startIndex, offsetBy: cached.byte)
            if from == cached.pos {
                start = base
            } else {
                guard let s = text.index(base, offsetBy: from - cached.pos, limitedBy: text.endIndex) else { return "" }
                start = s
            }
        } else {
            guard let s = text.index(text.startIndex, offsetBy: from, limitedBy: text.endIndex) else { return "" }
            start = s
        }
        guard let to else {
            if from > 0 { hint = (text, from, bytes.distance(from: bytes.startIndex, to: start)) }
            return String(text[start...])
        }
        let length = Swift.max(from, to) - from
        if length == 0 { return "" }
        if let end = text.index(start, offsetBy: length, limitedBy: text.endIndex) {
            hint = (text, from + length, bytes.distance(from: bytes.startIndex, to: end))
            return String(text[start..<end])
        }
        return String(text[start...])
    }

    static func search(_ text: String.UTF8View, _ part: String.UTF8View) -> Bool {
        find(text, part) != nil
    }

    static func find(_ text: String.UTF8View, _ part: String.UTF8View) -> String.Index? {
        let length = part.count
        let total = text.count
        guard length <= total, let first = part.first else { return length == 0 ? text.startIndex : nil }
        let rest = part.index(after: part.startIndex)
        var left = total - length
        var i = text.startIndex
        var remaining = total <= Int.max / 2 ? max(total * 2, 256) : Int.max
        while true {
            if text[i] == first {
                var a = text.index(after: i)
                var b = rest
                var matched = 1
                while b != part.endIndex, text[a] == part[b] {
                    a = text.index(after: a)
                    b = part.index(after: b)
                    matched += 1
                }
                if b == part.endIndex { return i }
                remaining -= matched
                if remaining < 0 {
                    guard left > 0 else { return nil }
                    let next = text.index(after: i)
                    let offset = VM.patternIndex(of: Array(part), in: text[next...], from: 0)
                    return offset < 0 ? nil : text.index(next, offsetBy: offset)
                }
            }
            if left == 0 { return nil }
            left -= 1
            i = text.index(after: i)
        }
    }

    @inline(__always)
    static func space(_ byte: UInt8) -> Bool { byte == 32 || (byte >= 9 && byte <= 13) }

    static func whitespaceTrimmed(_ text: String) -> String {
        var slice = text[...]
        while slice.first?.isWhitespace == true { slice = slice.dropFirst() }
        while slice.last?.isWhitespace == true { slice = slice.dropLast() }
        return String(slice)
    }

    static func trim(_ value: Value) -> Value {
        guard case let .string(text) = value else { return VM.string(whitespaceTrimmed(value.text)) }
        let bytes = text.utf8
        guard let first = bytes.first, let last = bytes.last else { return value }
        if first > 32, first < 0x7F, last > 32, last < 0x7F { return same(value, text) }
        if isASCII(text) {
            var lo = bytes.startIndex
            var hi = bytes.endIndex
            while lo != hi, space(bytes[lo]) { lo = bytes.index(after: lo) }
            while hi != lo {
                let before = bytes.index(before: hi)
                guard space(bytes[before]) else { break }
                hi = before
            }
            if lo == bytes.startIndex, hi == bytes.endIndex { return same(value, text) }
            return VM.string(String(text[lo..<hi]))
        }
        let scalars = text.unicodeScalars
        var lo = scalars.startIndex
        var hi = scalars.endIndex
        guard let start = scalars.first else { return same(value, text) }
        if whitespaceScalar(start.value) {
            while lo < hi, whitespaceScalar(scalars[lo].value) {
                var end = scalars.index(after: lo)
                while end < hi, joins(scalars[scalars.index(before: end)], scalars[end]) { end = scalars.index(after: end) }
                lo = end
            }
        }
        while hi > lo {
            var begin = scalars.index(before: hi)
            while begin > lo, joins(scalars[scalars.index(before: begin)], scalars[begin]) { begin = scalars.index(before: begin) }
            guard whitespaceScalar(scalars[begin].value) else { break }
            hi = begin
        }
        if lo == scalars.startIndex, hi == scalars.endIndex { return same(value, text) }
        if hi < lo { hi = lo }
        return VM.string(String(text[lo..<hi]))
    }

    private static func whitespaceScalar(_ value: UInt32) -> Bool {
        (value >= 9 && value <= 13) || value == 32 || value == 0x85 || value == 0xA0 || value == 0x1680 || (value >= 0x2000 && value <= 0x200A) || value == 0x2028 || value == 0x2029 || value == 0x202F || value == 0x205F || value == 0x3000
    }

    @inline(__always)
    private static func joins(_ first: Unicode.Scalar, _ second: Unicode.Scalar) -> Bool {
        if first.value < 0x80, second.value < 0x80 { return first.value == 13 && second.value == 10 }
        var text = ""
        text.unicodeScalars.append(first)
        text.unicodeScalars.append(second)
        return text.count == 1
    }
}

enum LoomLinkDetector {
    #if canImport(ObjectiveC)
    static let dataDetector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
    #endif
    static let tonRegex = try? NSRegularExpression(pattern: #"(?<![a-zA-Z0-9.-])(?>[a-zA-Z0-9.-]*?\b)([a-zA-Z0-9.-]+\.(?i:ton)\b)"#)
    static let tonConnectRegex = try? NSRegularExpression(pattern: #"\b(?i:tg|tc)://\?[^\s]*[^\s.,;:!?)\]"'>]"#)
    static let allowedSchemes: Set<String> = ["http", "https", "ftp", "tg", "mailto"]
    static let alphanumeric = CharacterSet.alphanumerics

    static func isAlphanumeric(_ units: [UInt16], at index: Int) -> Bool {
        switch units[index] {
        case 48 ... 57, 65 ... 90, 97 ... 122, 0xC0 ... 0xD6, 0xD8 ... 0xF6, 0xF8 ... 0x24F, 0x400 ... 0x481, 0x48A ... 0x52F: return true
        case 0 ..< 0x80: return false
        default: return alphanumeric.contains(scalar(units, at: index))
        }
    }

    static func scalar(_ units: [UInt16], at index: Int) -> UnicodeScalar {
        let unit = units[index]
        guard UTF16.isSurrogate(unit) else { return UnicodeScalar(unit) ?? "\u{FFFD}" }
        guard UTF16.isLeadSurrogate(unit), index + 1 < units.count, UTF16.isTrailSurrogate(units[index + 1]) else { return "\u{FFFD}" }
        return UTF16.decode(UTF16.EncodedScalar([unit, units[index + 1]]))
    }

    static func isMark(_ scalar: UnicodeScalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .nonspacingMark, .spacingMark, .enclosingMark: return true
        default: return false
        }
    }

    static func mayHoldTonDomain(_ units: [UInt16]) -> Bool {
        guard units.count > 3 else { return false }
        for index in 0 ..< units.count - 3 where units[index] == 46 {
            if units[index + 1] | 32 == 116, units[index + 2] | 32 == 111, units[index + 3] | 32 == 110 { return true }
        }
        return false
    }

    static func mayHoldTonConnectLink(_ units: [UInt16]) -> Bool {
        guard units.count > 3 else { return false }
        for index in 0 ..< units.count - 3 where units[index] == 58 {
            if units[index + 1] == 47, units[index + 2] == 47, units[index + 3] == 63 { return true }
        }
        return false
    }

    static func mayHoldLink(_ bytes: [UInt8], mentions: Bool, hashtags: Bool, commands: Bool) -> Bool {
        var digitsInRow = 0
        var schemeSequence = 0
        var dotSequence = 0
        var lastChar: UInt8 = 0
        for c in bytes {
            if c > 64 {
                if lastChar == 46, dotSequence == 1 { return true }
                dotSequence = 0
                lastChar = c
                continue
            }
            if mentions && c == 64 { return true }
            if hashtags && c == 35 { return true }
            if c >= 48 && c <= 57 {
                digitsInRow += 1
                if digitsInRow >= 6 { return true }
                schemeSequence = 0
                dotSequence = 0
            } else if !(c != 32 && digitsInRow > 0) {
                digitsInRow = 0
            }
            if c == 58 {
                schemeSequence = 1
            } else if c == 47 {
                if commands || schemeSequence == 2 { return true }
                schemeSequence = schemeSequence == 1 ? 2 : 0
            } else if c == 46 {
                dotSequence = (dotSequence == 0 && lastChar != 32) ? 1 : 0
            } else if c != 32 && lastChar == 46 && dotSequence == 1 {
                return true
            } else {
                dotSequence = 0
            }
            lastChar = c
        }
        return false
    }

    static func rawRanges(in text: String, _ utf16: [UInt16], mentions: Bool, hashtags: Bool, commands: Bool, dotInMention: Bool) -> [NSRange] {
        let length = utf16.count
        var results: [NSRange] = []
        let full = NSRange(location: 0, length: length)
        #if canImport(ObjectiveC)
        dataDetector?.enumerateMatches(in: text, options: [], range: full) { match, _, _ in
            guard let match else { return }
            let scheme = match.url?.scheme?.lowercased()
            if (match.resultType == .link || match.resultType == .phoneNumber),
               scheme == nil || allowedSchemes.contains(scheme!) {
                results.append(match.range)
            }
        }
        #else
        results.append(contentsOf: LoomLinkScanner.ranges(in: utf16))
        #endif
        let connectRanges = mayHoldTonConnectLink(utf16) ? tonConnectRegex?.matches(in: text, options: [], range: full).map(\.range) ?? [] : []
        var connectCoverage = IndexSet()
        if !connectRanges.isEmpty {
            let detectedCoverage = results.reduce(into: IndexSet()) { coverage, range in
                coverage.insert(integersIn: range.location ..< range.upperBound)
            }
            for range in connectRanges {
                let span = range.location ..< range.upperBound
                if !detectedCoverage.intersects(integersIn: span), LoomLinkScanner.hasCompleteLinkTail(utf16, in: span) {
                    connectCoverage.insert(integersIn: span)
                }
            }
        }
        if mayHoldTonDomain(utf16) {
            tonRegex?.enumerateMatches(in: text, options: [], range: full) { match, _, _ in
                if let range = match?.range(at: 1), !connectCoverage.contains(integersIn: range.location ..< range.upperBound) {
                    results.append(range)
                }
            }
        }
        results.append(contentsOf: connectRanges)
        if mentions || hashtags || commands {
            var mentionStart = -1
            var hashtagStart = -1
            var commandStart = -1
            var previous: UInt16 = 0
            var i = 0
            while i < length {
                let c = utf16[i]
                if (mentions || hashtags) && commandStart == -1 {
                    if mentionStart != -1 {
                        let ok = (c >= 48 && c <= 57) || (c >= 97 && c <= 122) || (c >= 65 && c <= 90) || c == 95 || (dotInMention && c == 46)
                        if !ok {
                            if i > mentionStart + 1 {
                                let startChar = utf16[mentionStart + 1]
                                if i - mentionStart > 1 && !(startChar >= 48 && startChar <= 57) {
                                    results.append(NSRange(location: mentionStart, length: i - mentionStart))
                                }
                            }
                            mentionStart = -1
                        }
                    } else if hashtagStart != -1 {
                        if c != 95, !isAlphanumeric(utf16, at: i) || i == hashtagStart + 1 && isMark(scalar(utf16, at: i)) {
                            if i > hashtagStart + 1 {
                                results.append(NSRange(location: hashtagStart, length: i - hashtagStart))
                            }
                            hashtagStart = -1
                        }
                    }
                    if mentions && c == 64 { mentionStart = i }
                    else if hashtags && c == 35 { hashtagStart = i }
                }
                if commands && mentionStart == -1 && hashtagStart == -1 {
                    if commandStart != -1 && c != 64 && c != 95 && !isAlphanumeric(utf16, at: i) {
                        if i - commandStart > 1 {
                            results.append(NSRange(location: commandStart, length: i - commandStart))
                        }
                        commandStart = -1
                    } else if c == 47 && (previous == 0 || previous == 32 || previous == 10 || previous == 9) {
                        commandStart = i
                    }
                }
                previous = c
                i += UTF16.isLeadSurrogate(c) && i + 1 < length ? 2 : 1
            }
            if mentionStart != -1 && mentionStart + 1 < length {
                let startChar = utf16[mentionStart + 1]
                if length - mentionStart > 1 && !(startChar >= 48 && startChar <= 57) {
                    results.append(NSRange(location: mentionStart, length: length - mentionStart))
                }
            }
            if hashtagStart != -1 && hashtagStart + 1 < length {
                results.append(NSRange(location: hashtagStart, length: length - hashtagStart))
            }
            if commandStart != -1 && commandStart + 1 < length {
                results.append(NSRange(location: commandStart, length: length - commandStart))
            }
        }
        return results
    }
}

public func detectedTextLinks(in text: String, mentions: Bool = false, hashtags: Bool = false, commands: Bool = false, dotInMention: Bool = false) -> [(text: String, range: NSRange)] {
    let bytes = Array(text.utf8)
    guard LoomLinkDetector.mayHoldLink(bytes, mentions: mentions, hashtags: hashtags, commands: commands) else { return [] }
    let units = bytes.allSatisfy { $0 < 0x80 } ? bytes.map(UInt16.init) : Array(text.utf16)
    let raw = LoomLinkDetector.rawRanges(in: text, units, mentions: mentions, hashtags: hashtags, commands: commands, dotInMention: dotInMention)
    guard !raw.isEmpty else { return [] }
    let view = text.utf16
    var place = (offset: 0, index: view.startIndex)
    var isTaken = [Bool](repeating: false, count: units.count)
    return raw.compactMap { range in
        guard range.location >= 0, range.length >= 0,
              range.location <= units.count, range.length <= units.count - range.location else { return nil }
        let span = range.location ..< range.upperBound
        for index in span where isTaken[index] { return nil }
        for index in span { isTaken[index] = true }
        let start = view.index(place.index, offsetBy: span.lowerBound - place.offset)
        place = (span.upperBound, view.index(start, offsetBy: span.count))
        return (String(text[start ..< place.index]), range)
    }
}

public func textLinkRuns(in text: String) -> [(text: String, linked: Bool)] {
    let source = text as NSString
    var runs: [(String, Bool)] = []
    var start = 0
    for link in detectedTextLinks(in: text).sorted(by: { $0.range.location < $1.range.location }) where link.range.length > 0 {
        if start < link.range.location {
            runs.append((source.substring(with: NSRange(location: start, length: link.range.location - start)), false))
        }
        runs.append((link.text, true))
        start = NSMaxRange(link.range)
    }
    if start < source.length {
        runs.append((source.substring(from: start), false))
    }
    return runs
}

public struct LoomTextEdits {
    public var text: String { String(utf16Units: units[...]) }
    public let ranges: [NSRange?]
    fileprivate let units: [UInt16]

    public init?(_ text: String, marks: [(range: NSRange, replacement: String?)]) {
        guard text.utf8.count <= VM.stringLimit, marks.count <= VM.collectionLimit else { return nil }
        var replacements: [UInt8] = []
        let input = marks.map { mark -> LoomTextEditMark in
            guard let replacement = mark.replacement else {
                return LoomTextEditMark(offset: Int64(mark.range.location), length: Int64(mark.range.length), replacement_start: 1, replacement_end: 0)
            }
            let start = replacements.count
            replacements.append(contentsOf: replacement.utf8)
            return LoomTextEditMark(offset: Int64(mark.range.location), length: Int64(mark.range.length), replacement_start: start, replacement_end: replacements.count)
        }
        let answer = loom_text_edits(text, text.utf8.count, input, input.count, replacements, replacements.count)
        guard let result = try? answer.numbers(), let count = result.first,
              result.count == 1 + Int(count) + 2 * marks.count else { return nil }
        units = result[1..<(1 + Int(count))].map(UInt16.init)
        ranges = stride(from: 1 + Int(count), to: result.count, by: 2).map { i in
            let start = result[i], end = result[i + 1]
            return start == UInt32.max ? nil : NSRange(location: Int(start), length: Int(end - start))
        }
    }
}

extension VM {
    private static let markRangeKeys: Set<String> = ["offset", "length", "text", "replacement"]

    static func textRuns(_ text: String, marks: [Value], base: LoomRecord?) -> Value {
        var fields: [LoomRecord] = []
        var edits: [(range: NSRange, replacement: String?)] = []
        for mark in marks.prefix(collectionLimit) {
            guard case let .record(record) = mark, let offset = record["offset"]?.asInt, let count = record["length"]?.asInt else { continue }
            fields.append(record)
            edits.append((NSRange(location: offset, length: count), record["replacement"]?.asString))
        }
        guard let resolved = LoomTextEdits(text, marks: edits) else { return .null }
        let units = resolved.units
        guard !units.isEmpty else { return .list([]) }
        var ranges: [(start: Int, end: Int, fields: LoomRecord)] = []
        var cuts: Set<Int> = [0, units.count]
        for (range, record) in zip(resolved.ranges, fields) {
            guard let range else { continue }
            ranges.append((range.location, NSMaxRange(range), record))
            cuts.insert(range.location)
            cuts.insert(NSMaxRange(range))
        }
        var points = cuts.sorted()
        let mergedTail = points.count > LoomSpans.maxSpans + 1
        if mergedTail { points.removeSubrange(LoomSpans.maxSpans..<(points.count - 1)) }
        var spans: [Value] = []
        spans.reserveCapacity(points.count - 1)
        var initial = base?.dictionary ?? [:]
        if base != nil { for key in markRangeKeys { initial[key] = nil } }
        for (from, to) in zip(points, points.dropFirst()) {
            var span = initial
            for range in ranges where range.start <= from && to <= range.end {
                for (key, value) in range.fields where !markRangeKeys.contains(key) { span[key] = value }
            }
            if mergedTail, to == units.count, ranges.contains(where: { $0.end > from && $0.fields["spoiler"]?.isTruthy == true }) {
                span["spoiler"] = .bool(true)
            }
            span["text"] = .string(String(utf16Units: units[from..<to]))
            spans.append(.record(span))
        }
        return .list(spans)
    }
}

extension VM {
    static func characterIndex(of part: String, in text: String, from start: Int) -> Int {
        guard start >= 0 else { return -1 }
        if #available(macOS 26, *) {
            #if compiler(>=6.3)
            let query = part.utf8Span
            let input = text.utf8Span
            let needle = query.span
            let bytes = input.span
            #else
            let needle = part.utf8.span
            let bytes = text.utf8.span
            #endif
            if LoomText.isPlain(needle), LoomText.isPlain(bytes) {
                return LoomText.find(bytes, needle, from: start) ?? -1
            }
            let offset = start == 0 ? LoomText.find(bytes, needle) : nil
            if start == 0, LoomText.hasOneSpelling(needle) || LoomText.areComposed(part, text, before: offset) {
                guard let offset else { return -1 }
                let at = text.utf8.index(text.utf8.startIndex, offsetBy: offset)
                if LoomText.wholeMatch(in: text, at: at, length: needle.count) {
                    return text.distance(from: text.startIndex, to: at)
                }
            }
        } else {
            let isIndependentASCII: (UInt8) -> Bool = { $0 < 128 && $0 != UInt8(ascii: "\r") }
            let bytes = text.utf8
            let pattern = part.utf8
            if start == 0, LoomText.hasOneSpelling(pattern) {
                guard let at = LoomText.find(bytes, pattern) else { return -1 }
                if LoomText.wholeMatch(in: text, at: at, length: pattern.count) {
                    return text.distance(from: text.startIndex, to: at)
                }
            }
            if pattern.allSatisfy(isIndependentASCII), bytes.allSatisfy(isIndependentASCII) {
                guard start <= bytes.count else { return -1 }
                return patternIndex(of: Array(pattern), in: bytes.dropFirst(start), from: start)
            }
        }
        guard let startIndex = text.index(text.startIndex, offsetBy: start, limitedBy: text.endIndex) else { return -1 }
        return patternIndex(of: Array(part), in: text[startIndex...], from: start)
    }

    static func patternIndex<Text: Sequence>(of needle: [Text.Element], in text: Text, from start: Int) -> Int where Text.Element: Equatable {
        guard !needle.isEmpty else { return start }
        var failure = [Int](repeating: 0, count: needle.count)
        var k = 0
        for i in 1..<needle.count {
            while k > 0 && needle[i] != needle[k] { k = failure[k - 1] }
            if needle[i] == needle[k] { k += 1 }
            failure[i] = k
        }
        var matched = 0
        var index = start
        for element in text {
            while matched > 0 && element != needle[matched] { matched = failure[matched - 1] }
            if element == needle[matched] { matched += 1 }
            if matched == needle.count { return index - needle.count + 1 }
            index += 1
        }
        return -1
    }
}
