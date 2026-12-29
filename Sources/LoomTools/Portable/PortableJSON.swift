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
        let resolved = url.resolvedFile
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

    typealias Fields = LoomRecordFields

    static func decode<T: Decodable>(_ type: T.Type, file: URL, _ make: ((Data) throws -> T)? = nil) throws -> T {
        let bytes = try readBytes(file, limit: maxMetadataBytes)
        if let make {
            do { return try make(bytes) }
            catch {
                _ = try checked(type, bytes)
                throw error
            }
        }
        return try checked(type, bytes)
    }

    private static func checked<T: Decodable>(_ type: T.Type, _ bytes: Data) throws -> T {
        guard LoomJSON.decodeUTF8(bytes, maxBytes: maxMetadataBytes, maxNodes: maxMetadataNodes, maxDepth: maxMetadataDepth, uniqueKeys: true) != nil else {
            throw LoomToolError("Invalid JSON")
        }
        return try JSONDecoder().decode(type, from: bytes)
    }
}

extension Value {
    public init(json: Any) {
        switch json {
        #if canImport(Darwin)
        case let n as NSNumber where CFGetTypeID(n) == CFBooleanGetTypeID(): self = .bool(n.boolValue)
        #else
        case let n as NSNumber where String(cString: n.objCType) == "c": self = .bool(n.boolValue)
        #endif
        case let n as NSNumber: self = n.doubleValue == n.doubleValue.rounded() && abs(n.doubleValue) < 1e15 ? .int(n.intValue) : .double(n.doubleValue)
        case let s as String: self = .string(s)
        case let a as [Any]: self = .list(a.map { Value(json: $0) })
        case let d as [String: Any]: self = .record(d.mapValues { Value(json: $0) })
        default: self = .null
        }
    }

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
