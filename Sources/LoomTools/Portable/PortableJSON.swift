import Foundation
import LoomCore

enum LoomPortableJSON {
    static let maxMetadataBytes = 2 << 20
    static let maxMetadataNodes = 65_536
    static let maxMetadataDepth = 24

    static func readBytes(_ url: URL, limit: Int) throws -> Data {
        #if canImport(Darwin)
        let fd = open(url.path, O_RDONLY | O_CLOEXEC | O_NONBLOCK)
        guard fd >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { file.closeFile() }
        var details = stat()
        guard fstat(fd, &details) == 0, details.st_mode & S_IFMT == S_IFREG,
              details.st_size > 0, details.st_size <= limit else {
            throw LoomToolError("Invalid file size or type")
        }
        let bytes = file.readData(ofLength: limit + 1)
        guard bytes.count <= limit else { throw LoomToolError("File exceeds its size limit") }
        return bytes
        #else
        let resolved = url.standardizedFileURL.resolvingSymlinksInPath()
        let info = try resolved.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
        guard info.isRegularFile == true, let size = info.fileSize, size > 0, size <= limit else {
            throw LoomToolError("Invalid file size or type")
        }
        let file = try FileHandle(forReadingFrom: resolved)
        defer { file.closeFile() }
        let bytes = file.readData(ofLength: limit + 1)
        guard bytes.count <= limit else { throw LoomToolError("File exceeds its size limit") }
        return bytes
        #endif
    }

    static func read(_ url: URL) throws -> Value {
        let bytes = try readBytes(url, limit: maxMetadataBytes)
        guard let value = LoomJSON.decodeUTF8(bytes, maxBytes: maxMetadataBytes, maxNodes: maxMetadataNodes, maxDepth: maxMetadataDepth) else {
            throw LoomToolError("Invalid JSON")
        }
        return value
    }

    struct Mismatch: Error {}

    struct Fields {
        private let record: LoomRecord

        init(_ value: Value) throws {
            guard case let .record(record) = value else { throw Mismatch() }
            self.record = record
        }

        func value(_ key: String) throws -> Value {
            guard let value = record[key] else { throw Mismatch() }
            return value
        }

        func text(_ key: String) throws -> String { try LoomPortableJSON.text(value(key)) }

        func list<T>(_ key: String, _ make: (Value) throws -> T) throws -> [T] { try LoomPortableJSON.list(value(key), make) }

        func integer(_ key: String) throws -> Int {
            guard case let .int(number) = try value(key) else { throw Mismatch() }
            return Int(number)
        }

        func flag(_ key: String) throws -> Bool {
            guard case let .bool(flag) = try value(key) else { throw Mismatch() }
            return flag
        }

        func optional<T>(_ key: String, _ make: (Value) throws -> T) throws -> T? {
            try record[key].flatMap { $0.isNull ? nil : try make($0) }
        }
    }

    static func text(_ value: Value) throws -> String {
        guard case let .string(text) = value else { throw Mismatch() }
        return text
    }

    static func list<T>(_ value: Value, _ make: (Value) throws -> T) throws -> [T] {
        guard case let .list(items) = value else { throw Mismatch() }
        return try items.map(make)
    }

    static func decode<T: Decodable>(_ type: T.Type, file: URL, _ make: ((Value) throws -> T)? = nil) throws -> T {
        let bytes = try readBytes(file, limit: maxMetadataBytes)
        if let make, let value = LoomJSON.decodeUTF8(bytes, maxBytes: maxMetadataBytes, maxNodes: maxMetadataNodes, maxDepth: maxMetadataDepth, uniqueKeys: true, strict: true),
           let made = try? make(value) {
            return made
        }
        guard LoomJSON.decodeUTF8(bytes, maxBytes: maxMetadataBytes, maxNodes: maxMetadataNodes, maxDepth: maxMetadataDepth, uniqueKeys: true) != nil else {
            throw LoomToolError("Invalid JSON")
        }
        return try JSONDecoder().decode(type, from: bytes)
    }
}

extension Value {
    public var json: Any {
        switch self {
        case .null: return NSNull()
        case let .bool(b): return b
        case let .int(i): return i
        case let .double(d): return d.isFinite ? d : (d.isNaN ? "nan" : (d > 0 ? "infinity" : "-infinity"))
        case let .string(s): return s
        case let .list(l): return l.map { $0.json }
        case let .record(r): return r.dictionary.mapValues { $0.json }
        case let .spans(s): return s.asValueList().json
        }
    }
}
