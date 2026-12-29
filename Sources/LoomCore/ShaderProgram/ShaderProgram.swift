import Foundation
import CLoomBridge
import LoomBridge

public struct LoomShaderType: Hashable, Sendable, CustomStringConvertible {
    public enum Scalar: Int, Sendable {
        case float, int, uint, bool
    }

    public var scalar: Scalar
    public var size: Int
    public var columns: Int
    public var count: Int

    public init(_ scalar: Scalar, _ size: Int = 1, columns: Int = 1, count: Int = 0) {
        self.scalar = scalar
        self.size = size
        self.columns = columns
        self.count = count
    }

    public static let float = LoomShaderType(.float)
    public static let float2 = LoomShaderType(.float, 2)
    public static let float3 = LoomShaderType(.float, 3)
    public static let float4 = LoomShaderType(.float, 4)
    public static let int = LoomShaderType(.int)
    public static let uint = LoomShaderType(.uint)
    public static let bool = LoomShaderType(.bool)

    public static func vector(_ scalar: Scalar, _ size: Int) -> LoomShaderType { LoomShaderType(scalar, size) }
    public static func matrix(_ size: Int) -> LoomShaderType { LoomShaderType(.float, size, columns: size) }

    public var isArray: Bool { count > 0 }
    public var isMatrix: Bool { columns > 1 && count == 0 }
    public var isScalar: Bool { size == 1 && columns == 1 && count == 0 }
    public var isVector: Bool { size > 1 && columns == 1 && count == 0 }
    public var isNumeric: Bool { scalar != .bool && count == 0 }
    public var isFloating: Bool { scalar == .float && count == 0 }
    public var isInteger: Bool { (scalar == .int || scalar == .uint) && columns == 1 && count == 0 }
    public var element: LoomShaderType { isArray ? LoomShaderType(scalar, size, columns: columns) : isMatrix ? LoomShaderType(scalar, size) : LoomShaderType(scalar) }
    public var components: Int { size * columns * max(count, 1) }
    public func with(_ scalar: Scalar) -> LoomShaderType { LoomShaderType(scalar, size, columns: columns, count: count) }

    public var isValid: Bool {
        guard (1 ... 4).contains(size), count >= 0, count <= LoomShaderLimits.arrayLength else { return false }
        if columns == 1 { return true }
        return scalar == .float && columns == size && size >= 2
    }

    public var description: String {
        let base: String
        switch scalar {
        case .float: base = "float"
        case .int: base = "int"
        case .uint: base = "uint"
        case .bool: base = "bool"
        }
        let shape = columns > 1 ? "\(base)\(columns)x\(size)" : size > 1 ? "\(base)\(size)" : base
        return count > 0 ? "\(shape)[\(count)]" : shape
    }
}

public enum LoomShaderLimits {
    public static let arrayLength = 256
    public static let functions = 128
    public static let locals = 1024
    public static let nodes = 200_000
    public static let depth = 64
}

public enum LoomShaderKind: String, CaseIterable, Sendable {
    case color, distortion, layer, fill, instance, material, place

    public var returnType: LoomShaderType { self == .distortion ? .float2 : self == .place ? .matrix(4) : .float4 }
}

public enum LoomShaderInput: Int, CaseIterable, Sendable {
    case position, color, size, time, scale, targetSize
    case instanceUV, instanceCellUV, instanceOpacity, instanceCell, instanceIndex, instanceArgs, instanceCellRect, instanceCellBox
    case surfaceWorld, surfaceNormal, surfaceColor, surfaceView, surfaceScreen
    case camera, light, viewport
    case surfaceLocal, surfaceLocalNormal, surfaceLocalView, surfaceModel

    public var type: LoomShaderType {
        switch self {
        case .position, .size, .targetSize, .instanceUV, .instanceCellUV, .surfaceScreen, .viewport: .float2
        case .time, .scale, .instanceOpacity, .instanceCell, .instanceIndex: .float
        case .surfaceModel: .matrix(3)
        case .color, .instanceArgs, .instanceCellRect, .instanceCellBox, .surfaceColor, .camera, .light: .float4
        case .surfaceWorld, .surfaceNormal, .surfaceView, .surfaceLocal, .surfaceLocalNormal, .surfaceLocalView: .float3
        }
    }

    public func available(in kind: LoomShaderKind) -> Bool {
        switch self {
        case .position: kind != .material && kind != .place
        case .color: kind == .color
        case .size, .targetSize: kind != .material
        case .time, .scale: true
        case .instanceUV, .instanceCellUV: kind == .instance
        case .instanceOpacity, .instanceCell, .instanceIndex, .instanceArgs, .instanceCellRect, .instanceCellBox: kind == .instance || kind == .place
        case .surfaceWorld, .surfaceNormal, .surfaceColor, .surfaceView, .surfaceScreen, .camera, .light, .viewport, .surfaceLocal, .surfaceLocalNormal, .surfaceLocalView, .surfaceModel: kind == .material
        }
    }
}

public enum LoomShaderImage: Int, CaseIterable, Sendable {
    case input0, input1, layer, source

    public func available(in kind: LoomShaderKind) -> Bool {
        switch self {
        case .input0, .input1: kind != .place
        case .layer: kind == .layer
        case .source: kind != .material && kind != .instance && kind != .place
        }
    }
}

public enum LoomShaderUnary: Int, Sendable {
    case negate, not, bitNot
}

public enum LoomShaderBinary: Int, Sendable {
    case add, subtract, multiply, divide, remainder
    case less, lessEqual, greater, greaterEqual, equal, notEqual
    case and, or
    case bitAnd, bitOr, bitXor, shiftLeft, shiftRight
}

public enum LoomShaderIntrinsic: Int, CaseIterable, Sendable {
    case abs, sign, floor, ceil, round, trunc, fract, sqrt, rsqrt, exp, exp2, log, log2
    case sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, saturate, radians, degrees
    case fwidth, dfdx, dfdy
    case length, normalize, distance, dot, cross, reflect, refract, faceforward
    case pow, atan2, fmod, mod, min, max, step, clamp, mix, smoothstep, fma
    case transpose, determinant

    private static let names = allCases.map { String(describing: $0) }
    public var name: String { Self.names[rawValue] }

    public static let byName: [String: LoomShaderIntrinsic] = Dictionary(uniqueKeysWithValues: allCases.map { ($0.name, $0) })

    public var arity: Int {
        switch self {
        case .distance, .dot, .cross, .reflect, .pow, .atan2, .fmod, .mod, .min, .max, .step: 2
        case .refract, .faceforward, .clamp, .mix, .smoothstep, .fma: 3
        default: 1
        }
    }

    public var acceptsIntegers: Bool { self == .abs || self == .min || self == .max || self == .clamp }

    public func result(_ args: [LoomShaderType]) -> LoomShaderType? {
        guard args.count == arity, let first = args.first else { return nil }
        if self == .transpose { return first.isMatrix ? first : nil }
        if self == .determinant { return first.isMatrix ? .float : nil }
        guard args.allSatisfy({ $0 == first }), first.columns == 1, first.count == 0 else {
            if self == .refract, args.count == 3, args[0] == args[1], args[0].isFloating, args[0].columns == 1, args[2] == .float { return args[0] }
            return nil
        }
        if first.scalar != .float { return acceptsIntegers && first.scalar != .bool ? first : nil }
        switch self {
        case .length, .distance, .dot: return .float
        case .cross: return first == .float3 ? first : nil
        case .reflect, .faceforward, .normalize: return first.isVector ? first : nil
        case .refract: return nil
        default: return first
        }
    }
}

public indirect enum LoomShaderExpr: Hashable, Sendable {
    case float(Float)
    case int(Int32)
    case uint(UInt32)
    case bool(Bool)
    case local(Int)
    case global(Int)
    case input(LoomShaderInput)
    case argument(LoomShaderExpr)
    case unary(LoomShaderUnary, LoomShaderExpr)
    case binary(LoomShaderBinary, LoomShaderExpr, LoomShaderExpr)
    case select(LoomShaderExpr, LoomShaderExpr, LoomShaderExpr)
    case call(Int, [LoomShaderExpr])
    case intrinsic(LoomShaderIntrinsic, [LoomShaderExpr])
    case construct(LoomShaderType, [LoomShaderExpr])
    case convert(LoomShaderType.Scalar, LoomShaderExpr)
    case swizzle(LoomShaderExpr, [Int])
    case index(LoomShaderExpr, LoomShaderExpr)
    case sample(LoomShaderImage, LoomShaderExpr, LoomShaderExpr?)
}

public enum LoomShaderPathStep: Hashable, Sendable {
    case swizzle([Int])
    case index(LoomShaderExpr)
}

public indirect enum LoomShaderStmt: Hashable, Sendable {
    case assign(Int, [LoomShaderPathStep], LoomShaderExpr)
    case branch(LoomShaderExpr, [LoomShaderStmt], [LoomShaderStmt])
    case loop(Int, start: Int32, count: Int, step: Int32, [LoomShaderStmt])
    case result(LoomShaderExpr?)
    case exit
    case skip
}

public struct LoomShaderFunction: Hashable, Sendable {
    public var parameters: Int
    public var locals: [LoomShaderType]
    public var returns: LoomShaderType
    public var body: [LoomShaderStmt]

    public init(parameters: Int, locals: [LoomShaderType], returns: LoomShaderType, body: [LoomShaderStmt]) {
        self.parameters = parameters
        self.locals = locals
        self.returns = returns
        self.body = body
    }
}

public struct LoomShaderProgram: Hashable, Sendable {
    public var kind: LoomShaderKind {
        didSet { storage = Storage(fields) }
    }
    private var storage: Storage
    private var fields: Fields {
        get { storage.fields() }
        set { storage = Storage(newValue) }
    }
    public var globals: [LoomShaderType] {
        get { fields.globals }
        set { fields.globals = newValue }
    }
    public var globalValues: [[LoomShaderExpr]] {
        get { fields.globalValues }
        set { fields.globalValues = newValue }
    }
    public var functions: [LoomShaderFunction] {
        get { fields.functions }
        set { fields.functions = newValue }
    }

    public init(kind: LoomShaderKind, globals: [LoomShaderType], globalValues: [[LoomShaderExpr]], functions: [LoomShaderFunction]) {
        self.kind = kind
        storage = Storage(Fields(globals: globals, globalValues: globalValues, functions: functions))
    }

    public init(value: Value) throws {
        let (kind, object) = try Self.read(value, mode: .document)
        self.kind = kind
        storage = Storage(object)
    }

    public var entry: LoomShaderFunction { functions[functions.count - 1] }
    public static func == (a: Self, b: Self) -> Bool { a.kind == b.kind && a.fields == b.fields }
    public func hash(into hasher: inout Hasher) { hasher.combine(kind); hasher.combine(fields) }

    func compiled() throws -> LoomBridgeObject { try storage.program { try Self.read(value, mode: .typed).1 } }
    public func validate() throws { _ = try compiled() }

    public var work: Double {
        guard let program = try? compiled() else { return .infinity }
        return withExtendedLifetime(program) { loom_shader_work(program.id) }
    }

    private func sourceProgram() -> LoomBridgeObject? {
        if let program = try? compiled() { return program }
        return try? Self.read(value, mode: .emission).1
    }

    public func metalSource(name: String) -> String {
        guard LoomShaderCode.isIdentifier(name), let program = sourceProgram() else { return "" }
        let name = Array(name.utf8)
        return withExtendedLifetime(program) {
            let result = loom_shader_metal(program.id, name, name.count)
            return (try? String(decoding: result.bytes(), as: UTF8.self)) ?? ""
        }
    }

    public func wgslSource() -> String {
        guard let program = sourceProgram() else { return "" }
        return withExtendedLifetime(program) {
            (try? String(decoding: loom_shader_wgsl(program.id).bytes(), as: UTF8.self)) ?? ""
        }
    }

    private struct Fields: Hashable, Sendable {
        var globals: [LoomShaderType]
        var globalValues: [[LoomShaderExpr]]
        var functions: [LoomShaderFunction]
    }

    private final class Storage: @unchecked Sendable {
        private let lock = NSRecursiveLock()
        private var materialized: Fields?
        private var object: LoomBridgeObject?

        init(_ fields: Fields) { materialized = fields }
        init(_ program: LoomBridgeObject) { object = program }

        func program(_ make: () throws -> LoomBridgeObject) throws -> LoomBridgeObject {
            try lock.withLock {
                if let object { return object }
                let made = try make()
                object = made
                return made
            }
        }

        func fields() -> Fields {
            lock.withLock {
                if let materialized { return materialized }
                guard let object, let words = try? loom_shader_fields(object.id).numbers() else {
                    return Fields(globals: [], globalValues: [], functions: [])
                }
                let view = View(words)
                guard let result = try? view.fields() else { return Fields(globals: [], globalValues: [], functions: []) }
                materialized = result
                return result
            }
        }
    }
}

extension LoomShaderProgram {
    public func hostWords() throws -> [UInt32] {
        let info = try compiled()
        let words = try withExtendedLifetime(info) { try loom_shader_words(info.id).numbers() }
        guard words.first != 0 else {
            throw LoomShaderProgramError(String(decoding: words.dropFirst().map { UInt8(truncatingIfNeeded: $0) }, as: UTF8.self))
        }
        return words
    }
}

extension LoomShaderProgram {
    private enum Mode: UInt8 { case document, typed, emission }

    private static func read(_ value: Value, mode: Mode) throws -> (LoomShaderKind, LoomBridgeObject) {
        guard case let .record(r) = value, r["v"]?.asInt == version, case let .string(name)? = r["kind"],
              let kind = LoomShaderKind(rawValue: name), let code = LoomShaderKind.allCases.firstIndex(of: kind),
              let g = r["g"], let gv = r["gv"], let f = r["f"] else { throw LoomShaderProgramError("not a Loom shader program") }
        var words = [UInt64(code)]
        func put(_ v: Value, _ depth: Int) throws {
            guard words.count < 2 << 20, depth <= 264 else { throw LoomShaderProgramError("shader program is too large") }
            switch v {
            case let .int(i):
                if let small = UInt32(exactly: i) { words.append(UInt64(small)) }
                else { words.append(0x2_0000_0000); words.append(UInt64(bitPattern: Int64(i))) }
            case let .list(items):
                guard items.count <= 1 << 20 else { throw LoomShaderProgramError("shader program is too large") }
                words.append(0x1_0000_0000 + UInt64(items.count))
                for item in items { try put(item, depth + 1) }
            case let .bool(b): words.append(b ? 0x2_0000_0003 : 0x2_0000_0002)
            case let .double(n): words.append(0x2_0000_0001); words.append(n.bitPattern)
            case let .string(s):
                if s.utf8.count <= 16_384, let n = Double(s) { words.append(0x2_0000_0001); words.append(n.bitPattern) }
                else { words.append(0x2_0000_0004) }
            case let .record(function) where depth == 1:
                words.append(0x2_0000_0005)
                try put(function["p"]?.asInt.map(Value.int) ?? .null, 2)
                try put(function["l"] ?? .null, 2)
                try put(function["r"]?.asInt.map(Value.int) ?? .null, 2)
                try put(function["b"] ?? .null, 2)
            default: words.append(0x2_0000_0004)
            }
        }
        try put(g, 0)
        try put(gv, 0)
        try put(f, 0)
        let answer = loom_shader_program(words, words.count, mode.rawValue)
        if answer.length > 0, let reason = try? answer.bytes() {
            throw LoomShaderProgramError(String(decoding: reason, as: UTF8.self))
        }
        do { return (kind, try LoomBridgeObject(answer)) }
        catch { throw LoomShaderProgramError("bad shader program") }
    }

    private final class View {
        private var words: ArraySlice<UInt32>
        private let bad = LoomShaderProgramError("bad shader program")
        init(_ words: [UInt32]) { self.words = words[...] }

        private func word() throws -> UInt32 {
            guard let v = words.popFirst() else { throw bad }
            return v
        }
        private func int() throws -> Int { Int(try word()) }
        private func tag<T: RawRepresentable>() throws -> T where T.RawValue == Int {
            guard let t = T(rawValue: try int()) else { throw bad }
            return t
        }
        private func type() throws -> LoomShaderType { try LoomShaderType(code: int()) }
        private func list<T>(_ read: () throws -> T) throws -> [T] {
            let n = try int()
            guard n <= words.count else { throw bad }
            return try (0..<n).map { _ in try read() }
        }
        func fields() throws -> Fields {
            let functions = try list { () -> LoomShaderFunction in
                let body = try list(statement), locals = try list(type), parameters = try int()
                return LoomShaderFunction(parameters: parameters, locals: locals, returns: try type(), body: body)
            }
            let globals = try list(type), values = try list { try list(expression) }
            guard try int() == version, words.isEmpty else { throw bad }
            return Fields(globals: globals, globalValues: values, functions: functions)
        }
        private func statement() throws -> LoomShaderStmt {
            let n = try int()
            switch try int() {
            case 0:
                let slot = try int()
                let path = try list { () -> LoomShaderPathStep in
                    guard try int() == 2 else { throw bad }
                    return try int() == 0 ? .swizzle(try list(int)) : .index(try expression())
                }
                return try .assign(slot, path, expression())
            case 1: return try .branch(expression(), list(statement), list(statement))
            case 2: return try .loop(int(), start: Int32(bitPattern: word()), count: int(), step: Int32(bitPattern: word()), list(statement))
            case 3: return try .result(n == 2 ? expression() : nil)
            case 4: return .exit
            case 5: return .skip
            default: throw bad
            }
        }
        private func expression() throws -> LoomShaderExpr {
            let n = try int()
            func args() throws -> [LoomShaderExpr] {
                guard (2...18).contains(n) else { throw bad }
                return try (2..<n).map { _ in try expression() }
            }
            switch try int() {
            case 0: return try .float(Float(bitPattern: word()))
            case 1: return try .int(Int32(bitPattern: word()))
            case 2: return try .uint(word())
            case 3: return try .bool(word() != 0)
            case 4: return try .local(int())
            case 5: return try .global(int())
            case 6: return try .input(tag())
            case 7: return try .argument(expression())
            case 8: return try .unary(tag(), expression())
            case 9: return try .binary(tag(), expression(), expression())
            case 10: return try .select(expression(), expression(), expression())
            case 11: return try .call(int(), args())
            case 12: return try .intrinsic(tag(), args())
            case 13: return try .construct(type(), args())
            case 14: return try .convert(tag(), expression())
            case 15: return try .swizzle(expression(), list(int))
            case 16: return try .index(expression(), expression())
            case 17: return try .sample(tag(), expression(), n == 4 ? expression() : nil)
            default: throw bad
            }
        }
    }
}
