import Foundation
import LoomCore

public struct LoomOverrideHistory: Equatable {
    public struct Version: Equatable {
        public var version: Int
        public var request: String
        public var date: Date
        public var summary: String
        public var source: String
        public var base: LoomOverrideBase?
        public var baseSource: String
        public var diff: String

        public init(version: Int, request: String, date: Date, summary: String, source: String, base: LoomOverrideBase? = nil, baseSource: String = "", diff: String = "") {
            self.version = version
            self.request = LoomOverrideRecord.bounded(request, LoomOverrideRecord.maxRequest)
            self.date = date
            self.summary = LoomOverrideRecord.bounded(summary, LoomOverrideHistory.maxSummary)
            self.source = source
            self.base = base
            self.baseSource = baseSource
            self.diff = diff
        }
    }

    public enum Move: Equatable {
        case undo(Int)
        case redo(Int)
        case goto(Int)
    }

    public static let format = "loom-override-history-v1"
    public static let fileExtension = "history"
    public static let componentsID = "components"
    public static let maxVersions = 50
    public static let maxBytes = 16 << 20
    public static let maxSummary = 200

    public var id: String
    public var current: Int
    public var created: Date
    public var versions: [Version]

    public init(id: String, current: Int = 0, created: Date, versions: [Version] = []) {
        self.id = id
        self.current = current
        self.created = created
        self.versions = versions
    }

    public var numbers: [Int] { [0] + versions.map { $0.version } }

    public var count: Int { versions.count + 1 }

    private var index: Int { numbers.firstIndex(of: current) ?? 0 }

    public var canUndo: Bool { current != 0 }

    public var canRedo: Bool { index < numbers.count - 1 }

    public func version(_ number: Int) -> Version? {
        versions.first { $0.version == number }
    }

    public func target(_ move: Move) throws -> Int {
        let numbers = self.numbers
        switch move {
        case let .undo(steps):
            guard canUndo else { throw LoomOverrideError("\(id) is already the original version; nothing to undo") }
            return numbers[max(0, index - max(1, steps))]
        case let .redo(steps):
            guard canRedo else { throw LoomOverrideError("\(id) is already the newest version; nothing to redo") }
            return numbers[index + max(1, min(steps, numbers.count - 1 - index))]
        case let .goto(number):
            guard numbers.contains(number) else {
                throw LoomOverrideError("\(id) has no version \(number); versions: \(numbers.map(String.init).joined(separator: ", "))")
            }
            return number
        }
    }

    public mutating func append(request: String, summary: String, source: String, date: Date, base: LoomOverrideBase?, baseSource: String, diff: String) {
        versions.removeAll { $0.version > current }
        let number = (versions.last?.version ?? 0) + 1
        versions.append(Version(version: number, request: request, date: date, summary: summary, source: source, base: base, baseSource: baseSource, diff: diff))
        current = number
        if versions.count > LoomOverrideHistory.maxVersions {
            versions.removeFirst(versions.count - LoomOverrideHistory.maxVersions)
        }
    }

    public func requests(upTo number: Int) -> String {
        versions.filter { $0.version <= number }.reduce("") { LoomOverrideRecord.joinRequests($0, $1.request) }
    }

    static func stamp(_ date: Date) -> NSNumber {
        NSNumber(value: (date.timeIntervalSince1970 * 1000).rounded() / 1000)
    }

    public var json: [String: Any] {
        [
            "format": LoomOverrideHistory.format,
            "id": id,
            "current": current,
            "created": LoomOverrideHistory.stamp(created),
            "versions": versions.map { version -> [String: Any] in
                var object: [String: Any] = [
                    "version": version.version,
                    "request": version.request,
                    "date": LoomOverrideHistory.stamp(version.date),
                    "summary": version.summary,
                    "source": version.source,
                    "baseSource": version.baseSource,
                    "diff": version.diff,
                ]
                object["base"] = version.base?.json
                return object
            },
        ]
    }

    public func encoded() throws -> Data {
        var trimmed = self
        while true {
            let data = try JSONSerialization.data(withJSONObject: trimmed.json, options: [.sortedKeys])
            if data.count <= LoomOverrideHistory.maxBytes { return data }
            guard let oldest = trimmed.versions.first, oldest.version != trimmed.current else {
                throw LoomOverrideError("the change history is over \(LoomOverrideHistory.maxBytes) bytes")
            }
            trimmed.versions.removeFirst()
        }
    }

    private static let reportDateFormatter = ISO8601DateFormatter()
    private static let reportDateLock = NSLock()

    public static func reportDate(_ date: Date) -> String {
        reportDateLock.lock()
        defer { reportDateLock.unlock() }
        return reportDateFormatter.string(from: date)
    }

    public static let originalSummary = "Original"

    public var report: [String: Any] {
        let original: [String: Any] = ["version": 0, "request": "", "date": LoomOverrideHistory.reportDate(created), "summary": LoomOverrideHistory.originalSummary]
        let changes = versions.map { version -> [String: Any] in
            ["version": version.version, "request": version.request, "date": LoomOverrideHistory.reportDate(version.date), "summary": version.summary]
        }
        return ["current": current, "versions": [original] + changes]
    }

    public var cursor: [String: Any] {
        ["version": current, "versions": count, "canUndo": canUndo, "canRedo": canRedo]
    }

    public static func summary(from old: String, to new: String) -> String {
        guard let changes = LoomTextMerge.changes(from: old, to: new) else { return "Rewrote the screen" }
        let removed = changes.reduce(0) { $0 + $1.oldEnd - $1.oldStart }
        let added = changes.reduce(0) { $0 + $1.newEnd - $1.newStart }
        let changed = max(removed, added)
        guard changed > 0 else { return "No changes" }
        return changed == 1 ? "Changed 1 line" : "Changed \(changed) lines"
    }
}
