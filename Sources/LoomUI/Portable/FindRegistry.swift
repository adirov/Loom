import CLoomBridge
import LoomCore
import Foundation

private extension LoomRenderedTextMatch {
    var hit: LoomFindMatch { .init(generation: segmentID.generation.uuid, index: segmentID.index, start: range.location, length: range.length) }
}
protocol FindEntry { var sourceRange: NSRange { get }; var glyphs: LoomFindGlyphGroup { get } }
extension FindEntry {
    func rects(of match: LoomRenderedTextMatch) -> [CGRect] { glyphs.rects(in: NSRange(location: sourceRange.location + match.range.location, length: match.range.length)) }
    func rects(of match: LoomRenderedTextMatch, in clip: CGRect) -> [CGRect] { rects(of: match).compactMap { $0.cut(to: clip) } }
}
struct FindRegistry<Entry: FindEntry> {
    private(set) var generation = UUID(), entries: [Entry] = [], isNotifying = false
    func entry(for match: LoomRenderedTextMatch) -> Entry? {
        let id = match.segmentID, range = match.range
        if loomRustControls {
            let limit = entries.indices.contains(id.index) ? entries[id.index].sourceRange.length : 0
            return loom_find_entry(id.generation == generation, id.index, entries.count, range.location, range.length, limit) ? entries[id.index] : nil
        }
        guard id.generation == generation, entries.indices.contains(id.index), range.location >= 0, range.length > 0 else { return nil }
        let entry = entries[id.index]
        guard range.location <= entry.sourceRange.length, range.length <= entry.sourceRange.length - range.location else { return nil }
        return entry
    }
    func accepts(_ matches: [LoomRenderedTextMatch], selected: LoomRenderedTextMatch?) -> Bool {
        if loomRustControls {
            guard selected.map({ $0.segmentID.generation == generation && $0.segmentID.index >= 0 }) != false else { return false }
            let chosen = selected?.hit ?? LoomFindMatch(generation: generation.uuid, index: -1, start: 0, length: 0)
            return loom_find_validate(matches.map(\.hit), matches.count, chosen, entries.map { Int64($0.sourceRange.length) }, entries.count)
        }
        return matches.allSatisfy { entry(for: $0) != nil } && selected.map(matches.contains) != false
    }
    mutating func add(_ glyphs: LoomFindGlyphGroup, of text: NSString, entry: (NSRange, LoomFindGlyphGroup) -> Entry) -> [LoomRenderedTextSegment] {
        var segments: [LoomRenderedTextSegment] = []
        glyphs.forEachSegment { range, glyphs in
            segments.append(LoomRenderedTextSegment(id: LoomRenderedTextID(generation: generation, index: entries.count), text: text.substring(with: range), sourceRange: range))
            entries.append(entry(range, glyphs))
        }
        return segments
    }
    mutating func invalidate() { generation = UUID(); entries.removeAll() }
    mutating func startNotifying(_ isObserved: Bool) -> Bool {
        guard loomRustControls ? loom_find_notify(isObserved, isNotifying) : (isObserved && !isNotifying) else { return false }
        isNotifying = true; return true
    }
    mutating func notified() { isNotifying = false }
}
struct FindTextFacts {
    var isLaidOut = true, isSecret = false, isEmpty = false, isDisplayed = true, isPlain = true
    func omission(clip: () -> CGRect?) -> (omitted: LoomRenderedTextSnapshot.Omission?, clip: CGRect?) {
        if loomRustControls {
            switch loom_find_omission(isLaidOut, isSecret, isEmpty, isDisplayed, isPlain) {
            case 0: return (nil, nil)
            case 1: return (.unrealizedContent, nil)
            case 3: if let frame = clip() { return (nil, frame) }
            default: break
            }
            return (.unsupportedContent, nil)
        }
        guard !isSecret else { return (nil, nil) }
        guard isLaidOut else { return (.unrealizedContent, nil) }
        guard isDisplayed else { return (isEmpty ? nil : .unrealizedContent, nil) }
        guard isPlain, let clip = clip() else { return (.unsupportedContent, nil) }
        return (nil, clip)
    }
}
struct FindHighlights<Layer: AnyObject> {
    private(set) var marks: [(layer: Layer, normal: [CGRect], selected: [CGRect])] = []
    private var places: [ObjectIdentifier: Int] = [:]
    static func runs(_ matches: [LoomRenderedTextMatch]) -> [ArraySlice<LoomRenderedTextMatch>] {
        if loomRustControls {
            var ends = [Int64](repeating: 0, count: matches.count), start = 0
            let count = loom_find_groups(matches.map(\.hit), matches.count, &ends, matches.count)
            return ends.prefix(count).map { end in defer { start = Int(end) }; return matches[start..<Int(end)] }
        }
        var runs: [ArraySlice<LoomRenderedTextMatch>] = [], rest = matches[...]
        while let first = rest.first { let run = rest.prefix { $0.segmentID == first.segmentID }; runs.append(run); rest = rest.dropFirst(run.count) }
        return runs
    }
    mutating func add(_ rects: [CGRect], to layer: Layer, selected: Bool) {
        guard !rects.isEmpty else { return }; let index = places[ObjectIdentifier(layer)] ?? marks.count
        if index == marks.count { places[ObjectIdentifier(layer)] = index; marks.append((layer, [], [])) }
        if selected { marks[index].selected += rects } else { marks[index].normal += rects }
    }
}
