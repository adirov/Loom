import Foundation

enum TextMorphDiff {
    private static let tokenCells = 40_000
    private static let graphemeSpan = 48
    private static let maxBoundaryExpand = 16

    struct Grapheme {
        let location: Int
        let length: Int
        let unit: unichar?
        let kind: Kind
    }

    enum Kind {
        case word, space, mark
    }

    private struct Token {
        let first: Int
        let end: Int
        let hash: Int
        let text: String?
        let canBePlain: Bool

        var count: Int { end - first }
    }

    struct Window {
        let a: NSRange
        let b: NSRange
        var delta: Int { b.length - a.length }

        init(a: NSRange, b: NSRange) {
            self.a = a
            self.b = b
        }
    }

    static func isPlain(_ u: unichar) -> Bool {
        switch u {
        case 0x00...0x7E, 0xA0...0xAC, 0xAE...0x2FF, 0x370...0x3FF, 0x400...0x482, 0x48A...0x52F,
             0x2010...0x2027, 0x2030...0x205E, 0x20A0...0x20BF, 0x2116: return true
        default: return false
        }
    }

    private static let kinds: [Kind] = (0..<0x530).map { Unicode.Scalar($0).map(kind) ?? .mark }

    private static func kind(_ scalar: Unicode.Scalar) -> Kind {
        if CharacterSet.whitespacesAndNewlines.contains(scalar) { return .space }
        return CharacterSet.alphanumerics.contains(scalar) ? .word : .mark
    }

    private static func kind(_ unit: unichar) -> Kind {
        Int(unit) < kinds.count ? kinds[Int(unit)] : Unicode.Scalar(unit).map(kind) ?? .mark
    }

    static func kind(_ g: String) -> Kind {
        g.unicodeScalars.first.map(kind) ?? .space
    }

    struct Letters {
        private(set) var graphemes: [Grapheme] = []
        private let units: [unichar]
        private let base: Int

        init(_ s: NSString, in range: NSRange) {
            guard range.length > 0 else {
                units = []
                base = range.location
                return
            }
            base = max(0, range.location - 4)
            var units = [unichar](repeating: 0, count: min(s.length, NSMaxRange(range) + 1) - base)
            s.getCharacters(&units, range: NSRange(location: base, length: units.count))
            self.units = units
            graphemes.reserveCapacity(range.length)
            var i = range.location - base, isCut = isBoundary(i)
            let end = i + range.length
            while i < end {
                var j = i + 1, isNextCut = isBoundary(j)
                if isCut, isNextCut {
                    let unit = units[i]
                    graphemes.append(Grapheme(location: base + i, length: 1, unit: Self.hasTwin(unit) ? nil : unit, kind: kind(unit)))
                } else {
                    #if canImport(Darwin)
                    while j < end, !isNextCut {
                        j += 1
                        isNextCut = isBoundary(j)
                    }
                    for r in Self.composed(s, in: NSRange(location: base + i, length: j - i)) { append(r) }
                    #else
                    j = min(end, max(j, NSMaxRange(s.rangeOfComposedCharacterSequence(at: base + i)) - base))
                    isNextCut = isBoundary(j)
                    append(NSRange(location: base + i, length: j - i))
                    #endif
                }
                isCut = isNextCut
                i = j
            }
        }

        private static func hasTwin(_ unit: unichar) -> Bool { unit == 0x374 || unit == 0x37E || unit == 0x387 }

        #if canImport(Darwin)
        private static func composed(_ s: NSString, in range: NSRange) -> [NSRange] {
            var out: [NSRange] = []
            s.enumerateSubstrings(in: range, options: [.byComposedCharacterSequences, .substringNotRequired]) { _, r, _, _ in out.append(r) }
            return out
        }
        #endif

        private func isBoundary(_ k: Int) -> Bool {
            guard k == 0 || isPlain(units[k - 1]), k == units.count || isPlain(units[k]) else { return false }
            for unit in units[max(0, k - 4)..<k] where unit >= 0xF860 && unit <= 0xF86B { return false }
            return true
        }

        private mutating func append(_ r: NSRange) {
            graphemes.append(Grapheme(location: r.location, length: r.length, unit: nil, kind: TextMorphDiff.kind(text(r))))
        }

        private func text(_ r: NSRange) -> String {
            var text = String.UnicodeScalarView(), decoder = UTF16()
            var rest = units[(r.location - base)..<(NSMaxRange(r) - base)].makeIterator()
            while true {
                switch decoder.decode(&rest) {
                case .scalarValue(let scalar): text.append(scalar)
                case .error: text.append("\u{FFFD}")
                case .emptyInput: return String(text)
                }
            }
        }

        func text(_ graphemes: ArraySlice<Grapheme>) -> String {
            graphemes.reduce(into: "") { $0 += text(NSRange(location: $1.location, length: $1.length)) }
        }

        func utf8Count(_ grapheme: Grapheme) -> Int {
            guard let unit = grapheme.unit else { return text(NSRange(location: grapheme.location, length: grapheme.length)).utf8.count }
            return unit < 0x80 ? 1 : unit < 0x800 ? 2 : 3
        }

        func canBePlain(_ grapheme: Grapheme) -> Bool {
            units[(grapheme.location - base)..<(grapheme.location - base + grapheme.length)].allSatisfy { $0 < 0x2200 }
        }
    }

    static func isSpaceUnit(_ s: NSString, at index: Int) -> Bool {
        let c = s.character(at: index)
        if c < 0x80 {
            return c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D || c == 0x0B || c == 0x0C
        }
        let r = s.rangeOfComposedCharacterSequence(at: index)
        return kind(s.substring(with: r)) == .space
    }

    private struct Words {
        let letters: Letters
        private(set) var tokens: [Token] = []

        init(_ s: NSString, in range: NSRange) {
            letters = Letters(s, in: range)
            let graphemes = letters.graphemes
            var i = 0
            while i < graphemes.count {
                var end = i + 1
                if graphemes[i].kind == .word {
                    while end < graphemes.count, graphemes[end].kind == .word { end += 1 }
                }
                if graphemes[i].kind != .space { tokens.append(token(graphemes[i..<end])) }
                i = end
            }
        }

        private func token(_ graphemes: ArraySlice<Grapheme>) -> Token {
            var hash = 0, isPlain = true
            for grapheme in graphemes {
                hash = hash &* 1_000_003 &+ Int(grapheme.unit ?? 0)
                isPlain = isPlain && grapheme.unit != nil
            }
            return Token(first: graphemes.startIndex, end: graphemes.endIndex, hash: hash, text: isPlain ? nil : letters.text(graphemes),
                         canBePlain: isPlain || graphemes.allSatisfy(letters.canBePlain))
        }

        private func text(_ token: Token) -> String { token.text ?? letters.text(letters.graphemes[token.first..<token.end]) }

        func matches(_ i: Int, _ other: Words, _ j: Int) -> Bool {
            let a = tokens[i], b = other.tokens[j]
            if a.text != nil || b.text != nil {
                guard a.text != nil || b.canBePlain, b.text != nil || a.canBePlain else { return false }
                return text(a) == other.text(b)
            }
            guard a.hash == b.hash, a.count == b.count else { return false }
            for k in 0..<a.count where letters.graphemes[a.first + k].unit != other.letters.graphemes[b.first + k].unit { return false }
            return true
        }
    }

    private struct LetterNames {
        private var names: [String: Int] = [:]

        mutating func name(_ i: Int, of letters: Letters) -> Int {
            if let unit = letters.graphemes[i].unit { return Int(unit) }
            let text = letters.text(letters.graphemes[i...i])
            if let name = names[text] { return name }
            var name = 0x10000 + names.count
            if letters.canBePlain(letters.graphemes[i]) {
                let composed = text.precomposedStringWithCanonicalMapping.utf16
                if composed.count == 1, let unit = composed.first, isPlain(unit) { name = Int(unit) }
            }
            names[text] = name
            return name
        }
    }

    private static func isWordUnit(_ c: unichar) -> Bool {
        (48...57).contains(c) || (65...90).contains(c) || (97...122).contains(c)
    }

    static func window(_ a: NSString, _ b: NSString, expandToSpace: Bool = false) -> Window {
        let lenA = a.length, lenB = b.length
        let minLen = min(lenA, lenB)
        let chunk = min(256, minLen)
        var pa = [unichar](repeating: 0, count: chunk)
        var pb = [unichar](repeating: 0, count: chunk)
        func plainBreak(_ count: Int, at i: Int, preceding: Bool) -> Bool {
            guard i >= 5, i + 1 < count else { return false }
            let c = pa[preceding ? i - 1 : i]
            guard c == 32 || (!expandToSpace && !Self.isWordUnit(c)) else { return false }
            for j in (i - 5)...(i + 1) where pa[j] &- 32 > 94 || pb[j] &- 32 > 94 { return false }
            return true
        }
        var prefixBreak = false
        var suffixBreak = false
        var prefix = 0
        while prefix < minLen {
            let n = min(chunk, minLen - prefix)
            let range = NSRange(location: prefix, length: n)
            a.getCharacters(&pa, range: range)
            b.getCharacters(&pb, range: range)
            if pa == pb { prefix += n; continue }
            var k = 0
            while k < n, pa[k] == pb[k] { k += 1 }
            prefix += k
            if k < n {
                prefixBreak = plainBreak(n, at: k, preceding: true)
                break
            }
        }
        if prefix == lenA && prefix == lenB {
            return Window(a: NSRange(location: lenA, length: 0), b: NSRange(location: lenB, length: 0))
        }
        let maxSuffix = minLen - prefix
        var suffix = 0
        while suffix < maxSuffix {
            let n = min(chunk, maxSuffix - suffix)
            a.getCharacters(&pa, range: NSRange(location: lenA - suffix - n, length: n))
            b.getCharacters(&pb, range: NSRange(location: lenB - suffix - n, length: n))
            if pa == pb { suffix += n; continue }
            var k = n
            while k > 0, pa[k - 1] == pb[k - 1] { k -= 1 }
            suffix += n - k
            if k > 0 {
                suffixBreak = plainBreak(n, at: k, preceding: false)
                break
            }
        }
        var start = prefix
        var endA = lenA - suffix
        var endB = lenB - suffix
        func cluster(_ s: NSString, _ index: Int) -> NSRange {
            let lo = max(0, index - 4), hi = min(s.length, index + 2)
            for i in lo..<hi {
                let c = s.character(at: i)
                if c < 32 || !isPlain(c) { return s.rangeOfComposedCharacterSequence(at: index) }
            }
            return NSRange(location: index, length: 1)
        }
        while !prefixBreak && start > 0 {
            var next = start
            if start < lenA { next = min(next, cluster(a, start).location) }
            if start < lenB { next = min(next, cluster(b, start).location) }
            let prevA = cluster(a, start - 1)
            if NSMaxRange(prevA) > start { next = min(next, prevA.location) }
            let prevB = cluster(b, start - 1)
            if NSMaxRange(prevB) > start { next = min(next, prevB.location) }
            if next == start { break }
            start = next
        }
        while !suffixBreak && endA < lenA && endB < lenB {
            var step = 0
            let ra = cluster(a, endA)
            if ra.location < endA { step = max(step, NSMaxRange(ra) - endA) }
            let rb = cluster(b, endB)
            if rb.location < endB { step = max(step, NSMaxRange(rb) - endB) }
            if endA > start {
                let pa = cluster(a, endA - 1)
                if NSMaxRange(pa) > endA { step = max(step, NSMaxRange(pa) - endA) }
            }
            if endB > start {
                let pb = cluster(b, endB - 1)
                if NSMaxRange(pb) > endB { step = max(step, NSMaxRange(pb) - endB) }
            }
            if step == 0 { break }
            let clamped = min(step, min(lenA - endA, lenB - endB))
            if clamped == 0 { break }
            endA += clamped
            endB += clamped
        }
        func belongs(_ s: NSString, range: NSRange) -> Bool {
            let k = range.length == 1 ? kind(s.character(at: range.location)) : kind(s.substring(with: range))
            return expandToSpace ? k != .space : k == .word
        }
        if !prefixBreak && start > 0 {
            let prev = cluster(a, start - 1)
            if belongs(a, range: prev) {
                let touchA = start < lenA && belongs(a, range: cluster(a, start))
                let touchB = start < lenB && belongs(b, range: cluster(b, start))
                if touchA || touchB {
                    var steps = 0
                    while start > 0, steps < maxBoundaryExpand {
                        let r = cluster(a, start - 1)
                        guard belongs(a, range: r) else { break }
                        start = r.location
                        steps += 1
                    }
                }
            }
        }
        if !suffixBreak && endA < lenA && endB < lenB {
            let next = cluster(a, endA)
            if belongs(a, range: next) {
                let touchA = endA > start && belongs(a, range: cluster(a, endA - 1))
                let touchB = endB > start && belongs(b, range: cluster(b, endB - 1))
                if touchA || touchB {
                    var steps = 0
                    while endA < lenA && endB < lenB, steps < maxBoundaryExpand {
                        let r = cluster(a, endA)
                        guard belongs(a, range: r) else { break }
                        let step = min(r.length, min(lenA - endA, lenB - endB))
                        guard step > 0 else { break }
                        endA += step
                        endB += step
                        steps += 1
                    }
                }
            }
        }
        return Window(a: NSRange(location: start, length: endA - start), b: NSRange(location: start, length: endB - start))
    }

    private static func lcs(_ countA: Int, _ countB: Int, _ matches: (Int, Int) -> Bool) -> [(Int, Int)] {
        var head = 0
        while head < countA, head < countB, matches(head, head) { head += 1 }
        var tail = 0
        while tail < countA - head, tail < countB - head, matches(countA - 1 - tail, countB - 1 - tail) { tail += 1 }
        var out: [(Int, Int)] = (0..<head).map { ($0, $0) }
        let n = countA - head - tail, m = countB - head - tail
        if n > 0, m > 0 {
            let w = m + 1
            var t = [Int32](repeating: 0, count: (n + 1) * w), same = [Bool](repeating: false, count: n * w)
            for i in stride(from: n - 1, through: 0, by: -1) {
                for j in stride(from: m - 1, through: 0, by: -1) {
                    if matches(head + i, head + j) {
                        same[i * w + j] = true
                        t[i * w + j] = t[(i + 1) * w + j + 1] + 1
                    } else {
                        t[i * w + j] = max(t[(i + 1) * w + j], t[i * w + j + 1])
                    }
                }
            }
            var i = 0, j = 0
            while i < n, j < m {
                if same[i * w + j] {
                    out.append((head + i, head + j))
                    i += 1
                    j += 1
                } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                    i += 1
                } else {
                    j += 1
                }
            }
        }
        for k in 0..<tail { out.append((countA - tail + k, countB - tail + k)) }
        return out
    }

    static func pairs(in a: NSString, _ b: NSString, rangeA: NSRange, rangeB: NSRange, into result: inout [Int: Int]) {
        guard rangeA.length > 0, rangeB.length > 0 else { return }
        let wa = Words(a, in: rangeA), wb = Words(b, in: rangeB)
        let ta = wa.tokens, tb = wb.tokens
        let ga = wa.letters.graphemes, gb = wb.letters.graphemes
        func pair(_ i: Int, _ j: Int) {
            for k in 0..<min(ta[i].count, tb[j].count) { result[ga[ta[i].first + k].location] = gb[tb[j].first + k].location }
        }
        var head = 0
        while head < ta.count, head < tb.count, wa.matches(head, wb, head) {
            pair(head, head)
            head += 1
        }
        var tail = 0
        while tail < ta.count - head, tail < tb.count - head, wa.matches(ta.count - 1 - tail, wb, tb.count - 1 - tail) { tail += 1 }
        let midEndA = ta.count - tail, midEndB = tb.count - tail
        var names = LetterNames()
        func gap(_ ra: Range<Int>, _ rb: Range<Int>) {
            guard !ra.isEmpty, !rb.isEmpty else { return }
            let xa = ra.flatMap { ta[$0].first..<ta[$0].end }, xb = rb.flatMap { tb[$0].first..<tb[$0].end }
            guard xa.count <= graphemeSpan, xb.count <= graphemeSpan else { return }
            let na = xa.map { names.name($0, of: wa.letters) }, nb = xb.map { names.name($0, of: wb.letters) }
            let m = lcs(na.count, nb.count) { na[$0] == nb[$1] }
            guard m.count * 2 >= max(xa.count, xb.count) else { return }
            for (i, j) in m { result[ga[xa[i]].location] = gb[xb[j]].location }
        }
        var pa = head, pb = head
        let countA = midEndA - head, countB = midEndB - head
        if countA > 0, countB > 0, countA * countB <= tokenCells {
            for (i, j) in lcs(countA, countB, { wa.matches(head + $0, wb, head + $1) }) {
                gap(pa..<(head + i), pb..<(head + j))
                pair(head + i, head + j)
                pa = head + i + 1
                pb = head + j + 1
            }
        }
        gap(pa..<midEndA, pb..<midEndB)
        for t in 0..<tail { pair(midEndA + t, midEndB + t) }
    }

    static func pairs(_ a: NSString, _ b: NSString) -> [Int: Int] {
        let w = window(a, b, expandToSpace: false)
        var result: [Int: Int] = [:]
        result.reserveCapacity(min(a.length, b.length))
        func pairUnchanged(_ range: NSRange, shift: Int) {
            for grapheme in Letters(a, in: range).graphemes where grapheme.kind != .space { result[grapheme.location] = grapheme.location + shift }
        }
        pairUnchanged(NSRange(location: 0, length: w.a.location), shift: 0)
        pairs(in: a, b, rangeA: w.a, rangeB: w.b, into: &result)
        let tailA = NSMaxRange(w.a)
        pairUnchanged(NSRange(location: tailA, length: a.length - tailA), shift: w.delta)
        return result
    }
}

struct NewLetters {
    struct Letter: Hashable { let bytes: Range<Int>, units: Range<Int> }
    static func letters(of string: String) -> [Letter] { letters(of: string, in: 0..<string.utf16.count, from: 0) }

    static func letters(of string: String, in units: Range<Int>, from byte: Int) -> [Letter] {
        var bytes = byte
        let source = TextMorphDiff.Letters(string as NSString, in: NSRange(units))
        return source.graphemes.compactMap { grapheme in
            let start = bytes
            bytes += source.utf8Count(grapheme)
            return grapheme.kind == .space ? nil : Letter(bytes: start..<bytes, units: grapheme.location..<grapheme.location + grapheme.length)
        }
    }

}
