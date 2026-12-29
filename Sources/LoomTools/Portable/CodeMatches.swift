import CLoomBridge
import Foundation

struct CodeMatches {
    private var handle: CodeHandle
    private(set) var ranges: [NSRange]

    init(_ query: String, in buffer: CodeBuffer) {
        let answer = buffer.use { loom_code_matches_new($0, query, query.utf8.count) }
        handle = CodeHandle(answer)
        ranges = Self.ranges(of: handle, count: answer.length)
    }

    mutating func replace(_ change: CodeChange, in buffer: CodeBuffer) {
        let count = handle.change { id in buffer.use { loom_code_matches_replace(id, $0, change.bridged) } }
        ranges = Self.ranges(of: handle, count: count)
    }

    private static func ranges(of handle: CodeHandle, count: Int) -> [NSRange] {
        Array(LoomCodeSpan(), room: count) { spans in
            handle.use { loom_code_matches_ranges($0, &spans, count) }
        }.map { NSRange($0) }
    }
}
