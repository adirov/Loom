import CLoomBridge
import LoomBridge
import Foundation

public struct LoomShaderInfo: Equatable {
    public var name: String
    public var kind: String
    public var argCount: Int
    public var colorArgs: [Int]
    public var source: String
    public var line: Int
    public var program: Value?

    public init(name: String, kind: String, argCount: Int, colorArgs: [Int], source: String, line: Int) {
        self.name = name
        self.kind = kind
        self.argCount = argCount
        self.colorArgs = colorArgs
        self.source = source
        self.line = line
    }

    public var value: Value {
        var fields: [String: Value] = ["source": .string(source), "kind": .string(kind), "args": .int(argCount), "colors": .list(colorArgs.map { .int($0) }), "line": .int(line)]
        if let program { fields["program"] = program }
        return .record(fields)
    }

    public init?(name: String, value: Value) {
        guard case let .record(r) = value, let source = r["source"]?.text, let kind = r["kind"]?.text else { return nil }
        self.init(name: name, kind: kind, argCount: r["args"]?.asInt ?? 0, colorArgs: (r["colors"]?.asList ?? []).map { $0.asInt ?? 0 }, source: source, line: r["line"]?.asInt ?? 1)
        program = r["program"]
    }
}

public enum LoomShaderCode {
    public static let curated: Set<String> = ["identity", "grayscale", "tint", "shimmer", "wave", "pixellate", "mosaic", "ripple", "aurora", "meshGradient", "blob", "glow", "noise", "gradient", "atlas", "quad", "scatter"]
    public static let instanced: Set<String> = ["atlas", "quad"]
    public static let scattered: Set<String> = ["scatter"]
    public static let maxScatterBlocks = 65536
    public static let maxAppScatterBlocks = 1_048_576
    public static let maxUntrustedArgument: Float = 64
    public static let maxInstances = 512
    public static let maxAppInstances = 16384

    public static func program(_ info: LoomShaderInfo) -> LoomShaderProgram? {
        guard loom_shader_valid_name(info.name, info.name.utf8.count), let value = info.program, let program = try? LoomShaderProgram(value: value), program.kind.rawValue == info.kind else { return nil }
        return program
    }

    public static func portable(_ info: LoomShaderInfo) -> LoomShaderInfo? {
        guard let program = program(info) else { return nil }
        var checked = info
        checked.source = program.metalSource(name: info.name)
        guard !checked.source.isEmpty else { return nil }
        return checked
    }

    public static func shaders(in meta: LoomRecord) -> [LoomShaderInfo] {
        guard case let .record(r)? = meta["shaders"] else { return [] }
        return r.keys.sorted().compactMap { name in
            r[name].flatMap { LoomShaderInfo(name: name, value: $0) }
        }
    }

    package static func metal(_ shaders: [LoomShaderInfo], file: String, build: Bool) throws -> [UInt8] {
        let blocks = shaders.map { Value.list([.int($0.line), .string($0.source)]) }
        let input = LoomRustPacket(.list([.string(file), .list(blocks)])).bytes
        return try loom_shader_source(build ? 1 : 0, input, input.count).bytes()
    }

    public static func program(_ shaders: [LoomShaderInfo], file: String = "screen.loom") -> String {
        guard let bytes = try? metal(shaders, file: file, build: false) else { return "" }
        return String(decoding: bytes, as: UTF8.self)
    }

    public static func firstError(_ log: String, file: String = "screen.loom") -> (line: Int, column: Int, message: String)? {
        let input = Array(file.utf8) + log.utf8
        guard let reply = try? loom_shader_diagnostic(UInt64(file.utf8.count), input, input.count).bytes() else { return nil }
        let parts = reply.split(separator: 10, maxSplits: 2, omittingEmptySubsequences: false)
        guard parts.count == 3, let line = Int(String(decoding: parts[0], as: UTF8.self)),
              let column = Int(String(decoding: parts[1], as: UTF8.self)) else { return nil }
        return (line, column, String(decoding: parts[2], as: UTF8.self))
    }

    public static let header = String(program([]).dropLast())
}

public struct LoomScatterGrid: Equatable {
    public let columns: Int
    public let rows: Int
    public let block: Double

    public var count: Int { columns * rows }
    public var slot: [Float] { [Float(columns), Float(rows), Float(block), 0] }

    private init?(_ grid: LoomShaderGrid) {
        guard grid.columns > 0 else { return nil }
        (columns, rows, block) = (grid.columns, grid.rows, grid.block)
    }

    public init?(width: Double, height: Double, block: Double, limit: Int) {
        self.init(loom_shader_grid(width, height, block, max(0, limit)))
    }

    public init?(name: String, width: Double, height: Double, block: Double, requestedLimit: Float, trusted: Bool) {
        guard LoomShaderCode.scattered.contains(name) else { return nil }
        self.init(loom_shader_scatter(width, height, block, requestedLimit, trusted))
    }
}
