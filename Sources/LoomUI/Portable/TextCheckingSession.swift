import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomTextCheckingSession: Equatable {
    public enum Mark: Int, Equatable {
        case spelling = 1
        case grammar = 2
    }

    public enum CheckResult: Equatable {
        case spelling(NSRange)
        case grammar(range: NSRange, details: [NSRange])
    }

    public struct Flag: Equatable {
        public let range: NSRange
        public let mark: Mark
    }

    public struct SubstitutionKinds: OptionSet, Equatable {
        public let rawValue: Int

        public init(rawValue: Int) {
            self.rawValue = rawValue
        }

        public static let quote = SubstitutionKinds(rawValue: 1 << 0)
        public static let dash = SubstitutionKinds(rawValue: 1 << 1)
        public static let correction = SubstitutionKinds(rawValue: 1 << 2)
        public static let replacement = SubstitutionKinds(rawValue: 1 << 3)
    }

    public struct SubstitutionSettings: Equatable {
        public let quote: Bool
        public let dash: Bool
        public let correction: Bool
        public let replacement: Bool
    }

    public enum SubstitutionKind: Equatable {
        case quote
        case dash
        case correction
        case replacement
    }

    public struct SubstitutionCandidate: Equatable {
        public let kind: SubstitutionKind
        public let range: NSRange
        public let replacement: String
    }

    public struct AppliedSubstitution: Equatable {
        public let range: NSRange
        public let replacementLength: Int
    }

    public var pendingRange: NSRange?
    public var skippedRange: NSRange?

    public init(pendingRange: NSRange? = nil, skippedRange: NSRange? = nil) {
        self.pendingRange = pendingRange
        self.skippedRange = skippedRange
    }

    public mutating func reset() {
        pendingRange = nil
        skippedRange = nil
    }

    public static func clamp(_ range: NSRange, length: Int) -> NSRange {
        NSRange(loom_checking_clamp(range.checking, length))
    }

    public mutating func recordEdit(range editedRange: NSRange, delta: Int, textLength: Int) {
        pendingRange = NSRange(loom_checking_record(pendingRange != nil, (pendingRange ?? NSRange()).checking, editedRange.checking, delta, textLength))
    }

    public mutating func takePendingRange(isComposing: Bool) -> NSRange? {
        guard !isComposing, let range = pendingRange else { return nil }
        pendingRange = nil
        return range
    }

    public mutating func takeRecheckSkippedRange(selection: NSRange) -> NSRange? {
        guard let skipped = skippedRange, loom_checking_rechecks(skipped.checking, selection.checking) else { return nil }
        skippedRange = nil
        return skipped
    }

    public mutating func classifyResults(_ results: [CheckResult], activeCaret: Int?, textLength: Int) -> [Flag] {
        var rows = results.flatMap { result -> [Int] in
            switch result {
            case let .spelling(range): return [Mark.spelling.rawValue, 0, range.location, range.length]
            case let .grammar(outer, details): return details.flatMap { [Mark.grammar.rawValue, outer.location, $0.location, $0.length] }
            }
        }
        let found = loom_checking_classify(&rows, rows.count / 4, activeCaret != nil, activeCaret ?? 0, textLength)
        if found.skips { skippedRange = NSRange(found.skipped) }
        return (0 ..< found.count).compactMap { at in
            Mark(rawValue: rows[at * 4]).map { Flag(range: NSRange(location: rows[at * 4 + 1], length: rows[at * 4 + 2]), mark: $0) }
        }
    }

    public static func nextMisspelling(in ranges: [NSRange], after selection: NSRange) -> NSRange? {
        let found = loom_checking_next(ranges.map(\.location), ranges.count, selection.checking)
        return ranges.indices.contains(found) ? ranges[found] : nil
    }

    public static func typingSubstitutionKinds(for typed: String, settings: SubstitutionSettings) -> SubstitutionKinds {
        guard let last = typed.unicodeScalars.last else { return [] }
        let separates = CharacterSet.whitespacesAndNewlines.union(.punctuationCharacters).contains(last)
        let kinds = loom_typing_kinds(typed == "\"" || typed == "'", separates, settings.quote, settings.dash, settings.correction, settings.replacement)
        return SubstitutionKinds(rawValue: Int(kinds))
    }

    public static func planSubstitutions(_ candidates: [SubstitutionCandidate], caret: Int, typedLength: Int) -> [SubstitutionCandidate] {
        let kinds: [SubstitutionKind] = [.quote, .dash, .correction, .replacement]
        let rows = candidates.flatMap { [kinds.firstIndex(of: $0.kind) ?? 0, $0.range.location, $0.range.length] }
        var order = [Int](repeating: 0, count: candidates.count)
        let count = loom_typing_plan(rows, candidates.count, caret, typedLength, &order)
        return order.prefix(count).map { candidates[$0] }
    }

    public static func adjustedCaret(from caret: Int, applied: [AppliedSubstitution], finalTextLength: Int) -> Int {
        loom_typing_caret(caret, applied.flatMap { [$0.range.location, $0.range.length, $0.replacementLength] }, applied.count, finalTextLength)
    }

    public static func underlineDotRects(
        lineMinY: Double,
        lineMaxY: Double,
        baselineOffsetY: Double,
        boundsMinX: Double,
        boundsMaxX: Double,
        insetX: Double,
        originY: Double
    ) -> [LoomRect] {
        var places = [Double](repeating: 0, count: loom_checking_dots(lineMinY, lineMaxY, baselineOffsetY, boundsMinX, boundsMaxX, insetX, originY, nil, 0).count)
        let dots = loom_checking_dots(lineMinY, lineMaxY, baselineOffsetY, boundsMinX, boundsMaxX, insetX, originY, &places, places.count)
        return places.map { LoomRect(x: $0, y: dots.y, width: dots.size, height: dots.size) }
    }
}

private extension NSRange {
    var checking: LoomCheckingRange { LoomCheckingRange(location: location, length: length) }

    init(_ range: LoomCheckingRange) { self.init(location: range.location, length: range.length) }
}
