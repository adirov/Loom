public struct LoomMediaSource: Equatable {
    public static let dataMarker = "data"

    public let kind: String
    public let name: String
    public let isData: Bool
    public let flags: [String]
    public let loop: Bool
    public let once: Bool
    public let still: Bool
    public let last: Bool
    public let playing: Bool
    public let autoplay: Bool
    public let from: Int?
    public let to: Int?
    public let replay: String?
    public let frameTriggers: [Int]

    public init?(_ source: String) {
        var parts = source.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        guard parts.count >= 2, !parts[0].isEmpty else { return nil }
        kind = parts.removeFirst()
        isData = parts.count >= 2 && parts[0] == Self.dataMarker
        if isData { parts.removeFirst() }
        name = parts.removeFirst()
        guard !name.isEmpty else { return nil }
        flags = parts
        var options: [String: String] = [:]
        var triggers = Set<Int>()
        for flag in parts {
            guard let equals = flag.firstIndex(of: "=") else { continue }
            let key = String(flag[..<equals])
            let value = String(flag[flag.index(after: equals)...])
            options[key] = value
            if key == "at" {
                for item in value.split(separator: ",") {
                    if let frame = Int(item), frame >= 0 { triggers.insert(frame) }
                }
            }
        }
        frameTriggers = triggers.sorted()
        loop = parts.contains("loop")
        once = parts.contains("once")
        still = parts.contains("still")
        last = parts.contains("last")
        playing = !parts.contains("paused")
        autoplay = !parts.contains("manual")
        from = options["from"].flatMap { Int($0) }.map { max(0, $0) }
        to = options["to"].flatMap { Int($0) }.map { max(0, $0) }
        replay = options["play"]
    }

    public var dataID: String? { isData ? name : nil }

    public var identity: String { isData ? "\(kind):\(Self.dataMarker):\(name)" : "\(kind):\(name)" }

    public func frameRange(count: Int) -> ClosedRange<Int>? {
        guard count > 0 else { return nil }
        let final = count - 1
        let start = min(from ?? 0, final)
        let end = min(to ?? final, final)
        let range = start <= end ? start...end : end...start
        return last ? range.upperBound...range.upperBound : range
    }

    public func frameTriggers(count: Int) -> [Int] {
        guard count > 0 else { return [] }
        return frameTriggers.filter { $0 < count }
    }
}

public enum LoomMediaPlaybackEvent {
    public static func ended(frame: Int) -> Value {
        .record(["event": .string("end"), "frame": .int(frame)])
    }

    public static func looped(frame: Int) -> Value {
        .record(["event": .string("loop"), "frame": .int(frame)])
    }

    public static func reached(frame: Int) -> Value {
        .record(["event": .string("frame"), "frame": .int(frame)])
    }

    public static func failed() -> Value {
        .record(["event": .string("failed")])
    }

    public static func loaded(frames: Int) -> Value {
        .record(["event": .string("load"), "frames": .int(frames)])
    }
}
