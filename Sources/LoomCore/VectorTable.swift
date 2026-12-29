import CLoomBridge
import Foundation
import LoomBridge

public final class LoomVectorTable {
    public struct FormatError: Error, CustomStringConvertible {
        public let description: String
    }

    public enum Scaling: UInt8 {
        case vector = 0
        case raster = 1
    }

    public struct Entry {
        public var name: String
        public var vector: LoomVector
        public var scaling: Scaling

        public init(name: String, vector: LoomVector, scaling: Scaling = .vector) {
            self.name = name
            self.vector = vector
            self.scaling = scaling
        }
    }

    public static let magic: [UInt8] = Array("LVT2".utf8)
    public static let maxEntries = 16_384
    public static let maxBytes = 64 << 20
    public static let maxNameBytes = 128
    public static let maxIconSetEntries = 512
    public static let maxIconSetBytes = 2 << 20

    private static let empty: [UInt8] = [0]

    private let bytes: [UInt8]
    private let rust: LoomBridgeObject
    private let limits: VectorLimits
    private let lock = NSLock()
    private var decoded: [Int: LoomVector] = [:]
    private var rejected: Set<Int> = []
    public let count: Int

    public var names: [String] {
        guard count > 0, let raw = try? rust.use({ try loom_vector_table_names($0, bytes, bytes.count).bytes() }) else { return [] }
        var out: [String] = [], at = 0
        out.reserveCapacity(count)
        while at < raw.count {
            let length = Int(raw[at]); at += 1
            guard length <= raw.count - at else { break }
            out.append(String(decoding: raw[at ..< at + length], as: UTF8.self))
            at += length
        }
        return out
    }

    public static let scalingAttribute = "data-loom-scaling"

    public static func scaling(ofSVG text: String) -> Scaling? {
        var scaling: UInt8 = 0
        guard loom_vector_scaling(text, text.utf8.count, &scaling) == LOOM_BRIDGE_DONE else { return nil }
        return Scaling(rawValue: scaling)
    }

    public static func isValidName(_ name: String) -> Bool { loom_vector_table_is_valid_name(name, name.utf8.count) }

    public static func encode(_ entries: [(name: String, vector: LoomVector)]) throws -> [UInt8] {
        try encode(entries.map { Entry(name: $0.name, vector: $0.vector) })
    }

    public static func encode(_ entries: [Entry]) throws -> [UInt8] {
        var input: [UInt8] = []
        appendU32(&input, UInt32(min(entries.count, maxEntries + 1)))
        if entries.count <= maxEntries {
            for entry in entries {
                let name = entry.name.utf8, body = entry.vector.encoded()
                appendU32(&input, UInt32(name.count))
                input.append(contentsOf: name)
                input.append(entry.scaling.rawValue)
                appendU32(&input, UInt32(body.count))
                input.append(contentsOf: body)
            }
        }
        let answer = loom_vector_table_encode(input, input.count)
        input = []
        guard answer.state == LOOM_BRIDGE_DONE, let output = try? LoomBridgeAnswer(id: answer.id, length: answer.length, state: answer.state).bytes() else { throw FormatError(description: "cannot encode vector table") }
        guard answer.reason == 0 else { throw FormatError(description: String(decoding: output, as: UTF8.self)) }
        return output
    }

    public init(bytes: [UInt8], limits: VectorLimits = .app) throws {
        let answer = loom_vector_table_open(bytes.isEmpty ? Self.empty : bytes, bytes.count)
        guard answer.state == LOOM_BRIDGE_DONE else { throw FormatError(description: "not a vector table") }
        guard answer.reason == 0 else { throw FormatError(description: String(decoding: (try? LoomBridgeAnswer(id: answer.id, length: answer.length, state: answer.state).bytes()) ?? [], as: UTF8.self)) }
        (self.bytes, self.rust, self.count, self.limits) = (bytes, try LoomBridgeObject(answer), answer.length, limits)
    }

    private func lookup(_ name: String) -> LoomVectorTableEntry {
        rust.use { loom_vector_table_lookup($0, bytes, bytes.count, name, name.utf8.count) }
    }

    public func contains(_ name: String) -> Bool {
        rust.use { loom_vector_table_contains($0, bytes, bytes.count, name, name.utf8.count) }
    }

    public func scaling(named name: String) -> Scaling? {
        let entry = lookup(name)
        return entry.found ? Scaling(rawValue: entry.scaling) : nil
    }

    public func vector(named name: String) -> LoomVector? {
        let entry = lookup(name)
        guard entry.found else { return nil }
        let index = Int(entry.index)
        lock.lock()
        defer { lock.unlock() }
        if let hit = decoded[index] { return hit }
        if rejected.contains(index) { return nil }
        let start = Int(entry.start), end = start + Int(entry.length)
        guard end <= bytes.count, let vector = try? LoomVector.decode(Array(bytes[start ..< end]), limits: limits) else {
            rejected.insert(index)
            return nil
        }
        decoded[index] = vector
        return vector
    }

    private static func appendU32(_ out: inout [UInt8], _ value: UInt32) {
        out += [UInt8(value & 0xff), UInt8((value >> 8) & 0xff), UInt8((value >> 16) & 0xff), UInt8(value >> 24)]
    }
}
