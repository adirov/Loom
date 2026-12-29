import Foundation
import CLoomBridge

struct LineOffsetIndex {
    private(set) var starts: [Int] = [0]
    private(set) var totalLength = 0
    private(set) var mayContainNonASCII = false

    var lineCount: Int { starts.count }

    mutating func rebuild(_ text: String) {
        let length = text.utf8.count
        while true {
            let count = starts.count
            let info = loom_code_lines(text, length, &starts, count)
            if info.count > count {
                starts = Array(repeating: 0, count: info.count)
                continue
            }
            starts.removeLast(count - max(1, info.count))
            totalLength = info.length
            mayContainNonASCII = info.nonASCII
            return
        }
    }

    mutating func applyEdit(range: NSRange, replacement: String, newLength: Int) -> Bool {
        let count = starts.count
        let span = LoomCodeSpan(location: range.location, length: range.length)
        let info = loom_code_lines_edit(&starts, count, totalLength, span, replacement, replacement.utf8.count, newLength)
        guard info.count == count else { return false }
        totalLength = info.length
        mayContainNonASCII = mayContainNonASCII || info.nonASCII
        return true
    }

    func line(forOffset offset: Int) -> Int {
        loom_code_lines_locate(starts, starts.count, totalLength, max(0, offset))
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
