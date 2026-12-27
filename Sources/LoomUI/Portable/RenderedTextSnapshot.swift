import CLoomBridge
import LoomBridge
import LoomCore
import Foundation

public struct LoomRenderedTextID: Hashable {
    let generation: UUID, index: Int
}

public struct LoomRenderedTextSegment {
    public let id: LoomRenderedTextID, text: String, sourceRange: NSRange
}

public struct LoomRenderedTextMatch: Hashable {
    public let segmentID: LoomRenderedTextID, range: NSRange
}

public struct LoomRenderedTextSnapshot {
    public enum Omission: Hashable {
        case pendingUpdate, unrealizedContent, unsupportedContent, limitExceeded
    }

    public let generation: UUID
    public let segments: [LoomRenderedTextSegment], omissions: Set<Omission>
    public var isComplete: Bool { omissions.isEmpty }

    public func matches(_ query: String) -> [LoomRenderedTextMatch] {
        guard !query.isEmpty else { return [] }
        var matches: [LoomRenderedTextMatch] = []
        let needle = loomRustControls ? Array(query.utf8) : []
        for segment in segments {
            if loomRustControls {
                let answer = loom_shown_matches(Array(segment.text.utf8), segment.text.utf8.count, needle, needle.count)
                guard let ranges = try? answer.numbers() else { continue }
                for i in stride(from: 0, to: ranges.count - 1, by: 2) {
                    matches.append(.init(segmentID: segment.id, range: NSRange(location: Int(ranges[i]), length: Int(ranges[i + 1]))))
                }
                continue
            }
            let string = segment.text as NSString
            var start = 0
            while start < string.length {
                let range = string.range(of: query, options: .caseInsensitive, range: NSRange(location: start, length: string.length - start))
                guard range.location != NSNotFound, range.length > 0 else { break }
                matches.append(LoomRenderedTextMatch(segmentID: segment.id, range: range))
                start = NSMaxRange(range)
            }
        }
        return matches
    }
}
