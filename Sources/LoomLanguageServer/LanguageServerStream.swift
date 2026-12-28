import Foundation
import LoomCore

struct LoomServerFrames {
    enum Item: Equatable {
        case message(Data)
        case tooLarge(Int)
        case broken
    }

    static let maxHeaderBytes = 4096
    static let maxMessageBytes = 8 << 20
    private var buffer = Data()
    private var skipped = 0
    private(set) var isBroken = false

    mutating func append(_ data: Data) -> [Item] {
        guard !isBroken else { return [] }
        var items: [Item] = [], data = data
        if skipped > 0 {
            let count = min(skipped, data.count)
            data = Data(data.dropFirst(count))
            skipped -= count
        }
        buffer.append(data)
        while !buffer.isEmpty {
            guard let end = buffer.range(of: Data("\r\n\r\n".utf8)) else {
                if buffer.count > Self.maxHeaderBytes { items.append(fail()) }
                break
            }
            guard end.lowerBound - buffer.startIndex <= Self.maxHeaderBytes, let length = Self.length(buffer[buffer.startIndex..<end.lowerBound]) else {
                items.append(fail())
                break
            }
            let available = buffer.endIndex - end.upperBound
            if length > Self.maxMessageBytes {
                items.append(.tooLarge(length))
                skipped = max(0, length - available)
                buffer = Data(buffer.dropFirst(end.upperBound - buffer.startIndex + min(available, length)))
                continue
            }
            guard available >= length else { break }
            items.append(.message(Data(buffer[end.upperBound..<end.upperBound + length])))
            buffer = Data(buffer[(end.upperBound + length)...])
        }
        return items
    }

    private mutating func fail() -> Item {
        isBroken = true
        buffer = Data()
        return .broken
    }

    private static func length(_ header: Data) -> Int? {
        for line in String(decoding: header, as: UTF8.self).components(separatedBy: "\r\n") {
            let parts = line.split(separator: ":", maxSplits: 1)
            guard parts.count == 2, parts[0].lowercased() == "content-length" else { continue }
            guard let value = Int(parts[1].trimmingCharacters(in: .whitespaces)), value >= 0 else { return nil }
            return value
        }
        return nil
    }

    static func frame(_ message: [String: Any]) -> Data {
        let body = (try? JSONSerialization.data(withJSONObject: message)) ?? Data()
        return Data("Content-Length: \(body.count)\r\n\r\n".utf8) + body
    }
}

extension LoomLanguageServer {
    static func message(_ item: LoomServerFrames.Item) -> [String: Any] {
        switch item {
        case let .message(data):
            guard let value = LoomJSON.decodeUTF8(data, maxBytes: LoomServerFrames.maxMessageBytes, maxNodes: 200_000, maxDepth: 48)?.json else { return ["failure": -32700, "text": "The message is not valid JSON in UTF-8"] }
            return value as? [String: Any] ?? ["failure": -32600, "text": "A message is one JSON object"]
        case let .tooLarge(count): return ["failure": -32600, "text": "The message has \(count) bytes, the limit is \(LoomServerFrames.maxMessageBytes)"]
        case .broken: return ["failure": -32700, "text": "Expected a Content-Length header"]
        }
    }
}
