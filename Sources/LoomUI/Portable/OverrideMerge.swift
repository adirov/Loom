import Foundation

public enum LoomTextMerge {
    public static let maxLines = 40_000
    public static let maxEdits = 1_500

    public struct Change: Equatable {
        public let oldStart: Int
        public let oldEnd: Int
        public let newStart: Int
        public let newEnd: Int
    }

    public enum Result: Equatable {
        case merged(String)
        case conflict(Int)
        case tooDifferent
    }

    public static func lines(_ text: String) -> [String] {
        Array(text.utf8).split(separator: UInt8(ascii: "\n"), omittingEmptySubsequences: false).map { String(decoding: $0, as: UTF8.self) }
    }

    final class Table {
        private var ids: [String: Int] = [:]
        private(set) var strings: [String] = []

        func encode(_ lines: [String]) -> [Int] {
            lines.map { line in
                if let id = ids[line] { return id }
                let id = strings.count
                ids[line] = id
                strings.append(line)
                return id
            }
        }

        func decode(_ ids: [Int]) -> [String] {
            ids.map { strings[$0] }
        }
    }

    public static func changes(from old: String, to new: String) -> [Change]? {
        let table = Table()
        return changes(table.encode(lines(old)), table.encode(lines(new)))
    }

    static func changes(_ a: [Int], _ b: [Int], recordFullReplacement: Bool = false) -> [Change]? {
        var prefix = 0
        while prefix < a.count, prefix < b.count, a[prefix] == b[prefix] { prefix += 1 }
        var suffix = 0
        while suffix < a.count - prefix, suffix < b.count - prefix, a[a.count - 1 - suffix] == b[b.count - 1 - suffix] { suffix += 1 }
        let x = Array(a[prefix ..< a.count - suffix])
        let y = Array(b[prefix ..< b.count - suffix])
        if x.isEmpty && y.isEmpty { return [] }
        let replacement = Change(oldStart: prefix, oldEnd: prefix + x.count, newStart: prefix, newEnd: prefix + y.count)
        if x.isEmpty || y.isEmpty { return [replacement] }
        guard x.count <= maxLines, y.count <= maxLines, abs(x.count - y.count) <= maxEdits, let script = editScript(x, y) else {
            return recordFullReplacement || prefix > 0 || suffix > 0 ? [replacement] : nil
        }
        var result: [Change] = []
        var i = 0
        var j = 0
        var index = 0
        while index < script.count {
            if script[index] == .equal {
                i += 1
                j += 1
                index += 1
                continue
            }
            let startI = i
            let startJ = j
            while index < script.count, script[index] != .equal {
                if script[index] == .delete { i += 1 } else { j += 1 }
                index += 1
            }
            result.append(Change(oldStart: prefix + startI, oldEnd: prefix + i, newStart: prefix + startJ, newEnd: prefix + j))
        }
        return result
    }

    enum Edit: UInt8 {
        case equal
        case delete
        case insert
    }

    static func editScript(_ a: [Int], _ b: [Int]) -> [Edit]? {
        let n = a.count
        let m = b.count
        let limit = min(n + m, maxEdits)
        let offset = limit + 1
        var v = [Int32](repeating: 0, count: 2 * limit + 3)
        var trace: [Int32] = []
        var distance: Int?
        search: for d in 0 ... limit {
            var k = -d
            while k <= d {
                var x: Int
                if k == -d || (k != d && v[offset + k - 1] < v[offset + k + 1]) {
                    x = Int(v[offset + k + 1])
                } else {
                    x = Int(v[offset + k - 1]) + 1
                }
                var y = x - k
                while x < n, y < m, a[x] == b[y] {
                    x += 1
                    y += 1
                }
                v[offset + k] = Int32(x)
                trace.append(Int32(x))
                if x >= n, y >= m {
                    distance = d
                    break search
                }
                k += 2
            }
        }
        guard let distance else { return nil }
        var script: [Edit] = []
        script.reserveCapacity(n + m)
        var x = n
        var y = m
        for d in stride(from: distance, through: 0, by: -1) {
            let previousRow = d * (d - 1) / 2
            func value(_ diagonal: Int) -> Int { Int(trace[previousRow + (diagonal + d - 1) / 2]) }
            let k = x - y
            let previousK: Int
            if k == -d || (k != d && value(k - 1) < value(k + 1)) {
                previousK = k + 1
            } else {
                previousK = k - 1
            }
            let previousX = d == 0 ? 0 : value(previousK)
            let previousY = d == 0 ? 0 : previousX - previousK
            while x > previousX, y > previousY {
                script.append(.equal)
                x -= 1
                y -= 1
            }
            if d > 0 {
                script.append(x == previousX ? .insert : .delete)
            }
            x = previousX
            y = previousY
        }
        return script.reversed()
    }

    public static func unifiedDiff(from old: String, to new: String, name: String, context: Int = 3) -> String? {
        let oldLines = lines(old)
        let newLines = lines(new)
        let table = Table()
        guard let changes = changes(table.encode(oldLines), table.encode(newLines), recordFullReplacement: true) else { return nil }
        if changes.isEmpty { return "" }
        var groups: [[Change]] = []
        for change in changes {
            if let last = groups.last?.last, change.oldStart - last.oldEnd <= 2 * context {
                groups[groups.count - 1].append(change)
            } else {
                groups.append([change])
            }
        }
        var out = "--- a/\(name)\n+++ b/\(name)\n"
        for group in groups {
            guard let first = group.first, let last = group.last else { continue }
            let oldLo = max(0, first.oldStart - context)
            let oldHi = min(oldLines.count, last.oldEnd + context)
            let newLo = first.newStart - (first.oldStart - oldLo)
            let newHi = last.newEnd + (oldHi - last.oldEnd)
            var body: [String] = []
            var position = oldLo
            for change in group {
                for line in oldLines[position ..< change.oldStart] { body.append(" " + line) }
                for line in oldLines[change.oldStart ..< change.oldEnd] { body.append("-" + line) }
                for line in newLines[change.newStart ..< change.newEnd] { body.append("+" + line) }
                position = change.oldEnd
            }
            for line in oldLines[position ..< oldHi] { body.append(" " + line) }
            out += "@@ -\(header(oldLo, oldHi - oldLo)) +\(header(newLo, newHi - newLo)) @@\n"
            out += body.joined(separator: "\n") + "\n"
        }
        return out
    }

    private static func header(_ start: Int, _ count: Int) -> String {
        "\(count == 0 ? start : start + 1),\(count)"
    }

    struct Hunk {
        let oldStart: Int
        let newStart: Int
        let lines: [(kind: Character, text: String)]
    }

    static func hunks(_ diff: String) -> [Hunk]? {
        var result: [Hunk] = []
        var current: (oldStart: Int, newStart: Int, oldCount: Int, newCount: Int, lines: [(kind: Character, text: String)])?
        func close() -> Bool {
            guard let hunk = current else { return true }
            let old = hunk.lines.filter { $0.kind != "+" }.count
            let new = hunk.lines.filter { $0.kind != "-" }.count
            guard old == hunk.oldCount, new == hunk.newCount else { return false }
            result.append(Hunk(oldStart: hunk.oldStart, newStart: hunk.newStart, lines: hunk.lines))
            current = nil
            return true
        }
        var all = lines(diff)
        if all.last == "" { all.removeLast() }
        for line in all {
            if line.hasPrefix("--- ") || line.hasPrefix("+++ ") {
                if current == nil { continue }
            }
            if line.hasPrefix("@@ ") {
                guard close() else { return nil }
                let parts = line.split(separator: " ")
                guard parts.count >= 4, let old = range(parts[1].dropFirst()), let new = range(parts[2].dropFirst()) else { return nil }
                let oldStart = old.count == 0 ? old.start : old.start - 1
                let newStart = new.count == 0 ? new.start : new.start - 1
                guard oldStart >= 0, newStart >= 0 else { return nil }
                current = (oldStart, newStart, old.count, new.count, [])
                continue
            }
            guard current != nil, let kind = line.first, kind == " " || kind == "-" || kind == "+" else { return nil }
            current?.lines.append((kind, String(line.dropFirst())))
        }
        guard close() else { return nil }
        return result
    }

    private static func range(_ text: Substring) -> (start: Int, count: Int)? {
        let parts = text.split(separator: ",", omittingEmptySubsequences: false)
        guard let start = parts.first.flatMap({ Int($0) }) else { return nil }
        guard parts.count == 2 else { return parts.count == 1 ? (start, 1) : nil }
        guard let count = Int(parts[1]), count >= 0 else { return nil }
        return (start, count)
    }

    public static func reverse(_ diff: String, appliedTo changed: String) -> String? {
        if diff.isEmpty { return changed }
        guard let hunks = hunks(diff) else { return nil }
        let source = lines(changed)
        var out: [String] = []
        var position = 0
        for hunk in hunks {
            guard hunk.newStart >= position, hunk.newStart <= source.count else { return nil }
            out.append(contentsOf: source[position ..< hunk.newStart])
            position = hunk.newStart
            for line in hunk.lines {
                switch line.kind {
                case "-":
                    out.append(line.text)
                default:
                    guard position < source.count, source[position] == line.text else { return nil }
                    if line.kind == " " { out.append(line.text) }
                    position += 1
                }
            }
        }
        out.append(contentsOf: source[position...])
        return out.joined(separator: "\n")
    }

    public static func merge(base: String, ours: String, theirs: String) -> Result {
        if ours.utf8.elementsEqual(theirs.utf8) { return .merged(ours) }
        if ours.utf8.elementsEqual(base.utf8) { return .merged(theirs) }
        if theirs.utf8.elementsEqual(base.utf8) { return .merged(ours) }
        let table = Table()
        let o = table.encode(lines(base))
        let a = table.encode(lines(ours))
        let b = table.encode(lines(theirs))
        guard let changesA = changes(o, a), let changesB = changes(o, b) else { return .tooDifferent }
        let tagged = (changesA.map { (side: 0, change: $0) } + changesB.map { (side: 1, change: $0) }).sorted { lhs, rhs in
            if lhs.change.oldStart != rhs.change.oldStart { return lhs.change.oldStart < rhs.change.oldStart }
            return lhs.change.oldEnd < rhs.change.oldEnd
        }
        var out: [Int] = []
        var position = 0
        var conflicts = 0
        var index = 0
        while index < tagged.count {
            var lo = tagged[index].change.oldStart
            var hi = tagged[index].change.oldEnd
            var region: [(side: Int, change: Change)] = [tagged[index]]
            index += 1
            while index < tagged.count, tagged[index].change.oldStart <= hi {
                lo = min(lo, tagged[index].change.oldStart)
                hi = max(hi, tagged[index].change.oldEnd)
                region.append(tagged[index])
                index += 1
            }
            out.append(contentsOf: o[position ..< lo])
            position = hi
            let fromA = region.filter { $0.side == 0 }.map { $0.change }
            let fromB = region.filter { $0.side == 1 }.map { $0.change }
            let versionA = render(fromA, base: o, side: a, lo: lo, hi: hi)
            let versionB = render(fromB, base: o, side: b, lo: lo, hi: hi)
            if fromB.isEmpty {
                out.append(contentsOf: versionA)
            } else if fromA.isEmpty || versionA == versionB {
                out.append(contentsOf: versionB)
            } else {
                conflicts += 1
            }
        }
        out.append(contentsOf: o[position...])
        guard conflicts == 0 else { return .conflict(conflicts) }
        return .merged(table.decode(out).joined(separator: "\n"))
    }

    private static func render(_ changes: [Change], base: [Int], side: [Int], lo: Int, hi: Int) -> [Int] {
        var out: [Int] = []
        var position = lo
        for change in changes {
            out.append(contentsOf: base[position ..< change.oldStart])
            out.append(contentsOf: side[change.newStart ..< change.newEnd])
            position = change.oldEnd
        }
        out.append(contentsOf: base[position ..< hi])
        return out
    }
}
