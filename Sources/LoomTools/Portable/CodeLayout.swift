import CLoomBridge
import Foundation
#if canImport(CoreGraphics)
import CoreGraphics
#endif

struct CodeLayout {
    struct Row: Equatable {
        let line: Int
        let range: Range<Int>
        let isFirst: Bool
    }

    struct Rows: RandomAccessCollection, Equatable {
        fileprivate var handle: CodeHandle
        fileprivate(set) var endIndex: Int
        let startIndex = 0

        subscript(row: Int) -> Row {
            let row = handle.use { loom_code_layout_row($0, row) }
            return Row(line: row.line, range: row.start..<row.end, isFirst: row.first)
        }

        static func == (one: Rows, other: Rows) -> Bool { one.elementsEqual(other) }
    }

    static let rowHeight: CGFloat = 19

    let advance: CGFloat
    private(set) var rows: Rows

    var height: CGFloat { CGFloat(rows.count) * Self.rowHeight }

    init(_ buffer: CodeBuffer, width: CGFloat, advance: CGFloat) {
        self.advance = advance
        let answer = buffer.use { loom_code_layout_new($0, width, advance) }
        rows = Rows(handle: CodeHandle(answer), endIndex: answer.length)
    }

    mutating func replace(_ change: CodeChange, in buffer: CodeBuffer) {
        rows.endIndex = rows.handle.change { id in buffer.use { loom_code_layout_replace(id, $0, change.bridged) } }
    }

    func x(of offset: Int, in row: Int) -> CGFloat { rows.handle.use { loom_code_layout_x($0, offset, row) } }

    func caret(at offset: Int, line: Int) -> CGRect {
        let row = rows.handle.use { loom_code_layout_row_at($0, offset, line) }
        return CGRect(x: x(of: offset, in: row), y: CGFloat(row) * Self.rowHeight, width: 1, height: Self.rowHeight)
    }

    func offset(at point: CGPoint) -> Int {
        offset(inRow: min(max(0, Int((point.y / Self.rowHeight).rounded(.down))), rows.count - 1), x: point.x)
    }

    func offset(inRow row: Int, x: CGFloat) -> Int { rows.handle.use { loom_code_layout_offset($0, row, x) } }

    func character(at point: CGPoint) -> Int? {
        let offset = rows.handle.use { loom_code_layout_character($0, point.x, point.y) }
        return offset < 0 ? nil : offset
    }

    func pieces(ofRow row: Int) -> [(range: Range<Int>, x: CGFloat)] {
        let pieces = Array(LoomCodePiece(), room: rows[row].range.count) { pieces in rows.handle.use { loom_code_layout_pieces($0, row, &pieces, pieces.count) } }
        return pieces.map { ($0.start..<$0.end, $0.x) }
    }

    func frames(of range: NSRange, from first: Int, to last: Int, spansBreaks: Bool = true) -> [CGRect] {
        guard range.length > 0, first <= last else { return [] }
        let first = max(0, first), last = min(last, rows.count - 1)
        let frames = Array(LoomCodeFrame(), room: max(1, last - first + 1)) { frames in
            rows.handle.use { loom_code_layout_frames($0, range.location, range.length, first, max(first, last), spansBreaks, &frames, frames.count) }
        }
        return frames.map { CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height) }
    }

    func string(_ range: Range<Int>) -> String {
        let text = Array(0, room: range.count * 3) { text in
            rows.handle.use { loom_code_layout_string($0, range.lowerBound, range.upperBound, &text, text.count) }
        }
        return String(decoding: text, as: UTF8.self)
    }
}
