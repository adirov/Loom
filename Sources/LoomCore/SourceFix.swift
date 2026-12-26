public struct LoomSourceFix: Equatable {
    public struct Edit: Equatable {
        public let offset: Int
        public let old: String
        public let new: String

        public init(offset: Int, old: String, new: String) {
            (self.offset, self.old, self.new) = (offset, old, new)
        }
    }

    public let edits: [Edit]

    public init(_ edits: [Edit]) { self.edits = edits }

    public static func apply(_ fixes: [LoomSourceFix], to source: String) -> (text: String, applied: [LoomSourceFix]) {
        let units = Array(source.utf16)
        var applied: [LoomSourceFix] = [], chosen: [(range: Range<Int>, new: String)] = []
        for fix in fixes where !applied.contains(fix) {
            let edits = fix.edits.sorted { $0.offset < $1.offset }.compactMap { edit -> (range: Range<Int>, new: String)? in
                let old = Array(edit.old.utf16)
                guard !old.isEmpty, edit.offset >= 0, edit.offset <= units.count - old.count, units[edit.offset..<edit.offset + old.count].elementsEqual(old) else { return nil }
                return (edit.offset..<edit.offset + old.count, edit.new)
            }
            guard !edits.isEmpty, edits.count == fix.edits.count, zip(edits, edits.dropFirst()).allSatisfy({ !$0.range.overlaps($1.range) }),
                  !edits.contains(where: { edit in chosen.contains { $0.range.overlaps(edit.range) } }) else { continue }
            chosen += edits
            applied.append(fix)
        }
        var text = "", end = 0
        for (range, new) in chosen.sorted(by: { $0.range.lowerBound < $1.range.lowerBound }) {
            text += String(decoding: units[end..<range.lowerBound], as: UTF16.self) + new
            end = range.upperBound
        }
        return (text + String(decoding: units[end...], as: UTF16.self), applied)
    }
}
