import LoomCore

struct ShaderCode {
    enum Op: UInt32 {
        case const, copy, put, load, store, offset, select, branch, loop, call, exit, skip, done, end, sample
        case negate, negateInt, not, bitNot, floatToInt, floatToUint, intToFloat, uintToFloat, boolToInt
        case add, subtract, multiply, divide, addInt, subtractInt, multiplyInt, divideInt, divideUint, remainderInt, remainderUint
        case less, lessEqual, equal, notEqual, lessInt, lessEqualInt, lessUint, lessEqualUint, bitEqual, bitNotEqual, and, or
        case bitAnd, bitOr, bitXor, shiftLeft, shiftRightInt, shiftRightUint
        case min, max, minInt, maxInt, minUint, maxUint, absInt, abs, sign, floor, ceil, round, trunc, sqrt
        case exp, exp2, log, log2, sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, pow, atan2
        case clamp, mix, fma, dot, dfdx, dfdy, smoothstep
    }

    struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private struct Part {
        let at: Int
        let type: LoomShaderType
        var width: Int { type.components }
    }

    static let version: UInt32 = 1
    static let surfaceVersion: UInt32 = 2
    static let maxRegisters = 1 << 14
    static let maxWords = 1 << 18
    private static let position = 0, color = 2, size = 6, time = 8, scale = 9, target = 10, arguments = 12, inputs = 44
    private static let surface: [LoomShaderInput: Int] = [
        .time: 32, .scale: 33, .camera: 34, .light: 38, .viewport: 42, .surfaceModel: 44,
        .surfaceWorld: 53, .surfaceNormal: 56, .surfaceColor: 59, .surfaceView: 63, .surfaceScreen: 66, .surfaceLocal: 68, .surfaceLocalNormal: 71, .surfaceLocalView: 74
    ]
    private static let surfaceInputs = 78

    private(set) var words: [UInt32] = []
    private let program: LoomShaderProgram
    private let isSurface: Bool
    private var steady: [Bool]
    private var setup: [UInt32] = []
    private var body: [UInt32] = []
    private var constants: [UInt32: Int] = [:]
    private var globals: [Part] = []
    private var functions: [(locals: [Part], result: Part)] = []
    private var locals: [Part] = []
    private var result = Part(at: 0, type: .float4)

    init(_ program: LoomShaderProgram) throws {
        self.program = program
        isSurface = program.kind == .material
        steady = isSurface ? (0..<Self.surfaceInputs).map { $0 < Self.surface[.surfaceWorld]! } : (0..<Self.inputs).map { $0 >= Self.size }
        try program.validate()
        for (type, values) in zip(program.globals, program.globalValues) {
            let whole = try part(type), width = type.element.components
            for (i, value) in values.enumerated() { try copy(try expression(value), to: whole.at + i * width) }
            globals.append(whole)
        }
        var bodies: [UInt32] = []
        for function in program.functions {
            locals = try function.locals.map { try part($0) }
            result = try part(function.returns)
            let zero = try constant(0 as UInt32)
            for local in locals.dropFirst(function.parameters) + [result] { write(.copy, local.width, local.at, zero, strides: 0) }
            try block(function.body)
            functions.append((locals, result))
            bodies += body + [Op.end.rawValue]
            body = []
            guard bodies.count + setup.count <= Self.maxWords else { throw Failure(description: "the program is too long") }
        }
        words = [isSurface ? Self.surfaceVersion : Self.version, UInt32(steady.count), UInt32(result.at), UInt32(result.width), UInt32(functions.count)] + setup + [Op.end.rawValue] + bodies
    }

    private mutating func part(_ type: LoomShaderType) throws -> Part {
        let made = Part(at: steady.count, type: type)
        guard made.at + made.width <= Self.maxRegisters else { throw Failure(description: "the program needs too many values") }
        steady += Array(repeating: false, count: made.width)
        return made
    }

    private mutating func constant(_ bits: UInt32) throws -> Int {
        if let known = constants[bits] { return known }
        let made = try part(.float).at
        setup += [Op.const.rawValue | 1 << 16, UInt32(made), bits, 0, 0]
        steady[made] = true
        constants[bits] = made
        return made
    }

    private mutating func constant(_ value: Float) throws -> Int { try constant(value.bitPattern) }

    private mutating func write(_ op: Op, _ count: Int, _ target: Int, _ a: Int, _ b: Int = 0, _ c: Int = 0, strides: UInt32 = 7) {
        body += [op.rawValue | strides << 8 | UInt32(count) << 16, UInt32(target), UInt32(a), UInt32(b), UInt32(c)]
    }

    private mutating func make(_ op: Op, _ type: LoomShaderType, _ operands: [(at: Int, width: Int)], over count: Int? = nil) throws -> Part {
        let made = try part(type), count = count ?? type.components
        var strides: UInt32 = 0
        for (i, operand) in operands.enumerated() where operand.width > 1 { strides |= 1 << UInt32(i) }
        let isSteady = operands.allSatisfy { steady[$0.at..<$0.at + $0.width].allSatisfy { $0 } }
        let at = operands.map(\.at) + [0, 0]
        let word = [op.rawValue | strides << 8 | UInt32(count) << 16, UInt32(made.at), UInt32(at[0]), UInt32(at[1]), UInt32(at[2])]
        if isSteady {
            setup += word
            for i in made.at..<made.at + made.width { steady[i] = true }
        } else {
            body += word
        }
        return made
    }

    private mutating func make(_ op: Op, _ operands: Part...) throws -> Part {
        let type = operands.max { $0.width < $1.width }!.type
        return try make(op, type, operands.map { ($0.at, $0.width) })
    }

    private mutating func copy(_ source: Part, to target: Int) throws {
        let strides: UInt32 = source.width > 1 ? 1 : 0
        if steady[source.at..<source.at + source.width].allSatisfy({ $0 }), body.isEmpty, functions.isEmpty, locals.isEmpty {
            setup += [Op.copy.rawValue | strides << 8 | UInt32(source.width) << 16, UInt32(target), UInt32(source.at), 0, 0]
            for i in target..<target + source.width { steady[i] = true }
        } else {
            write(.copy, source.width, target, source.at, strides: strides)
        }
    }

    private mutating func value(_ number: Float) throws -> Part { Part(at: try constant(number), type: .float) }

    private mutating func block(_ statements: [LoomShaderStmt]) throws {
        for statement in statements { try self.statement(statement) }
        guard body.count <= Self.maxWords else { throw Failure(description: "the program is too long") }
    }

    private mutating func statement(_ statement: LoomShaderStmt) throws {
        switch statement {
        case let .assign(slot, path, value): try assign(locals[slot], path, value)
        case let .branch(condition, yes, no):
            let test = try expression(condition)
            body += [Op.branch.rawValue, UInt32(test.at)]
            try block(yes)
            body.append(Op.end.rawValue)
            try block(no)
            body.append(Op.end.rawValue)
        case let .loop(slot, start, count, step, inner):
            body += [Op.loop.rawValue, UInt32(locals[slot].at), UInt32(bitPattern: start), UInt32(count), UInt32(bitPattern: step)]
            try block(inner)
            body.append(Op.end.rawValue)
        case let .result(value):
            if let value {
                let made = try expression(value)
                write(.put, made.width, result.at, made.at)
            }
            body.append(Op.done.rawValue)
        case .exit: body.append(Op.exit.rawValue)
        case .skip: body.append(Op.skip.rawValue)
        }
    }

    private mutating func assign(_ local: Part, _ path: [LoomShaderPathStep], _ value: LoomShaderExpr) throws {
        var type = local.type, fixed = local.at, moving: Part?, reach = 0, lanes: [Int]?
        for step in path {
            switch step {
            case let .swizzle(parts): lanes = parts
            case let .index(index):
                let count = Self.length(type)
                type = type.element
                if let known = Self.literal(index, below: count) {
                    fixed += known * type.components
                } else {
                    let place = try offset(index, count, type.components)
                    moving = try moving.map { try make(.addInt, $0, place) } ?? place
                    reach += (count - 1) * type.components
                }
            }
        }
        var made = try expression(value)
        if made.at < local.at + local.width, local.at < made.at + made.width {
            let held = try part(made.type)
            write(.copy, made.width, held.at, made.at)
            made = held
        }
        let runs: [(at: Int, from: Int, count: Int)]
        if let lanes, !Self.isRun(lanes) {
            runs = lanes.enumerated().map { (fixed + $1, made.at + $0, 1) }
        } else {
            runs = [(fixed + (lanes?[0] ?? 0), made.at, made.width)]
        }
        for run in runs {
            if let moving {
                write(.store, run.count, run.at, run.from, moving.at, reach)
            } else {
                write(.put, run.count, run.at, run.from)
            }
        }
    }

    private static func isRun(_ lanes: [Int]) -> Bool { zip(lanes, lanes.dropFirst()).allSatisfy { $0 + 1 == $1 } }

    private static func length(_ type: LoomShaderType) -> Int { type.isArray ? type.count : type.isMatrix ? type.columns : type.size }

    private static func literal(_ index: LoomShaderExpr, below count: Int) -> Int? {
        switch index {
        case let .int(value): return Swift.max(0, Swift.min(Int(value), count - 1))
        case let .uint(value): return Swift.min(Int(value), count - 1)
        default: return nil
        }
    }

    private mutating func offset(_ index: LoomShaderExpr, _ count: Int, _ width: Int) throws -> Part {
        let from = try expression(index), made = try part(.int)
        write(.offset, 1, made.at, from.at, count, width, strides: from.type.scalar == .uint ? 1 : 0)
        return made
    }

    private mutating func element(_ whole: Part, _ index: LoomShaderExpr) throws -> Part {
        let count = Self.length(whole.type), type = whole.type.element
        if let known = Self.literal(index, below: count) { return Part(at: whole.at + known * type.components, type: type) }
        let place = try offset(index, count, type.components), made = try part(type)
        write(.load, made.width, made.at, whole.at, place.at, (count - 1) * type.components)
        return made
    }

    private func input(_ input: LoomShaderInput) throws -> Part {
        if isSurface, let at = Self.surface[input] { return Part(at: at, type: input.type) }
        switch input {
        case .position: return Part(at: Self.position, type: input.type)
        case .color: return Part(at: Self.color, type: input.type)
        case .size: return Part(at: Self.size, type: input.type)
        case .time: return Part(at: Self.time, type: input.type)
        case .scale: return Part(at: Self.scale, type: input.type)
        case .targetSize: return Part(at: Self.target, type: input.type)
        default: throw Failure(description: "\(input) has no value here")
        }
    }

    private mutating func expression(_ expression: LoomShaderExpr) throws -> Part {
        switch expression {
        case let .float(value): return Part(at: try constant(value), type: .float)
        case let .int(value): return Part(at: try constant(UInt32(bitPattern: value)), type: .int)
        case let .uint(value): return Part(at: try constant(value), type: .uint)
        case let .bool(value): return Part(at: try constant(value ? 1 as Float : 0), type: .bool)
        case let .local(slot): return locals[slot]
        case let .global(index): return globals[index]
        case let .input(input): return try self.input(input)
        case let .argument(index): return try element(Part(at: isSurface ? 0 : Self.arguments, type: LoomShaderType(.float, 4, count: 8)), index)
        case let .unary(op, operand):
            let from = try self.expression(operand)
            switch op {
            case .negate: return try make(from.type.scalar == .float ? .negate : .negateInt, from)
            case .not: return try make(.not, from)
            case .bitNot: return try make(.bitNot, from)
            }
        case let .binary(op, a, b): return try binary(op, try self.expression(a), try self.expression(b))
        case let .select(condition, yes, no):
            let test = try self.expression(condition), a = try self.expression(yes), b = try self.expression(no)
            return try make(.select, a.type, [(a.at, a.width), (b.at, b.width), (test.at, 1)])
        case let .call(index, arguments): return try call(index, arguments)
        case let .intrinsic(kind, arguments): return try intrinsic(kind, try arguments.map { try self.expression($0) })
        case let .construct(type, arguments): return try construct(type, try arguments.map { try self.expression($0) })
        case let .convert(scalar, operand):
            let from = try self.expression(operand), type = from.type.with(scalar)
            let op: Op
            switch (from.type.scalar, scalar) {
            case (.float, .int): op = .floatToInt
            case (.float, .uint): op = .floatToUint
            case (.int, .float): op = .intToFloat
            case (.uint, .float): op = .uintToFloat
            case (.bool, .int), (.bool, .uint): op = .boolToInt
            default: return Part(at: from.at, type: type)
            }
            return try make(op, type, [(from.at, from.width)])
        case let .swizzle(operand, lanes):
            let from = try self.expression(operand), type = LoomShaderType(from.type.scalar, lanes.count)
            if Self.isRun(lanes) { return Part(at: from.at + lanes[0], type: type) }
            return try join(type, lanes.map { Part(at: from.at + $0, type: from.type.element) })
        case let .index(whole, index): return try element(try self.expression(whole), index)
        case let .sample(image, place, level):
            let from = try self.expression(place), level = try level.map { try self.expression($0).at + 1 }, made = try part(.float4)
            write(.sample, 4, made.at, from.at, [LoomShaderImage.layer, .source, .input0, .input1].firstIndex(of: image) ?? 0, level ?? 0)
            return made
        }
    }

    private mutating func join(_ type: LoomShaderType, _ parts: [Part]) throws -> Part {
        let made = try part(type), isSteady = parts.allSatisfy { steady[$0.at..<$0.at + $0.width].allSatisfy { $0 } }
        var at = made.at
        for from in parts {
            let word = [Op.copy.rawValue | (from.width > 1 ? 1 : 0) << 8 | UInt32(from.width) << 16, UInt32(at), UInt32(from.at), 0, 0]
            if isSteady { setup += word } else { body += word }
            at += from.width
        }
        if isSteady { for i in made.at..<made.at + made.width { steady[i] = true } }
        return made
    }

    private mutating func construct(_ type: LoomShaderType, _ parts: [Part]) throws -> Part {
        guard parts.count == 1 else { return try join(type, parts) }
        if parts[0].width == type.components { return Part(at: parts[0].at, type: type) }
        if type.isMatrix {
            let zero = try value(0)
            return try join(type, (0..<type.components).map { $0 % (type.size + 1) == 0 ? parts[0] : zero })
        }
        return try make(.copy, type, [(parts[0].at, 1)])
    }

    private mutating func call(_ index: Int, _ arguments: [LoomShaderExpr]) throws -> Part {
        let callee = functions[index], parts = try arguments.map { try expression($0) }
        for (argument, local) in zip(parts, callee.locals) { write(.copy, argument.width, local.at, argument.at) }
        body += [Op.call.rawValue, UInt32(index)]
        let made = try part(callee.result.type)
        write(.copy, made.width, made.at, callee.result.at)
        return made
    }

    private mutating func binary(_ op: LoomShaderBinary, _ a: Part, _ b: Part) throws -> Part {
        let scalar = a.type.scalar, unsigned = scalar == .uint, floating = scalar == .float || scalar == .bool
        func test(_ op: Op, _ a: Part, _ b: Part, in code: inout ShaderCode) throws -> Part { try code.make(op, .bool, [(a.at, 1), (b.at, 1)]) }
        switch op {
        case .add: return try make(floating ? .add : .addInt, a, b)
        case .subtract: return try make(floating ? .subtract : .subtractInt, a, b)
        case .multiply:
            if a.type.isMatrix || b.type.isMatrix, !a.type.isScalar, !b.type.isScalar { return try product(a, b) }
            return try make(floating ? .multiply : .multiplyInt, a, b)
        case .divide: return try make(floating ? .divide : unsigned ? .divideUint : .divideInt, a, b)
        case .remainder: return try make(unsigned ? .remainderUint : .remainderInt, a, b)
        case .less: return try test(floating ? .less : unsigned ? .lessUint : .lessInt, a, b, in: &self)
        case .lessEqual: return try test(floating ? .lessEqual : unsigned ? .lessEqualUint : .lessEqualInt, a, b, in: &self)
        case .greater: return try test(floating ? .less : unsigned ? .lessUint : .lessInt, b, a, in: &self)
        case .greaterEqual: return try test(floating ? .lessEqual : unsigned ? .lessEqualUint : .lessEqualInt, b, a, in: &self)
        case .equal: return try test(floating ? .equal : .bitEqual, a, b, in: &self)
        case .notEqual: return try test(floating ? .notEqual : .bitNotEqual, a, b, in: &self)
        case .and: return try test(.and, a, b, in: &self)
        case .or: return try test(.or, a, b, in: &self)
        case .bitAnd: return try make(.bitAnd, a, b)
        case .bitOr: return try make(.bitOr, a, b)
        case .bitXor: return try make(.bitXor, a, b)
        case .shiftLeft: return try make(.shiftLeft, a, b)
        case .shiftRight: return try make(unsigned ? .shiftRightUint : .shiftRightInt, a, b)
        }
    }

    private mutating func product(_ a: Part, _ b: Part) throws -> Part {
        if !a.type.isMatrix {
            let sums = try (0..<b.type.columns).map { try dot(a, Part(at: b.at + $0 * b.type.size, type: b.type.element)) }
            return try join(LoomShaderType(.float, b.type.columns), sums)
        }
        let columns = try (0..<(b.type.isMatrix ? b.type.columns : 1)).map { column in
            var sum: Part?
            for k in 0..<a.type.columns {
                let share = try make(.multiply, Part(at: a.at + k * a.type.size, type: a.type.element), Part(at: b.at + column * a.type.columns + k, type: .float))
                sum = try sum.map { try make(.add, $0, share) } ?? share
            }
            return sum!
        }
        return b.type.isMatrix ? try join(b.type, columns) : columns[0]
    }

    private mutating func dot(_ a: Part, _ b: Part) throws -> Part {
        try make(.dot, .float, [(a.at, a.width), (b.at, b.width)], over: a.width)
    }

    private mutating func intrinsic(_ kind: LoomShaderIntrinsic, _ parts: [Part]) throws -> Part {
        let a = parts[0], scalar = a.type.scalar, integer = scalar != .float, unsigned = scalar == .uint
        switch kind {
        case .abs: return integer ? unsigned ? a : try make(.absInt, a) : try make(.abs, a)
        case .min: return try make(integer ? unsigned ? .minUint : .minInt : .min, a, parts[1])
        case .max: return try make(integer ? unsigned ? .maxUint : .maxInt : .max, a, parts[1])
        case .clamp:
            guard integer else { return try make(.clamp, a, parts[1], parts[2]) }
            return try make(unsigned ? .minUint : .minInt, try make(unsigned ? .maxUint : .maxInt, a, parts[1]), parts[2])
        case .sign: return try make(.sign, a)
        case .floor: return try make(.floor, a)
        case .ceil: return try make(.ceil, a)
        case .round: return try make(.round, a)
        case .trunc: return try make(.trunc, a)
        case .fract: return try make(.subtract, a, try make(.floor, a))
        case .sqrt: return try make(.sqrt, a)
        case .rsqrt: return try make(.divide, try value(1), try make(.sqrt, a))
        case .exp: return try make(.exp, a)
        case .exp2: return try make(.exp2, a)
        case .log: return try make(.log, a)
        case .log2: return try make(.log2, a)
        case .sin: return try make(.sin, a)
        case .cos: return try make(.cos, a)
        case .tan: return try make(.tan, a)
        case .asin: return try make(.asin, a)
        case .acos: return try make(.acos, a)
        case .atan: return try make(.atan, a)
        case .sinh: return try make(.sinh, a)
        case .cosh: return try make(.cosh, a)
        case .tanh: return try make(.tanh, a)
        case .saturate: return try make(.clamp, a, try value(0), try value(1))
        case .radians: return try make(.multiply, a, try value(0.017453292))
        case .degrees: return try make(.multiply, a, try value(57.29578))
        case .dfdx: return try make(.dfdx, a)
        case .dfdy: return try make(.dfdy, a)
        case .fwidth: return try make(.add, try make(.abs, try make(.dfdx, a)), try make(.abs, try make(.dfdy, a)))
        case .pow: return try make(.pow, a, parts[1])
        case .atan2: return try make(.atan2, a, parts[1])
        case .fmod: return try make(.subtract, a, try make(.multiply, parts[1], try make(.trunc, try make(.divide, a, parts[1]))))
        case .mod: return try make(.subtract, a, try make(.multiply, parts[1], try make(.floor, try make(.divide, a, parts[1]))))
        case .step: return try make(.not, try make(.less, parts[1], a))
        case .mix: return try make(.mix, a, parts[1], parts[2])
        case .fma: return try make(.fma, a, parts[1], parts[2])
        case .smoothstep: return try make(.smoothstep, a, parts[1], parts[2])
        case .length: return try make(.sqrt, try dot(a, a))
        case .dot: return try dot(a, parts[1])
        case .distance:
            let between = try make(.subtract, a, parts[1])
            return try make(.sqrt, try dot(between, between))
        case .normalize: return try make(.multiply, a, try make(.divide, try value(1), try make(.sqrt, try dot(a, a))))
        case .cross:
            let b = parts[1]
            func lane(_ part: Part, _ index: Int) -> Part { Part(at: part.at + index, type: .float) }
            return try join(.float3, try [(1, 2), (2, 0), (0, 1)].map { i, j in
                try make(.subtract, try make(.multiply, lane(a, i), lane(b, j)), try make(.multiply, lane(a, j), lane(b, i)))
            })
        case .reflect:
            let share = try make(.multiply, try value(2), try dot(parts[1], a))
            return try make(.subtract, a, try make(.multiply, share, parts[1]))
        case .faceforward:
            let faces = try make(.less, .bool, [(try dot(parts[2], parts[1]).at, 1), (try value(0).at, 1)])
            let flip = try make(.select, .float, [(try value(1).at, 1), (try value(-1).at, 1), (faces.at, 1)])
            return try make(.multiply, a, flip)
        case .refract: return try refract(a, parts[1], parts[2])
        case .transpose:
            let size = a.type.size
            return try join(a.type, (0..<size * size).map { Part(at: a.at + $0 % size * size + $0 / size, type: .float) })
        case .determinant: return try determinant((0..<a.type.size).map { column in (0..<a.type.size).map { Part(at: a.at + column * a.type.size + $0, type: .float) } })
        }
    }

    private mutating func refract(_ a: Part, _ normal: Part, _ ratio: Part) throws -> Part {
        let one = try value(1), zero = try value(0), along = try dot(normal, a)
        let bend = try make(.multiply, try make(.multiply, ratio, ratio), try make(.subtract, one, try make(.multiply, along, along)))
        let rest = try make(.subtract, one, bend)
        let share = try make(.add, try make(.multiply, ratio, along), try make(.sqrt, rest))
        let bent = try make(.subtract, try make(.multiply, ratio, a), try make(.multiply, share, normal))
        let isInside = try make(.less, .bool, [(rest.at, 1), (zero.at, 1)])
        return try make(.select, a.type, [(zero.at, 1), (bent.at, bent.width), (isInside.at, 1)])
    }

    private mutating func determinant(_ columns: [[Part]]) throws -> Part {
        if columns.count == 1 { return columns[0][0] }
        var sum: Part?
        for row in columns.indices {
            let rest = columns.dropFirst().map { column in column.indices.filter { $0 != row }.map { column[$0] } }
            let share = try make(.multiply, columns[0][row], try determinant(rest))
            sum = try sum.map { try make(row % 2 == 0 ? .add : .subtract, $0, share) } ?? share
        }
        return sum!
    }
}
