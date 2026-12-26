import Foundation
import LoomWireBytes

public indirect enum LoomAssetValue: Equatable {
    case null
    case bool(Bool)
    case int(Int)
    case double(Double)
    case string(String)
    case list([LoomAssetValue])
    case record([String: LoomAssetValue])

    public var foundationObject: Any {
        switch self {
        case .null: return NSNull()
        case let .bool(value): return value
        case let .int(value): return value
        case let .double(value): return value
        case let .string(value): return value
        case let .list(values): return values.map(\.foundationObject)
        case let .record(values): return values.mapValues(\.foundationObject)
        }
    }
}

public enum LoomAssetValuePayload {
    public struct Limits {
        public let inputBytes: Int
        public let nodes: Int
        public let depth: Int

        public var replyBytes: Int { 16 + nodes * 32 + inputBytes }

        public static let json = Limits(inputBytes: 64 << 10, nodes: 8192, depth: 24)
        public static let pluginMetadata = Limits(inputBytes: 2 << 20, nodes: 65_536, depth: 24)
        public static let storeRegistry = Limits(inputBytes: 4 << 20, nodes: 100_000, depth: 16)
        public static let storeBlob = Limits(inputBytes: (4 << 20) + (64 << 10), nodes: 500_001, depth: 17)
        public static let widgetState = Limits(inputBytes: 16 << 10, nodes: 4097, depth: 17)
        public static let widgetCallback = Limits(inputBytes: 1 << 20, nodes: 16_384, depth: 24)
        public static let widgetRenderMessage = Limits(inputBytes: 4 << 20, nodes: 65_536, depth: 24)
    }

    public enum Failure: Error {
        case malformed
    }

    private enum Tag: UInt32 {
        case null
        case no
        case yes
        case int
        case double
        case string
        case list
        case record
    }

    private static let magic: UInt32 = 0x3156_414c
    private static let nodeWords = 5
    private static let edgeWords = 3

    public static func encode(_ value: LoomAssetValue, limits: Limits) throws -> Data {
        var encoder = Encoder(limits: limits)
        _ = try encoder.append(value, depth: 0)

        let header = [magic, UInt32(encoder.nodeCount), UInt32(encoder.edgeCount), UInt32(encoder.pool.count)]
        var out = Data(capacity: 16 + (encoder.nodes.count + encoder.edges.count) * 4 + encoder.pool.count)
        for words in [header, encoder.nodes, encoder.edges] { LoomWireBytes.appendWords(words, to: &out) }
        out.append(contentsOf: encoder.pool)
        return out
    }

    public static func decode(_ bytes: Data, limits: Limits) throws -> LoomAssetValue {
        guard (16...limits.replyBytes).contains(bytes.count) else { throw Failure.malformed }
        let body = bytes.startIndex + 16
        let header = LoomWireBytes.words32(bytes, in: bytes.startIndex..<body)
        let (count, edgeCount, poolCount) = (Int(header[1]), Int(header[2]), Int(header[3]))
        guard header[0] == magic, (1...limits.nodes).contains(count), edgeCount == count - 1, poolCount <= limits.inputBytes,
              bytes.count == 16 + (count * nodeWords + edgeCount * edgeWords) * 4 + poolCount else {
            throw Failure.malformed
        }
        let poolStart = bytes.endIndex - poolCount
        let words = LoomWireBytes.words32(bytes, in: body..<poolStart)
        let pool = [UInt8](bytes[poolStart...])
        func string(_ offset: Int, _ length: Int) throws -> String {
            guard offset <= poolCount, length <= poolCount - offset,
                  let text = LoomWireBytes.text(pool[offset..<(offset + length)]) else { throw Failure.malformed }
            return text
        }

        var values: [LoomAssetValue] = []
        var depths: [Int] = []
        var used = [Bool](repeating: false, count: count)
        values.reserveCapacity(count)
        depths.reserveCapacity(count)
        var nextEdge = 0
        var nextString = 0
        for index in 0..<count {
            let node = index * nodeWords
            guard let tag = Tag(rawValue: words[node]) else { throw Failure.malformed }
            let first = Int(words[node + 1])
            let size = Int(words[node + 2])
            let bits = UInt64(words[node + 3]) | UInt64(words[node + 4]) << 32
            var depth = 0
            let value: LoomAssetValue
            switch tag {
            case .null, .no, .yes, .int, .double:
                guard first == 0, size == 0 else { throw Failure.malformed }
                switch tag {
                case .int:
                    guard let integer = Int(exactly: Int64(bitPattern: bits)) else { throw Failure.malformed }
                    value = .int(integer)
                case .double:
                    let number = Double(bitPattern: bits)
                    guard number.isFinite else { throw Failure.malformed }
                    value = .double(number)
                default:
                    guard bits == 0 else { throw Failure.malformed }
                    value = tag == .null ? .null : .bool(tag == .yes)
                }
            case .string:
                guard bits == 0, first == nextString else { throw Failure.malformed }
                value = .string(try string(first, size))
                nextString += size
            case .list, .record:
                guard bits == 0, first == nextEdge, size <= edgeCount - nextEdge, size <= index else { throw Failure.malformed }
                var record: [String: LoomAssetValue] = [:]
                var list: [LoomAssetValue] = []
                if tag == .record { record.reserveCapacity(size) }
                else { list.reserveCapacity(size) }
                for entry in first..<(first + size) {
                    let edge = count * nodeWords + entry * edgeWords
                    let child = Int(words[edge])
                    let keyStart = Int(words[edge + 1])
                    let keyLength = Int(words[edge + 2])
                    guard child < index, !used[child] else { throw Failure.malformed }
                    used[child] = true
                    depth = max(depth, depths[child] + 1)
                    guard depth <= limits.depth else { throw Failure.malformed }
                    if tag == .record {
                        guard keyStart == nextString else { throw Failure.malformed }
                        let key = try string(keyStart, keyLength)
                        nextString += keyLength
                        guard record.updateValue(values[child], forKey: key) == nil else { throw Failure.malformed }
                    } else {
                        guard keyStart == 0, keyLength == 0 else { throw Failure.malformed }
                        list.append(values[child])
                    }
                }
                nextEdge += size
                value = tag == .list ? .list(list) : .record(record)
            }
            values.append(value)
            depths.append(depth)
        }
        guard nextEdge == edgeCount, nextString == poolCount, let root = values.last else { throw Failure.malformed }
        return root
    }

    private struct Encoder {
        let limits: Limits
        var nodes: [UInt32] = []
        var edges: [UInt32] = []
        var pool: [UInt8] = []
        var remaining: Int
        var nodeCount: Int { nodes.count / nodeWords }
        var edgeCount: Int { edges.count / edgeWords }

        init(limits: Limits) {
            self.limits = limits
            remaining = limits.nodes
        }

        mutating func append(_ value: LoomAssetValue, depth: Int) throws -> Int {
            guard depth <= limits.depth, remaining > 0 else { throw Failure.malformed }
            remaining -= 1
            let index: Int
            switch value {
            case .null: index = node(.null)
            case let .bool(value): index = node(value ? .yes : .no)
            case let .int(value): index = node(.int, bits: UInt64(bitPattern: Int64(value)))
            case let .double(value):
                guard value.isFinite else { throw Failure.malformed }
                index = node(.double, bits: value.bitPattern)
            case let .string(value):
                let location = try string(value)
                index = node(.string, first: location.offset, count: location.count)
            case let .list(values):
                guard values.count <= remaining else { throw Failure.malformed }
                var children: [Int] = []
                children.reserveCapacity(values.count)
                for child in values { children.append(try append(child, depth: depth + 1)) }
                let start = edgeCount
                for child in children { edge(child, keyStart: 0, keyCount: 0) }
                index = node(.list, first: start, count: children.count)
            case let .record(values):
                guard values.count <= remaining else { throw Failure.malformed }
                let keys = values.keys.sorted()
                var children: [Int] = []
                children.reserveCapacity(keys.count)
                for key in keys {
                    guard let value = values[key] else { throw Failure.malformed }
                    children.append(try append(value, depth: depth + 1))
                }
                let start = edgeCount
                for (key, child) in zip(keys, children) {
                    let location = try string(key)
                    edge(child, keyStart: location.offset, keyCount: location.count)
                }
                index = node(.record, first: start, count: children.count)
            }
            return index
        }

        mutating func string(_ text: String) throws -> (offset: Int, count: Int) {
            let count = text.utf8.count
            let offset = pool.count
            guard count <= limits.inputBytes - offset else { throw Failure.malformed }
            pool.append(contentsOf: text.utf8)
            return (offset, count)
        }

        mutating func node(_ tag: Tag, first: Int = 0, count: Int = 0, bits: UInt64 = 0) -> Int {
            let index = nodeCount
            nodes += [tag.rawValue, UInt32(first), UInt32(count), UInt32(truncatingIfNeeded: bits), UInt32(bits >> 32)]
            return index
        }

        mutating func edge(_ child: Int, keyStart: Int, keyCount: Int) {
            edges += [UInt32(child), UInt32(keyStart), UInt32(keyCount)]
        }
    }
}
