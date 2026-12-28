import Foundation
import LoomGeometry

struct LineOffsetIndex {
    private(set) var starts: [Int] = [0]
    private(set) var totalLength = 0
    private(set) var mayContainNonASCII = false

    var lineCount: Int { starts.count }

    mutating func rebuild(_ text: String) {
        let utf16 = text.utf16
        totalLength = utf16.count
        starts.removeAll(keepingCapacity: true)
        starts.append(0)
        mayContainNonASCII = false
        var offset = 0
        for codeUnit in utf16 {
            offset += 1
            if codeUnit == 10 {
                starts.append(offset)
            } else if codeUnit > 127 {
                mayContainNonASCII = true
            }
        }
    }

    mutating func replace(_ range: NSRange, with replacement: String) {
        let first = line(forOffset: range.location), last = max(first, line(forOffset: NSMaxRange(range)))
        var offset = range.location, added: [Int] = []
        for unit in replacement.utf16 {
            offset += 1
            if unit == 10 { added.append(offset) } else if unit > 127 { mayContainNonASCII = true }
        }
        let delta = offset - NSMaxRange(range)
        starts.replaceSubrange(first..<last, with: added)
        totalLength += delta
        guard delta != 0 else { return }
        for index in (first + added.count)..<starts.count { starts[index] += delta }
    }

    mutating func applyEdit(range: NSRange, replacement: String, newLength: Int) -> Bool {
        let replacementUnits = replacement.utf16
        guard !replacementUnits.contains(10) else { return false }
        let replacementLength = replacementUnits.count
        guard totalLength - range.length + replacementLength == newLength else { return false }
        let lineIndex = line(forOffset: range.location) - 1
        let nextStart = lineIndex + 1 < starts.count ? starts[lineIndex + 1] : totalLength + 1
        guard NSMaxRange(range) < nextStart else { return false }
        let delta = replacementLength - range.length
        totalLength = newLength
        if !mayContainNonASCII { mayContainNonASCII = replacementUnits.contains { $0 > 127 } }
        if delta != 0 {
            for i in (lineIndex + 1)..<starts.count { starts[i] += delta }
        }
        return true
    }

    func line(forOffset offset: Int) -> Int {
        let clamped = max(0, min(offset, totalLength))
        return max(1, starts.prefixEnd { $0 <= clamped })
    }

    func lineAndColumn(forOffset offset: Int) -> (line: Int, column: Int) {
        let lineNum = line(forOffset: offset)
        let start = starts[min(lineNum - 1, starts.count - 1)]
        return (lineNum, max(1, offset - start + 1))
    }

    func offset(forLine line: Int) -> Int {
        guard !starts.isEmpty else { return 0 }
        let idx = max(0, min(line - 1, starts.count - 1))
        return starts[idx]
    }
}
