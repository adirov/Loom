@testable import LoomCore
import XCTest

private struct Dice {
    var s: UInt64
    init(_ seed: UInt64) { s = seed &* 0x9E3779B97F4A7C15 | 1; for _ in 0 ..< 4 { _ = next() } }
    mutating func next() -> UInt64 { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s &* 0x2545F4914F6CDD1D }
    mutating func below(_ n: Int) -> Int { Int((next() >> 20) % UInt64(max(1, n))) }
    mutating func pick<T>(_ a: [T]) -> T { a[below(a.count)] }
    mutating func number() -> Float {
        switch below(12) {
        case 0: return 0
        case 1: return -0.0
        case 2: return pick([.infinity, -.infinity, .nan, 1e-40, 3e38, -3e38, 2_147_483_648, 4_294_967_296, -1])
        case 3: return Float(below(9)) - 4
        case 4: return Float(below(1000)) * 0.5
        default: return Float(Int64(bitPattern: next()) >> 40) / Float(1 << 21)
        }
    }
}
private struct Maker {
    var dice: Dice
    var kind = LoomShaderKind.fill
    let values: [[LoomShaderExpr]] = [[.construct(.float3, [.float(1), .float(-2), .float(0.5)]), .construct(.float3, [.float(4)])], [.float(3)], [.int(3), .int(-7), .int(1)]]
    var globals: [LoomShaderType] = [], functions: [LoomShaderFunction] = [], locals: [LoomShaderType] = [], loops: [Int] = [], isEntry = false, returns = LoomShaderType.float
    static let types: [LoomShaderType] = [.float, .float2, .float3, .float4, .int, .uint, .bool, .vector(.int, 2), .vector(.int, 3), .vector(.uint, 4), .matrix(2), .matrix(3), .matrix(4)]
    init(_ seed: UInt64) { dice = Dice(seed) }

    mutating func leaf(_ t: LoomShaderType) -> LoomShaderExpr {
        let own = locals.indices.filter { locals[$0] == t }, shared = globals.indices.filter { globals[$0] == t }
        if dice.below(3) > 0, !own.isEmpty { return .local(dice.pick(own)) }
        if dice.below(4) == 0, !shared.isEmpty { return .global(dice.pick(shared)) }
        if t == .float2, isEntry, dice.below(2) == 0 { return .input(.position) }
        if t == .float2, dice.below(3) == 0 { return .input(.size) }
        if t == .float, dice.below(4) == 0 { return .input(.time) }
        switch t {
        case .float: return .float(dice.number())
        case .int: return .int(dice.below(5) == 0 ? dice.pick([.min, .max, -1, 0]) : Int32(dice.below(20)) - 8)
        case .uint: return .uint(dice.below(5) == 0 ? dice.pick([0, .max, 1 << 31]) : UInt32(dice.below(20)))
        case .bool: return .bool(dice.below(2) == 0)
        default: return .construct(t, [leaf(LoomShaderType(t.scalar))])
        }
    }

    mutating func expr(_ t: LoomShaderType, _ depth: Int) -> LoomShaderExpr {
        for _ in 0 ..< 20 {
            let e = made(t, depth)
            let signatures = functions.map { LoomShaderFunction(parameters: $0.parameters, locals: Array($0.locals.prefix($0.parameters)), returns: $0.returns, body: []) }
            let entry = LoomShaderFunction(parameters: 0, locals: locals + [t], returns: .float4, body: [.assign(locals.count, [], e)])
            let probe = LoomShaderProgram(kind: kind, globals: globals, globalValues: values, functions: signatures + [entry])
            if (try? probe.validate()) != nil { return e }
        }
        return leaf(t)
    }

    private mutating func made(_ t: LoomShaderType, _ depth: Int) -> LoomShaderExpr {
        if depth <= 0 || t.isArray { return leaf(t) }
        let d = depth - 1, one = LoomShaderType(t.scalar)
        if dice.below(9) == 0 { return .select(expr(.bool, d), expr(t, d), expr(t, d)) }
        let calls = functions.indices.filter { functions[$0].returns == t }
        if !calls.isEmpty, dice.below(5) == 0 {
            let f = dice.pick(calls)
            return .call(f, (0 ..< functions[f].parameters).map { expr(functions[f].locals[$0], d) })
        }
        if dice.below(12) == 0 {
            if t == .float3 { return .index(.global(0), expr(.int, d)) }
            if t == .int { return .index(.global(2), expr(.uint, d)) }
        }
        let arrays = locals.indices.filter { locals[$0].isArray && locals[$0].element == t }
        if !arrays.isEmpty, dice.below(3) == 0 { return .index(.local(dice.pick(arrays)), expr(dice.below(2) == 0 ? .int : .uint, d)) }
        if t.isMatrix {
            switch dice.below(6) {
            case 0: return .construct(t, (0 ..< t.columns).map { _ in expr(.vector(.float, t.size), d) })
            case 1: return .construct(t, [expr(.float, d)])
            case 2: return .binary(.multiply, expr(t, d), expr(t, d))
            case 3: return .intrinsic(.transpose, [expr(t, d)])
            case 4: return .binary(dice.pick([.add, .subtract]), expr(t, d), expr(t, d))
            default: return .binary(dice.pick([.multiply, .divide]), expr(t, d), expr(.float, d))
            }
        }
        if t == .bool {
            switch dice.below(7) {
            case 0: return .unary(.not, expr(.bool, d))
            case 1, 2: return .binary(dice.pick([.and, .or]), expr(.bool, d), expr(.bool, d))
            case 3: return .binary(dice.pick([.equal, .notEqual]), expr(.bool, d), expr(.bool, d))
            default:
                let s = dice.pick([LoomShaderType.float, .float, .int, .uint])
                return .binary(dice.pick([.less, .lessEqual, .greater, .greaterEqual, .equal, .notEqual]), expr(s, d), expr(s, d))
            }
        }
        if t.scalar == .int || t.scalar == .uint {
            switch dice.below(7) {
            case 0: return .convert(t.scalar, expr(t.with(dice.pick([.float, .float, .int, .uint])), d))
            case 1: return .binary(dice.pick([.bitAnd, .bitOr, .bitXor, .shiftLeft, .shiftRight]), expr(t, d), expr(t, d))
            case 2: return .intrinsic(dice.pick([.abs]), [expr(t, d)])
            case 3: return dice.below(2) == 0 ? .intrinsic(dice.pick([.min, .max]), [expr(t, d), expr(t, d)]) : .intrinsic(.clamp, [expr(t, d), expr(t, d), expr(t, d)])
            case 4: return .unary(t.scalar == .int ? dice.pick([.negate, .bitNot]) : .bitNot, expr(t, d))
            case 5 where t.isVector: return .binary(dice.pick([.add, .subtract, .multiply, .divide]), expr(one, d), expr(t, d))
            default: return .binary(dice.pick([.add, .subtract, .multiply, .divide, .remainder]), expr(t, d), expr(t, d))
            }
        }
        let simple: [LoomShaderIntrinsic] = [.abs, .sign, .floor, .ceil, .round, .trunc, .fract, .sqrt, .rsqrt, .exp, .exp2, .log, .log2, .sin, .cos, .tan, .asin, .acos, .atan, .sinh, .cosh, .tanh, .saturate, .radians, .degrees, .fwidth, .dfdx]
        switch dice.below(t.isVector ? 14 : 13) {
        case 0, 1: return .intrinsic(dice.pick(simple), [expr(t, d)])
        case 2, 3: return .intrinsic(dice.pick([.pow, .atan2, .fmod, .mod, .min, .max, .step]), [expr(t, d), expr(t, d)])
        case 4: return .intrinsic(dice.pick([.clamp, .mix, .smoothstep, .fma]), [expr(t, d), expr(t, d), expr(t, d)])
        case 5: return .convert(.float, expr(t.with(dice.pick([.int, .uint])), d))
        case 6: return .unary(.negate, expr(t, d))
        case 7:
            let v = dice.pick([LoomShaderType.float2, .float3, .float4])
            if t == .float {
                switch dice.below(6) {
                case 0: return .intrinsic(.length, [expr(v, d)])
                case 1: return .intrinsic(dice.pick([.dot, .distance]), [expr(v, d), expr(v, d)])
                case 2: return .intrinsic(.determinant, [expr(dice.pick([.matrix(2), .matrix(3), .matrix(4)]), d)])
                case 3: return .index(expr(v, d), expr(.int, d))
                default: return .swizzle(expr(v, d), [dice.below(v.size)])
                }
            }
            return .swizzle(expr(v, d), (0 ..< t.size).map { _ in dice.below(v.size) })
        case 8:
            if t == .float4 { return dice.below(2) == 0 ? .argument(expr(dice.pick([.int, .uint]), d)) : .sample(.input0, expr(.float2, d), dice.below(2) == 0 ? nil : expr(.float, d)) }
            fallthrough
        case 9 where t.isVector: return .binary(dice.pick([.add, .subtract, .multiply, .divide]), expr(.float, d), expr(t, d))
        case 10 where t.isVector: return .binary(.multiply, dice.below(2) == 0 ? expr(.matrix(t.size), d) : expr(t, d), expr(t, d))
        case 11 where t.isVector: return .index(expr(.matrix(t.size), d), expr(dice.pick([.int, .uint]), d))
        case 13:
            switch dice.below(5) {
            case 0: return .intrinsic(.normalize, [expr(t, d)])
            case 1: return .intrinsic(.reflect, [expr(t, d), expr(t, d)])
            case 2: return .intrinsic(.faceforward, [expr(t, d), expr(t, d), expr(t, d)])
            case 3: return .intrinsic(.refract, [expr(t, d), expr(t, d), expr(.float, d)])
            default: return t == .float3 ? .intrinsic(.cross, [expr(t, d), expr(t, d)]) : .construct(t, (0 ..< t.size).map { _ in expr(.float, d) })
            }
        default: return .binary(dice.pick([.add, .subtract, .multiply, .divide]), expr(t, d), expr(t, d))
        }
    }

    mutating func body(_ depth: Int) -> [LoomShaderStmt] {
        (0 ..< dice.below(4) + 1).map { _ in stmt(depth) }
    }

    mutating func stmt(_ depth: Int) -> LoomShaderStmt {
        switch dice.below(depth > 0 ? 10 : 7) {
        case 0 where !loops.isEmpty: return dice.below(2) == 0 ? .exit : .skip
        case 1 where dice.below(3) == 0: return .result(expr(returns, 2))
        case 7, 8: return .branch(expr(.bool, 2), body(depth - 1), dice.below(2) == 0 ? [] : body(depth - 1))
        case 9:
            let slots = locals.indices.filter { (locals[$0] == .int || locals[$0] == .uint) && !loops.contains($0) }
            guard !slots.isEmpty, loops.count < 2 else { return stmt(0) }
            let slot = dice.pick(slots)
            loops.append(slot)
            defer { loops.removeLast() }
            return .loop(slot, start: Int32(dice.below(5)) - 2, count: dice.below(6), step: dice.pick([1, 2, -1]), body(depth - 1))
        default:
            let slot = dice.pick(locals.indices.filter { !loops.contains($0) })
            var t = locals[slot], path: [LoomShaderPathStep] = []
            while t.isArray || t.isMatrix || t.isVector && dice.below(3) == 0 {
                if t.isMatrix, dice.below(3) > 0 { break }
                path.append(.index(expr(dice.pick([.int, .uint]), 1)))
                t = t.element
            }
            if t.isVector, dice.below(3) == 0 {
                let lanes = Array((0 ..< t.size).map { ($0, dice.next()) }.sorted { $0.1 < $1.1 }.map(\.0).prefix(1 + dice.below(t.size)))
                path.append(.swizzle(lanes))
                t = LoomShaderType(t.scalar, lanes.count)
                let same = locals.indices.filter { locals[$0] == t }
                if locals[slot] == t, path.count == 1, !same.isEmpty { return .assign(slot, path, .local(slot)) }
            }
            return .assign(slot, path, expr(t, 3))
        }
    }

    mutating func program() -> LoomShaderProgram {
        globals = [LoomShaderType(.float, 3, count: 2), .float, LoomShaderType(.int, 1, count: 3)]
        for f in 0 ... dice.below(4) {
            _ = f
            locals = (0 ..< dice.below(4)).map { _ in dice.pick(Self.types) }
            let parameters = locals.count
            locals += [.float, .int, .uint, .float3, .float4, LoomShaderType(.float, 1, count: 3), LoomShaderType(.float, 2, count: 4), .matrix(3), .float2]
            returns = dice.pick(Self.types.filter { !$0.isArray })
            functions.append(LoomShaderFunction(parameters: parameters, locals: locals, returns: returns, body: body(2) + [.result(expr(returns, 3))]))
        }
        isEntry = true
        returns = .float4
        locals = [.float, .int, .uint, .bool, .float2, .float3, .float4, LoomShaderType(.int, 1, count: 5), .matrix(4), .int, .float]
        var prologue: [LoomShaderStmt] = []
        let own = locals
        locals = []
        for (slot, t) in own.enumerated() {
            if t.isArray { for k in 0 ..< t.count { prologue.append(.assign(slot, [.index(.int(Int32(k)))], .int(Int32(k)))) } }
            else if t.isMatrix { prologue.append(.assign(slot, [], .construct(t, (0 ..< t.columns).map { .construct(.vector(.float, t.size), [.float(Float($0))]) }))) }
            else { prologue.append(.assign(slot, [], leaf(t))) }
        }
        locals = own
        functions.append(LoomShaderFunction(parameters: 0, locals: locals, returns: .float4, body: prologue + body(3) + [.result(expr(.float4, 4))]))
        return LoomShaderProgram(kind: .fill, globals: globals, globalValues: values, functions: functions)
    }
}

final class ShaderMachineRandomTests: XCTestCase {
    func testRandomProgramsRunForFourPointsLikeForOne() throws {
        var dice = Dice(11), points = 0, apart = 0
        for seed in 0 ..< 120 {
            var maker = Maker(UInt64(seed + 1))
            let program = maker.program()
            try program.validate()
            let four = try LoomShaderMachine(program), single = try (0 ..< 4).map { _ in try LoomShaderMachine(program) }
            for machine in [four] + single { machine.sampler = { _, uv, lod in SIMD4(uv.x, uv.y * 0.5, lod ?? 0.25, 1) } }
            for round in 0 ..< 6 {
                let p = (0 ..< 4).map { _ in SIMD2(dice.number(), dice.number()) }, time = dice.number()
                let used = round % 3 == 0 ? SIMD4(1, 2, 4, 8) & Int32(dice.below(16)) .!= 0 : SIMDMask<SIMD4<Int32>>(repeating: true)
                four.set(.position, lanes: SIMD4(p[0].x, p[1].x, p[2].x, p[3].x), SIMD4(p[0].y, p[1].y, p[2].y, p[3].y))
                four.set(.time, SIMD4(time, 0, 0, 0))
                let made = four.run(used)
                var first: SIMD4<Float>?
                for i in 0 ..< 4 where used[i] {
                    single[i].set(.position, SIMD4(p[i].x, p[i].y, 0, 0))
                    single[i].set(.time, SIMD4(time, 0, 0, 0))
                    let one = single[i].run(), other = SIMD4(made.x[i], made.y[i], made.z[i], made.w[i])
                    for k in 0 ..< 4 where !(one[k].bitPattern == other[k].bitPattern || one[k].isNaN && other[k].isNaN) {
                        return XCTFail("program \(seed), round \(round), point \(i): \(one) alone, \(other) with the others")
                    }
                    points += 1
                    if let first, first != one { apart += 1 }
                    first = one
                }
            }
        }
        XCTAssertGreaterThan(points, 2000)
        XCTAssertGreaterThan(apart, 200)
    }
}
