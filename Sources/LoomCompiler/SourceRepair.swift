import LoomCore

final class SourceRepair {
    private static let expressionLimit = 2000
    private static let newline: UInt16 = 10, quote: UInt16 = 34, escape: UInt16 = 92, open: UInt16 = 40, close: UInt16 = 41, slash: UInt16 = 47, star: UInt16 = 42

    private let source: String
    private lazy var units = Array(source.utf16)
    private lazy var taken = Set(words(in: units.indices).map(String.init))
    private var names: [String: String] = [:]

    init(_ source: String) { self.source = source }

    private func text(_ range: Range<Int>) -> String { String(decoding: units[range], as: UTF16.self) }

    private func words(in range: Range<Int>) -> [Substring] {
        text(range).split { !$0.isLetter && !$0.isNumber && $0 != "_" }
    }

    private func isAt(_ word: String, _ offset: Int) -> Bool {
        offset >= 0 && units.dropFirst(offset).starts(with: word.utf16)
    }

    private func call(_ name: String, at offset: Int) -> Range<Int>? {
        guard isAt(name, offset) else { return nil }
        var index = offset + name.utf16.count, depths = [0], isText = false
        guard index < units.count, units[index] == Self.open else { return nil }
        while index < min(units.count, offset + Self.expressionLimit) {
            let unit = units[index], next = index + 1 < units.count ? units[index + 1] : 0
            index += 1
            if isText {
                if unit == Self.escape {
                    index += 1
                    if next == Self.open { (isText, depths) = (false, depths + [1]) }
                } else if unit == Self.quote { isText = false }
                continue
            }
            switch unit {
            case Self.quote: isText = true
            case Self.slash where next == Self.slash || next == Self.star: return nil
            case Self.open: depths[depths.count - 1] += 1
            case Self.close:
                depths[depths.count - 1] -= 1
                guard depths[depths.count - 1] == 0 else { continue }
                if depths.count == 1 { return offset..<index }
                (isText, depths) = (true, depths.dropLast())
            default: break
            }
        }
        return nil
    }

    private func line(around offset: Int) -> Range<Int> {
        let start = units[..<offset].lastIndex(of: Self.newline).map { $0 + 1 } ?? 0
        return start..<(units[offset...].firstIndex(of: Self.newline).map { $0 + 1 } ?? units.count)
    }

    private func statement(around offset: Int) -> (offset: Int, word: String)? {
        if isAt("for ", offset) { return (offset, "for") }
        let line = line(around: offset), start = line.lowerBound + text(line).prefix { $0 == " " || $0 == "\t" }.utf16.count
        return start > line.lowerBound && start < offset && isAt("let ", start) ? (start, "let") : nil
    }

    func hoist(_ name: String, at offset: Int, outOf pass: Int, among calls: [(offset: Int, pass: Int, inner: Set<String>)]) -> LoomSourceFix? {
        guard let place = statement(around: pass), place.offset < offset, let first = call(name, at: offset) else { return nil }
        let expression = text(first), used = words(in: first).map(String.init)
        let ranges = calls.filter { $0.inner.isDisjoint(with: used) && statement(around: $0.pass)?.offset == place.offset }.compactMap { call(name, at: $0.offset) }.filter { text($0) == expression }
        guard ranges.contains(first) else { return nil }
        let shared = "shared" + name.prefix(1).uppercased() + name.dropFirst(), key = "\(place.offset) \(expression)"
        guard let local = names[key] ?? ([shared] + (2...99).map { shared + String($0) }).first(where: { !taken.contains($0) }) else { return nil }
        names[key] = local
        taken.insert(local)
        let head = text(place.offset..<first.lowerBound), items = head.range(of: " in \(expression) ").map { place.offset + head[..<$0.lowerBound].utf16.count + 4 }
        let line = text(line(around: place.offset)), indent = line.prefix { $0 == " " || $0 == "\t" }
        let end = line.hasSuffix("\r\n") ? "\r\n" : "\n"
        return LoomSourceFix([.init(offset: place.offset, old: place.word, new: "let \(local) = \(expression)\(end)\(indent)\(place.word)")]
            + (ranges.map(\.lowerBound) + (place.word == "for" ? [items].compactMap { $0 } : [])).map { .init(offset: $0, old: expression, new: local) })
    }

    func removeState(_ slot: String, setBy name: String, at offset: Int) -> LoomSourceFix? {
        guard units.indices.contains(offset), words(in: units.indices).filter({ $0 == slot }).count == 1, let call = call(name, at: offset) else { return nil }
        let line = line(around: offset), before = words(in: line.lowerBound..<offset)
        guard before.map(String.init).starts(with: ["state", slot]), before.last == "from", !before.dropFirst().contains("state"), text(call.upperBound..<max(line.upperBound, call.upperBound)).allSatisfy(\.isWhitespace) else { return nil }
        return LoomSourceFix([.init(offset: line.lowerBound, old: text(line.lowerBound..<max(line.upperBound, call.upperBound)), new: "")])
    }
}
