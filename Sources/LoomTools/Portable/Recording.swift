import Foundation
@_spi(LoomTools) import LoomCore

public final class LoomRecordingTrace<Scroll> {
    public struct Frame {
        public let time: Double
        public let size: CGSize
        public let slots: [Value]
        public let scroll: Scroll?
        public let events: [Value]
        public let geometry: [[Int]]
        public let content: Int?
        public let bytes: Int
    }

    @_spi(LoomDesktop) public static var defaultDurationSeconds: Int { 30 }
    @_spi(LoomDesktop) public static var snapshotRowLimit: Int { 513 }
    @_spi(LoomDesktop) public static var detailTreeLimit: Int { 80 }
    @_spi(LoomDesktop) public static var detailTreeTokens: Int { 2400 }

    public let document: Document
    public let seconds: Int
    public let live: Bool
    private let clock: () -> Double
    private weak var runtime: LoomRustSession?
    private var pending = [Value]()
    private var pendingBytes = 0
    private var storage = 0
    public private(set) var frames = [Frame]()
    public private(set) var dropped = 0
    public private(set) var cursor = 0

    public init(
        document: Document,
        seconds: Int,
        live: Bool,
        clock: @escaping () -> Double = { ProcessInfo.processInfo.systemUptime }
    ) throws {
        guard (1...60).contains(seconds), document.meta["sensitive"]?.isTruthy != true, document.secretSlots.isEmpty else {
            throw LoomToolError("Recording requires a non-sensitive screen and a duration of 1 to 60 seconds")
        }
        self.document = document
        self.seconds = seconds
        self.live = live
        self.clock = clock
    }

    public func attach(to runtime: LoomRustSession) throws {
        guard runtime.traceInput == nil, runtime.secretSlots.isEmpty else {
            throw LoomToolError("Cannot record a secure or already recorded view")
        }
        guard runtime.document == document else { throw LoomToolError("Recording document changed") }
        self.runtime = runtime
        runtime.traceInput = { [weak self] kind, name, arguments in
            guard let self else { return }
            let event = Value.record(["kind": .string(kind), "name": .string(name), "arguments": .list(arguments)])
            guard self.pending.count < 256, let bytes = event.traceSize(limit: 524288 - self.pendingBytes) else {
                self.dropped += 1
                return
            }
            self.pendingBytes += bytes
            self.pending.append(event)
        }
    }

    public func isAttached(to candidate: LoomRustSession) -> Bool {
        runtime === candidate
    }

    public func detach() {
        runtime?.traceInput = nil
        runtime = nil
        pending.removeAll()
        pendingBytes = 0
    }

    public func reset() {
        detach()
        frames.removeAll()
        storage = 0
        cursor = 0
    }

    deinit { detach() }

    public static func snapshot(rows: [[String: Any]]) -> (geometry: [[Int]], content: Int?) {
        var hash = Hasher()
        for row in rows.prefix(512) {
            for key in ["kind", "id", "text"] { hash.combine(row[key] as? String) }
            hash.combine(row["depth"] as? Int)
            hash.combine(row["value"] as? Double)
            hash.combine(row["tappable"] as? Bool)
        }
        return (rows.prefix(512).compactMap { $0["frame"] as? [Int] }, rows.count > 512 ? nil : hash.finalize())
    }

    public func capture(size: CGSize, slots: [Value], scroll: Scroll?, scrollKey: Value?, rows: [[String: Any]]) {
        defer { pending.removeAll(); pendingBytes = 0 }
        let now = clock()
        guard let bytes = Value.list([.list(slots), scrollKey ?? .null]).traceSize(limit: 2 << 20) else {
            dropped += 1
            return
        }
        let layout = Self.snapshot(rows: rows)
        let sizeBytes = bytes + pendingBytes + 256 + layout.geometry.count * 80
        while let first = frames.first, now - first.time > Double(seconds) || frames.count >= 600 || storage + sizeBytes > 8 << 20 {
            storage -= frames.removeFirst().bytes
            cursor = max(0, cursor - 1)
        }
        frames.append(Frame(time: now, size: size, slots: slots, scroll: scroll, events: pending, geometry: layout.geometry, content: layout.content, bytes: sizeBytes))
        storage += sizeBytes
    }

    public func summary(recording: Bool) -> [String: Any] {
        ["frames": frames.count, "recording": recording, "seconds": seconds, "mode": live ? "local" : "mock", "dropped": dropped]
    }

    public static func masked(_ value: Value) -> Any {
        switch value {
        case .string(let text): return String(repeating: "x", count: text.count)
        case .list(let values): return values.map(masked)
        case .record(let fields):
            return fields.dictionary.sorted { $0.key < $1.key }.map { [String(repeating: "x", count: $0.key.count), masked($0.value)] }
        case .spans(let spans): return String(repeating: "x", count: spans.string.count)
        default: return value.json
        }
    }

    public static func maskedEvents(_ events: [Value]) -> [Any] {
        events.compactMap { event -> Any? in
            guard case let .record(fields) = event else { return nil }
            return ["kind": fields["kind"]?.asString ?? "", "arguments": masked(fields["arguments"] ?? .null)]
        }
    }

    public func export(to directory: URL? = nil) throws -> String {
        guard !frames.isEmpty else { throw LoomToolError("No recorded frames") }
        let rows = frames.map { frame -> [String: Any] in
            ["ms": Int((frame.time - frames[0].time) * 1000), "size": [Double(frame.size.width), Double(frame.size.height)],
             "state": frame.slots.map(Self.masked), "events": Self.maskedEvents(frame.events), "frames": frame.geometry]
        }
        let folder: URL
        if let directory {
            folder = directory
        } else {
            let home = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            folder = home.appendingPathComponent("Loom/Recordings", isDirectory: true)
        }
        #if os(Windows)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        #else
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        #endif
        let file = folder.appendingPathComponent(UUID().uuidString + ".json")
        let data = try JSONSerialization.data(withJSONObject: ["anonymized": true, "steps": rows], options: [.sortedKeys])
        #if os(Windows)
        try data.write(to: file, options: .atomic)
        #else
        guard FileManager.default.createFile(atPath: file.path, contents: data, attributes: [.posixPermissions: 0o600]) else {
            throw LoomToolError("Could not save recording")
        }
        #endif
        return file.path
    }

    public func replay(
        index: Int? = nil,
        direction: String? = nil,
        element: String? = nil,
        anonymize: Bool = false,
        recording: Bool,
        render: (Frame, [String: Value]) throws -> (snapshotRows: [[String: Any]], detailTree: [[String: Any]])
    ) throws -> [String: Any] {
        var next = index ?? 0
        if let direction {
            guard ["back", "forward"].contains(direction) else { throw LoomToolError("Expected back or forward") }
            next = cursor + (direction == "back" ? -1 : 1)
        }
        if next == -1 && direction == nil { next = frames.count - 1 }
        guard frames.indices.contains(next) else { throw LoomToolError("No frame at step \(next), retained \(frames.count)") }
        let frame = frames[next]
        let state = Dictionary(zip(document.state.map(\.name), frame.slots), uniquingKeysWith: { _, last in last })
        let rendered = try render(frame, state)
        cursor = next
        var reply = summary(recording: recording)
        reply["step"] = next
        reply["ms"] = Int((frame.time - frames[0].time) * 1000)
        reply["size"] = [Double(frame.size.width), Double(frame.size.height)]
        let layout = Self.snapshot(rows: rendered.snapshotRows)
        reply["complete"] = frame.content != nil && layout.content != nil
        reply["geometryMatched"] = frame.geometry == layout.geometry
        reply["matched"] = frame.content != nil && frame.content == layout.content && frame.geometry == layout.geometry
        let mask = anonymize || live
        reply["anonymized"] = mask
        reply["state"] = state.mapValues { mask ? Self.masked($0) : $0.json }
        reply["events"] = mask ? Self.maskedEvents(frame.events) : frame.events.map(\.json)
        reply["tree"] = mask ? rendered.detailTree.map { $0.filter { ["kind", "frame", "depth"].contains($0.key) } } : rendered.detailTree
        return reply
    }

    @_spi(LoomDesktop) public func recordScenario<Session: LoomTestScreen>(_ session: Session, width: Double?, step: Int, element: String?, anonymize: Bool,
                                                                           resize: (Session, Double) -> Void,
                                                                           render: (Frame, [String: Value]) throws -> (snapshotRows: [[String: Any]], detailTree: [[String: Any]])) throws -> [String: Any] {
        try session.playScenario()
        if let width { resize(session, width) }
        detach()
        return try replay(index: step, element: element, anonymize: anonymize, recording: false, render: render)
    }
}
