import Foundation

package enum TextMorphDiff {
    static let tokenCells = 40_000
    static let graphemeSpan = 48
    private static let maxBoundaryExpand = 16

    struct Grapheme {
        let location: Int
        let text: String
        let kind: Kind
    }

    package enum Kind {
        case word, space, mark
    }

    struct Token {
        let first: Int
        let end: Int
        let text: String
    }

    package struct Window {
        package let a: NSRange
        package let b: NSRange
        package var delta: Int { b.length - a.length }

        package init(a: NSRange, b: NSRange) {
            self.a = a
            self.b = b
        }
    }

    static func graphemes(_ s: NSString) -> [Grapheme] {
        graphemes(s, in: NSRange(location: 0, length: s.length))
    }

    static func graphemes(_ s: NSString, in range: NSRange) -> [Grapheme] {
        guard range.length > 0 else { return [] }
        var out: [Grapheme] = []
        out.reserveCapacity(range.length)
        clusters(s, in: range) { text, r in
            out.append(Grapheme(location: r.location, text: text, kind: kind(text)))
        }
        return out
    }

    package static func isPlain(_ u: unichar) -> Bool {
        switch u {
        case 0x00...0x7E, 0xA0...0xAC, 0xAE...0x2FF, 0x370...0x3FF, 0x400...0x482, 0x48A...0x52F,
             0x2010...0x2027, 0x2030...0x205E, 0x20A0...0x20BF, 0x2116: return true
        default: return false
        }
    }

    package static func clusters(_ s: NSString, in range: NSRange, _ body: (String, NSRange) -> Void) {
        clusters(s, in: range, plain: { body(String(Character($0)), NSRange(location: $1, length: 1)) }, other: body)
    }

    private static func isHint(_ u: unichar) -> Bool { u >= 0xF860 && u <= 0xF86B }

    @inline(__always)
    private static func clusters(_ s: NSString, in range: NSRange, plain: (Unicode.Scalar, Int) -> Void, other: (String, NSRange) -> Void) {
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
                plain(scalar, range.location + i)
                i += 1
                continue
            }
            #if canImport(Darwin)
            var j = i + 1
            while j < n, !boundary(j) { j += 1 }
            withoutActuallyEscaping(other) { other in
                s.enumerateSubstrings(in: NSRange(location: range.location + i, length: j - i), options: .byComposedCharacterSequences) { sub, r, _, _ in
                    other(sub ?? "", r)
                }
            }
            i = j
            #else
            let j = min(n, max(i + 1, NSMaxRange(s.rangeOfComposedCharacterSequence(at: range.location + i)) - range.location))
            let r = NSRange(location: range.location + i, length: j - i)
            other(s.substring(with: r), r)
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

    package static func isSpaceUnit(_ s: NSString, at index: Int) -> Bool {
        let c = s.character(at: index)
        if c < 0x80 {
            return c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D || c == 0x0B || c == 0x0C
        }
        let r = s.rangeOfComposedCharacterSequence(at: index)
        return kind(s.substring(with: r)) == .space
    }

    static func tokens(_ g: [Grapheme]) -> [Token] {
        var out: [Token] = []
        var i = 0
        while i < g.count {
            switch g[i].kind {
            case .space:
                i += 1
            case .mark:
                out.append(Token(first: i, end: i + 1, text: g[i].text))
                i += 1
            case .word:
                var e = i + 1
                var text = g[i].text
                while e < g.count, g[e].kind == .word {
                    text += g[e].text
                    e += 1
                }
                out.append(Token(first: i, end: e, text: text))
                i = e
            }
        }
        return out
    }

    private static func isWordUnit(_ c: unichar) -> Bool {
        (48...57).contains(c) || (65...90).contains(c) || (97...122).contains(c)
    }

    package static func window(_ a: NSString, _ b: NSString, expandToSpace: Bool = false) -> Window {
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
                if c < 32 || c > 126 { return s.rangeOfComposedCharacterSequence(at: index) }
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
            if range.length == 1 {
                let c = s.character(at: range.location)
                if c < 0x80 {
                    if expandToSpace { return !isSpaceUnit(s, at: range.location) }
                    return Self.isWordUnit(c)
                }
            }
            let k = kind(s.substring(with: range))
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

    private static func numbered(_ a: ArraySlice<String>, _ b: ArraySlice<String>) -> ([Int32], [Int32]) {
        if a.count <= 8 {
            func number(_ text: String) -> Int32 { a.firstIndex(of: text).map { Int32($0 - a.startIndex) } ?? -1 }
            return (a.map(number), b.map(number))
        }
        var numbers: [String: Int32] = [:]
        numbers.reserveCapacity(a.count)
        let first = a.map { text in
            let next = Int32(numbers.count)
            if let known = numbers[text] { return known }
            numbers[text] = next
            return next
        }
        return (first, b.map { numbers[$0] ?? -1 })
    }

    static func lcs(_ a: [String], _ b: [String], cells: Int) -> [(Int, Int)] {
        var head = 0
        while head < a.count, head < b.count, a[head] == b[head] { head += 1 }
        var tail = 0
        while tail < a.count - head, tail < b.count - head, a[a.count - 1 - tail] == b[b.count - 1 - tail] { tail += 1 }
        var out: [(Int, Int)] = (0..<head).map { ($0, $0) }
        let n = a.count - head - tail, m = b.count - head - tail
        if n > 0, m > 0, n * m <= cells {
            let (x, y) = numbered(a[head ..< head + n], b[head ..< head + m])
            let w = m + 1
            var t = [Int32](repeating: 0, count: (n + 1) * w)
            for i in stride(from: n - 1, through: 0, by: -1) {
                let number = x[i]
                var right: Int32 = 0, diagonal: Int32 = 0
                for j in stride(from: m - 1, through: 0, by: -1) {
                    let below = t[(i + 1) * w + j]
                    right = number == y[j] ? diagonal + 1 : max(below, right)
                    diagonal = below
                    t[i * w + j] = right
                }
            }
            var i = 0, j = 0
            while i < n, j < m {
                if x[i] == y[j] {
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
        for k in 0..<tail { out.append((a.count - tail + k, b.count - tail + k)) }
        return out
    }

    package static func pairs(in a: NSString, _ b: NSString, rangeA: NSRange, rangeB: NSRange, into result: inout [Int: Int]) {
        guard rangeA.length > 0, rangeB.length > 0 else { return }
        let ga = graphemes(a, in: rangeA), gb = graphemes(b, in: rangeB)
        let ta = tokens(ga), tb = tokens(gb)
        var head = 0
        while head < ta.count, head < tb.count, ta[head].text == tb[head].text {
            for k in 0..<min(ta[head].end - ta[head].first, tb[head].end - tb[head].first) {
                result[ga[ta[head].first + k].location] = gb[tb[head].first + k].location
            }
            head += 1
        }
        var tail = 0
        while tail < ta.count - head, tail < tb.count - head,
              ta[ta.count - 1 - tail].text == tb[tb.count - 1 - tail].text {
            tail += 1
        }
        let midEndA = ta.count - tail, midEndB = tb.count - tail
        func gap(_ ra: Range<Int>, _ rb: Range<Int>) {
            guard !ra.isEmpty, !rb.isEmpty else { return }
            let xa = ra.flatMap { ta[$0].first..<ta[$0].end }, xb = rb.flatMap { tb[$0].first..<tb[$0].end }
            guard xa.count <= graphemeSpan, xb.count <= graphemeSpan else { return }
            let m = lcs(xa.map { ga[$0].text }, xb.map { gb[$0].text }, cells: graphemeSpan * graphemeSpan)
            guard m.count * 2 >= max(xa.count, xb.count) else { return }
            for (i, j) in m { result[ga[xa[i]].location] = gb[xb[j]].location }
        }
        if head < midEndA || head < midEndB {
            var pa = head, pb = head
            if head < midEndA, head < midEndB {
                let sa = (head..<midEndA).map { ta[$0].text }
                let sb = (head..<midEndB).map { tb[$0].text }
                for (mi, mj) in lcs(sa, sb, cells: tokenCells) {
                    let i = head + mi, j = head + mj
                    gap(pa..<i, pb..<j)
                    for k in 0..<min(ta[i].end - ta[i].first, tb[j].end - tb[j].first) {
                        result[ga[ta[i].first + k].location] = gb[tb[j].first + k].location
                    }
                    pa = i + 1
                    pb = j + 1
                }
            }
            gap(pa..<midEndA, pb..<midEndB)
        }
        for t in 0..<tail {
            let i = midEndA + t, j = midEndB + t
            for k in 0..<min(ta[i].end - ta[i].first, tb[j].end - tb[j].first) {
                result[ga[ta[i].first + k].location] = gb[tb[j].first + k].location
            }
        }
    }

    package static func pairs(_ a: NSString, _ b: NSString) -> [Int: Int] {
        let w = window(a, b, expandToSpace: false)
        var result: [Int: Int] = [:]
        result.reserveCapacity(min(a.length, b.length))
        func pairUnchanged(_ range: NSRange, shift: Int) {
            guard range.length > 0 else { return }
            clusters(a, in: range, plain: { scalar, location in
                if kind(scalar) != .space { result[location] = location + shift }
            }, other: { sub, r in
                if kind(sub) != .space { result[r.location] = r.location + shift }
            })
        }
        pairUnchanged(NSRange(location: 0, length: w.a.location), shift: 0)
        pairs(in: a, b, rangeA: w.a, rangeB: w.b, into: &result)
        let tailA = NSMaxRange(w.a)
        pairUnchanged(NSRange(location: tailA, length: a.length - tailA), shift: w.delta)
        return result
    }
}
