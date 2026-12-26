import Foundation

struct LoomShaderLanes {
    static let all: UInt32 = 15

    var r: [SIMD4<Float>]
    var started = all
    var active = all
    var skipped: UInt32 = 0
    var left: UInt32 = 0
    var spread = SIMD4<Float>.zero

    @inline(__always)
    mutating func store(_ v: SIMD4<Float>, _ at: Int) { r[at] = active == started ? v : r[at].replacing(with: v, where: Self.mask(active)) }

    @inline(__always)
    static func mask(_ lanes: UInt32) -> SIMDMask<SIMD4<Int32>> { SIMD4(1, 2, 4, 8) & Int32(truncatingIfNeeded: lanes) .!= 0 }

    @inline(__always)
    static func bits(_ m: SIMDMask<SIMD4<Int32>>) -> UInt32 { SIMD4<UInt32>.zero.replacing(with: SIMD4(1, 2, 4, 8), where: m).wrappedSum() }
}

public final class LoomShaderMachine {
    public typealias Sampler = (LoomShaderImage, SIMD2<Float>, Float?) -> SIMD4<Float>

    typealias Code = (inout LoomShaderLanes) -> Void
    typealias Block = (inout LoomShaderLanes) -> Void

    final class SamplerBox {
        var sample: Sampler = { _, _, _ in .zero }
    }

    public static let maxRegisters = 262_144
    static let maxLevels = 256

    public let kind: LoomShaderKind
    public let cost: Double
    public let readsNeighbors: Bool
    var lanes: LoomShaderLanes
    private let entry: Block
    private let result: Int
    private let inputs: [Range<Int>]
    private let arguments: Int
    private let samplers = SamplerBox()

    public var sampler: Sampler {
        get { samplers.sample }
        set { samplers.sample = newValue }
    }

    public init(_ program: LoomShaderProgram) throws {
        var b = LoomShaderMachineBuilder(program: program, samplers: samplers)
        try b.build()
        kind = program.kind
        lanes = LoomShaderLanes(r: b.initial)
        entry = b.entry
        result = b.result
        cost = b.costs[b.costs.count - 1]
        readsNeighbors = b.readsNeighbors
        inputs = LoomShaderInput.allCases.map { input in
            guard b.reads.contains(input), let at = b.inputs[input] else { return 0 ..< 0 }
            return at ..< at + input.type.components
        }
        arguments = b.arguments
    }

    public func set(_ input: LoomShaderInput, _ v: SIMD4<Float>) {
        let slot = inputs[input.rawValue]
        for k in 0 ..< min(4, slot.count) { lanes.r[slot.lowerBound + k] = F4(repeating: v[k]) }
    }

    public func set(_ input: LoomShaderInput, _ values: [Float]) {
        let slot = inputs[input.rawValue]
        for k in 0 ..< min(values.count, slot.count) { lanes.r[slot.lowerBound + k] = F4(repeating: values[k]) }
    }

    public func set(_ input: LoomShaderInput, lanes x: SIMD4<Float>, _ y: SIMD4<Float> = .zero, _ z: SIMD4<Float> = .zero, _ w: SIMD4<Float> = .zero) {
        let slot = inputs[input.rawValue], at = slot.lowerBound
        guard slot.count > 0 else { return }
        func put(_ r: inout [SIMD4<Float>]) {
            r[at] = x
            if slot.count > 1 { r[at + 1] = y }
            if slot.count > 2 { r[at + 2] = z }
            if slot.count > 3 { r[at + 3] = w }
        }
        put(&lanes.r)
    }

    public func uses(_ input: LoomShaderInput) -> Bool { !inputs[input.rawValue].isEmpty }

    public var bytes: Int { lanes.r.count * MemoryLayout<SIMD4<Float>>.stride }

    public func setArgument(_ index: Int, _ v: SIMD4<Float>) {
        guard (0 ..< 8).contains(index) else { return }
        for k in 0 ..< 4 { lanes.r[arguments + index * 4 + k] = F4(repeating: v[k]) }
    }

    private func start(_ active: UInt32) {
        (lanes.started, lanes.active) = (active, active)
        entry(&lanes)
    }

    public func place() -> [Float] {
        start(1)
        guard kind == .place else { return [] }
        return lanes.r[result ..< result + 16].map(\.x)
    }

    public func run() -> SIMD4<Float> {
        lanes.spread = .zero
        start(1)
        if kind == .distortion { return SIMD4(lanes.r[result].x, lanes.r[result + 1].x, 0, 0) }
        return SIMD4(lanes.r[result].x, lanes.r[result + 1].x, lanes.r[result + 2].x, lanes.r[result + 3].x)
    }

    public func run(_ points: SIMDMask<SIMD4<Int32>>, spread: SIMD4<Float> = .zero) -> (x: SIMD4<Float>, y: SIMD4<Float>, z: SIMD4<Float>, w: SIMD4<Float>) {
        lanes.spread = spread
        start(LoomShaderLanes.bits(points))
        if kind == .distortion { return (lanes.r[result], lanes.r[result + 1], .zero, .zero) }
        return (lanes.r[result], lanes.r[result + 1], lanes.r[result + 2], lanes.r[result + 3])
    }
}

private typealias F4 = SIMD4<Float>
private typealias I4 = SIMD4<Int32>
private typealias U4 = SIMD4<UInt32>
private typealias M4 = SIMDMask<SIMD4<Int32>>

@inline(__always) private func bits(_ v: Int32) -> Float { Float(bitPattern: UInt32(bitPattern: v)) }
@inline(__always) private func bits(_ v: UInt32) -> Float { Float(bitPattern: v) }
@inline(__always) private func bits(_ v: U4) -> F4 { F4(Float(bitPattern: v.x), Float(bitPattern: v.y), Float(bitPattern: v.z), Float(bitPattern: v.w)) }
@inline(__always) private func bits(_ v: I4) -> F4 { bits(U4(truncatingIfNeeded: v)) }
@inline(__always) private func uint(_ f: F4) -> U4 { U4(f.x.bitPattern, f.y.bitPattern, f.z.bitPattern, f.w.bitPattern) }
@inline(__always) private func int(_ f: F4) -> I4 { I4(truncatingIfNeeded: uint(f)) }
@inline(__always) private func flag(_ m: M4) -> F4 { F4.zero.replacing(with: 1, where: m) }
@inline(__always) private func pick(_ m: M4, _ a: F4, _ b: F4) -> F4 { b.replacing(with: a, where: m) }
@inline(__always) private func least(_ a: F4, _ b: F4) -> F4 { a.replacing(with: b, where: b .< a) }
@inline(__always) private func most(_ a: F4, _ b: F4) -> F4 { a.replacing(with: b, where: b .>= a) }

@inline(__always)
private func index(_ v: F4, unsigned: Bool, _ last: Int32) -> I4 {
    let last = I4(repeating: last), k = int(v)
    let low = unsigned ? k.replacing(with: last, where: k .< 0) : k.replacing(with: 0, where: k .< 0)
    return low.replacing(with: last, where: last .< low)
}

@inline(__always)
private func index(_ v: Float, unsigned: Bool, _ last: Int32) -> Int32 {
    let k = Int32(bitPattern: v.bitPattern)
    return k < 0 ? unsigned ? last : 0 : min(k, last)
}

@inline(__always) private func isSame(_ k: I4) -> Bool { k.x == k.y && k.x == k.z && k.x == k.w }

private protocol One { static func of(_ a: F4) -> F4 }
private protocol Two { static func of(_ a: F4, _ b: F4) -> F4 }
private protocol Three { static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 }

private enum Copy: One { @inline(__always) static func of(_ a: F4) -> F4 { a } }
private enum Negate: One { @inline(__always) static func of(_ a: F4) -> F4 { bits(uint(a) ^ 0x8000_0000) } }
private enum NegateInt: One { @inline(__always) static func of(_ a: F4) -> F4 { bits(U4.zero &- uint(a)) } }
private enum Not: One { @inline(__always) static func of(_ a: F4) -> F4 { flag(a .== 0) } }
private enum BitNot: One { @inline(__always) static func of(_ a: F4) -> F4 { bits(~uint(a)) } }
private enum FromInt: One { @inline(__always) static func of(_ a: F4) -> F4 { F4(int(a)) } }
private enum FromBool: One { @inline(__always) static func of(_ a: F4) -> F4 { bits(U4.zero.replacing(with: 1, where: a .!= 0)) } }
private enum Abs: One { @inline(__always) static func of(_ a: F4) -> F4 { bits(uint(a) & 0x7FFF_FFFF) } }
private enum AbsInt: One { @inline(__always) static func of(_ a: F4) -> F4 { bits(int(a).replacing(with: I4.zero &- int(a), where: int(a) .< 0)) } }
private enum Sign: One { @inline(__always) static func of(_ a: F4) -> F4 { F4.zero.replacing(with: 1, where: a .> 0).replacing(with: -1, where: a .< 0) } }
private enum Floor: One { @inline(__always) static func of(_ a: F4) -> F4 { a.rounded(.down) } }
private enum Ceil: One { @inline(__always) static func of(_ a: F4) -> F4 { a.rounded(.up) } }
private enum Round: One { @inline(__always) static func of(_ a: F4) -> F4 { a.rounded(.toNearestOrAwayFromZero) } }
private enum Trunc: One { @inline(__always) static func of(_ a: F4) -> F4 { a.rounded(.towardZero) } }
private enum Fract: One { @inline(__always) static func of(_ a: F4) -> F4 { a - a.rounded(.down) } }
private enum Root: One { @inline(__always) static func of(_ a: F4) -> F4 { a.squareRoot() } }
private enum InverseRoot: One { @inline(__always) static func of(_ a: F4) -> F4 { F4(repeating: 1) / a.squareRoot() } }
private enum Saturate: One { @inline(__always) static func of(_ a: F4) -> F4 { least(most(a, .zero), F4(repeating: 1)) } }
private enum Radians: One { @inline(__always) static func of(_ a: F4) -> F4 { a * 0.017453292 } }
private enum Degrees: One { @inline(__always) static func of(_ a: F4) -> F4 { a * 57.29578 } }

private enum Add: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { a + b } }
private enum Subtract: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { a - b } }
private enum Multiply: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { a * b } }
private enum Divide: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { a / b } }
private enum AddInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) &+ uint(b)) } }
private enum SubtractInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) &- uint(b)) } }
private enum MultiplyInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) &* uint(b)) } }
private enum Less: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(a .< b) } }
private enum LessEqual: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(a .<= b) } }
private enum Equal: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(a .== b) } }
private enum NotEqual: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(a .!= b) } }
private enum LessInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(int(a) .< int(b)) } }
private enum LessEqualInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(int(a) .<= int(b)) } }
private enum LessUInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(uint(a) .< uint(b)) } }
private enum LessEqualUInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(uint(a) .<= uint(b)) } }
private enum EqualBits: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(uint(a) .== uint(b)) } }
private enum NotEqualBits: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(uint(a) .!= uint(b)) } }
private enum BitAnd: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) & uint(b)) } }
private enum BitOr: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) | uint(b)) } }
private enum BitXor: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) ^ uint(b)) } }
private enum ShiftLeft: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) &<< (uint(b) & 31)) } }
private enum ShiftRight: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(uint(a) &>> (uint(b) & 31)) } }
private enum ShiftRightInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { bits(int(a) &>> (int(b) & 31)) } }
private enum Min: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { least(a, b) } }
private enum Max: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { most(a, b) } }
private enum MinInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { pick(int(a) .< int(b), a, b) } }
private enum MaxInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { pick(int(a) .> int(b), a, b) } }
private enum MinUInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { pick(uint(a) .< uint(b), a, b) } }
private enum MaxUInt: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { pick(uint(a) .> uint(b), a, b) } }
private enum Remainder: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { a - b * (a / b).rounded(.towardZero) } }
private enum Modulo: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { a - b * (a / b).rounded(.down) } }
private enum Step: Two { @inline(__always) static func of(_ a: F4, _ b: F4) -> F4 { flag(.!(b .< a)) } }

private enum Clamp: Three { @inline(__always) static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 { least(most(a, b), c) } }
private enum ClampInt: Three { @inline(__always) static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 { MinInt.of(MaxInt.of(a, b), c) } }
private enum ClampUInt: Three { @inline(__always) static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 { MinUInt.of(MaxUInt.of(a, b), c) } }
private enum Mix: Three { @inline(__always) static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 { a + (b - a) * c } }
private enum Fma: Three { @inline(__always) static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 { a * b + c } }
private enum Smoothstep: Three {
    @inline(__always) static func of(_ a: F4, _ b: F4, _ c: F4) -> F4 {
        let t = least(most((c - a) / (b - a), .zero), F4(repeating: 1))
        return t * t * (3 - 2 * t)
    }
}

struct LoomShaderMachineBuilder {
    typealias Code = LoomShaderMachine.Code
    typealias Block = LoomShaderMachine.Block

    struct Function {
        let locals: [Int]
        let result: Int
        let body: Block
    }

    private struct Part {
        let run: Block
    }

    private struct Piece {
        let code: Code?
        let at: Int
        let count: Int
        var to = 0
    }

    private struct Index {
        let code: Code?
        let at: Int
        let last: Int32
        let width: Int32
        let unsigned: Bool
    }

    let program: LoomShaderProgram
    let samplers: LoomShaderMachine.SamplerBox
    var initial: [SIMD4<Float>] = []
    var entry: Block = { _ in }
    var result = 0
    var inputs: [LoomShaderInput: Int] = [:]
    var reads: Set<LoomShaderInput> = []
    var arguments = 0
    var readsNeighbors = false
    var globals: [Int] = []
    var functions: [Function] = []
    var function: LoomShaderFunction?
    var functionIndex = 0
    var locals: [Int] = []
    var returnSlot = 0
    var level = 0
    var deepest = 0
    var levels: [Int] = []
    var cost = 0.0
    var costs: [Double] = []

    init(program: LoomShaderProgram, samplers: LoomShaderMachine.SamplerBox) {
        self.program = program
        self.samplers = samplers
    }

    func fail() -> LoomShaderProgramError { LoomShaderProgramError("shader program does not fit the CPU evaluator") }

    mutating func alloc(_ n: Int) throws -> Int {
        let at = initial.count
        guard at + n <= LoomShaderMachine.maxRegisters else { throw fail() }
        initial += Array(repeating: .zero, count: n)
        cost += Double(n)
        return at
    }

    mutating func build() throws {
        try program.validate()
        arguments = try alloc(32)
        for input in LoomShaderInput.allCases where input.available(in: program.kind) {
            inputs[input] = try alloc(input.type.components)
        }
        for (i, t) in program.globals.enumerated() {
            let at = try alloc(t.components)
            globals.append(at)
            var offset = at
            for v in program.globalValues[i] {
                let n = t.element.components
                try constant(v, into: offset, n)
                offset += n
            }
        }
        for (i, f) in program.functions.enumerated() {
            function = f
            functionIndex = i
            cost = 0
            locals = try f.locals.map { try alloc($0.components) }
            returnSlot = try alloc(f.returns.components)
            deepest = 0
            let body = try block(f.body)
            guard deepest <= LoomShaderMachine.maxLevels else { throw fail() }
            levels.append(deepest)
            costs.append(cost)
            functions.append(Function(locals: locals, result: returnSlot, body: body))
        }
        entry = functions[functions.count - 1].body
        result = functions[functions.count - 1].result
    }

    mutating func constant(_ e: LoomShaderExpr, into at: Int, _ n: Int) throws {
        let (code, src) = try expr(e)
        var s = LoomShaderLanes(r: initial)
        code?(&s)
        for k in 0 ..< n { s.r[at + k] = s.r[src + k] }
        initial = s.r
    }

    func type(_ e: LoomShaderExpr) -> LoomShaderType {
        (try? program.type(of: e, in: function, function: functionIndex)) ?? .float
    }

    mutating func block(_ body: [LoomShaderStmt]) throws -> Block {
        level += 1
        deepest = max(deepest, level)
        defer { level -= 1 }
        let parts = try body.map { Part(run: try stmt($0)) }
        if parts.count == 1 { return parts[0].run }
        return { s in
            for i in parts.indices {
                parts[i].run(&s)
                if s.active == 0 { return }
            }
        }
    }

    mutating func stmt(_ s: LoomShaderStmt) throws -> Block {
        switch s {
        case let .assign(slot, path, e):
            var t = function!.locals[slot]
            let base = locals[slot]
            var steps: [Index] = []
            var lanes: [Int]?
            for step in path {
                switch step {
                case let .swizzle(c): lanes = c
                case let .index(i):
                    let (code, at) = try expr(i)
                    let count = t.isArray ? t.count : t.isMatrix ? t.columns : t.size
                    t = t.element
                    steps.append(Index(code: code, at: at, last: Int32(count - 1), width: Int32(t.components), unsigned: type(i).scalar == .uint))
                }
            }
            let (code, src) = try expr(e)
            let n = type(e).components
            cost += Double(1 + n)
            let map = lanes ?? Array(0 ..< n), first = base + map[0], known = cost
            let value = lanes != nil && n > 1 && src == base ? try alloc(n) : src
            cost = known
            if steps.isEmpty, lanes == nil || n == 1 {
                if n == 1 {
                    return { s in
                        code?(&s)
                        s.store(s.r[src], first)
                    }
                }
                return { s in
                    code?(&s)
                    for k in 0 ..< n { s.store(s.r[src &+ k], first &+ k) }
                }
            }
            return { [steps] s in
                code?(&s)
                if value != src { for k in 0 ..< n { s.r[value &+ k] = s.r[src &+ k] } }
                if s.started == 1 {
                    var at = Int32(base)
                    for k in steps.indices {
                        steps[k].code?(&s)
                        at &+= index(s.r[steps[k].at].x, unsigned: steps[k].unsigned, steps[k].last) &* steps[k].width
                    }
                    for k in 0 ..< n { s.r[Int(at) &+ map[k]] = s.r[value &+ k] }
                    return
                }
                var offset = I4(repeating: Int32(base))
                for k in steps.indices {
                    steps[k].code?(&s)
                    offset = offset &+ index(s.r[steps[k].at], unsigned: steps[k].unsigned, steps[k].last) &* steps[k].width
                }
                if isSame(offset) {
                    for k in 0 ..< n { s.store(s.r[value &+ k], Int(offset.x) &+ map[k]) }
                } else {
                    for i in 0 ..< 4 where s.active >> UInt32(i) & 1 != 0 {
                        for k in 0 ..< n { s.r[Int(offset[i]) &+ map[k]][i] = s.r[value &+ k][i] }
                    }
                }
            }
        case let .branch(c, a, b):
            cost += 1
            let (code, at) = try expr(c)
            let yes = try block(a), no = try block(b)
            return { s in
                code?(&s)
                let entered = s.active, taken = entered & LoomShaderLanes.bits(s.r[at] .!= 0)
                if taken == entered { return yes(&s) }
                if taken == 0 { return no(&s) }
                s.active = taken
                yes(&s)
                let after = s.active
                s.active = entered & ~taken
                no(&s)
                s.active |= after
            }
        case let .loop(slot, start, count, step, body):
            let at = locals[slot]
            let outside = cost
            let inner = try block(body)
            cost = outside + (cost - outside + 1) * Double(count)
            return { s in
                let (skipped, left) = (s.skipped, s.left)
                s.left = 0
                for k in 0 ..< count {
                    s.store(F4(repeating: bits(start &+ Int32(k) &* step)), at)
                    s.skipped = 0
                    inner(&s)
                    s.active |= s.skipped
                    if s.active == 0 { break }
                }
                s.active |= s.left
                (s.skipped, s.left) = (skipped, left)
            }
        case let .result(e):
            cost += Double(1 + function!.returns.components)
            guard let e else { return { s in s.active = 0 } }
            let (code, src) = try expr(e)
            let n = function!.returns.components
            let dst = returnSlot
            return { s in
                code?(&s)
                for k in 0 ..< n { s.store(s.r[src + k], dst + k) }
                s.active = 0
            }
        case .exit: return { s in
                s.left |= s.active
                s.active = 0
            }
        case .skip: return { s in
                s.skipped |= s.active
                s.active = 0
            }
        }
    }

    mutating func expr(_ e: LoomShaderExpr) throws -> (Code?, Int) {
        level += 1
        deepest = max(deepest, level)
        defer { level -= 1 }
        return try code(e)
    }

    private mutating func literal(_ v: Float) throws -> Int {
        let at = try alloc(1)
        initial[at] = F4(repeating: v)
        return at
    }

    private mutating func code(_ e: LoomShaderExpr) throws -> (Code?, Int) {
        switch e {
        case let .float(v): return (nil, try literal(v))
        case let .int(v): return (nil, try literal(bits(v)))
        case let .uint(v): return (nil, try literal(bits(v)))
        case let .bool(v): return (nil, try literal(v ? 1 : 0))
        case let .local(slot): return (nil, locals[slot])
        case let .global(i): return (nil, globals[i])
        case let .input(i):
            reads.insert(i)
            return (nil, inputs[i] ?? 0)
        case let .argument(i):
            let (code, at) = try expr(i)
            let unsigned = type(i).scalar == .uint
            let dst = try alloc(4), base = arguments
            return ({ s in
                code?(&s)
                Self.gather(&s, at, unsigned: unsigned, last: 7, 4, base, dst)
            }, dst)
        case let .unary(op, a):
            let t = type(a)
            let (code, at) = try expr(a)
            let n = t.components, dst = try alloc(n)
            switch (op, t.scalar) {
            case (.negate, .float): return (Self.one(Negate.self, code, at, n, dst), dst)
            case (.negate, _): return (Self.one(NegateInt.self, code, at, n, dst), dst)
            case (.not, _): return (Self.one(Not.self, code, at, n, dst), dst)
            case (.bitNot, _): return (Self.one(BitNot.self, code, at, n, dst), dst)
            }
        case let .binary(op, a, b): return try binary(op, a, b, type(e))
        case let .select(c, a, b):
            let (cc, ca) = try expr(c), (ac, aa) = try expr(a), (bc, ba) = try expr(b)
            let n = type(e).components, dst = try alloc(n)
            return ({ s in
                cc?(&s)
                let mask = s.r[ca] .!= 0, taken = s.active & LoomShaderLanes.bits(mask)
                if taken != 0 { ac?(&s) }
                if taken != s.active { bc?(&s) }
                if taken == s.active {
                    for k in 0 ..< n { s.r[dst + k] = s.r[aa + k] }
                } else if taken == 0 {
                    for k in 0 ..< n { s.r[dst + k] = s.r[ba + k] }
                } else {
                    for k in 0 ..< n { s.r[dst + k] = pick(mask, s.r[aa + k], s.r[ba + k]) }
                }
            }, dst)
        case let .call(f, args):
            let callee = functions[f]
            deepest = max(deepest, level + levels[f])
            cost += costs[f] + Double(1 + program.functions[f].returns.components)
            var values: [Piece] = []
            for (i, a) in args.enumerated() {
                let (code, at) = try expr(a)
                values.append(Piece(code: code, at: at, count: program.functions[f].locals[i].components, to: callee.locals[i]))
            }
            let body = callee.body, src = callee.result, n = program.functions[f].returns.components
            let dst = try alloc(n), clear = args.count < callee.locals.count ? callee.locals[args.count] : src
            cost += Double(values.reduce(0) { $0 + $1.count })
            return ({ [values] s in
                for i in values.indices { values[i].code?(&s) }
                for i in values.indices {
                    for k in 0 ..< values[i].count { s.r[values[i].to &+ k] = s.r[values[i].at &+ k] }
                }
                for k in clear ..< src &+ n { s.r[k] = .zero }
                let (active, skipped, left) = (s.active, s.skipped, s.left)
                body(&s)
                (s.active, s.skipped, s.left) = (active, skipped, left)
                for k in 0 ..< n { s.r[dst &+ k] = s.r[src &+ k] }
            }, dst)
        case let .intrinsic(k, args): return try intrinsic(k, args, type(e))
        case let .construct(t, args):
            let dst = try alloc(t.components)
            var pieces: [Piece] = []
            for a in args {
                let (code, at) = try expr(a)
                pieces.append(Piece(code: code, at: at, count: type(a).components))
            }
            let total = t.components
            if args.allSatisfy({ if case .float = $0 { true } else { false } }), !t.isMatrix, args.count == 1 || args.count == total {
                for k in 0 ..< total { initial[dst + k] = initial[pieces[args.count == 1 ? 0 : k].at] }
                return (nil, dst)
            }
            if args.count == 1, pieces[0].count == 1 {
                let code = pieces[0].code, at = pieces[0].at
                let diagonal = t.isMatrix ? t.size : 0
                return ({ s in
                    code?(&s)
                    let v = s.r[at]
                    if diagonal > 0 {
                        for k in 0 ..< total { s.r[dst + k] = k % (diagonal + 1) == 0 ? v : .zero }
                    } else {
                        for k in 0 ..< total { s.r[dst + k] = v }
                    }
                }, dst)
            }
            return ({ [pieces] s in
                var o = dst
                for i in pieces.indices {
                    pieces[i].code?(&s)
                    for k in 0 ..< pieces[i].count { s.r[o &+ k] = s.r[pieces[i].at &+ k] }
                    o += pieces[i].count
                }
            }, dst)
        case let .convert(s, a):
            let from = type(a).scalar
            let (code, at) = try expr(a)
            let n = type(a).components, dst = try alloc(n)
            @inline(__always) func lanes(_ f: @escaping (Float) -> Float) -> (Code?, Int) {
                ({ s in
                    code?(&s)
                    for k in 0 ..< n {
                        let v = s.r[at + k]
                        s.r[dst + k] = Self.each(s.active) { f(v[$0]) }
                    }
                }, dst)
            }
            switch (from, s) {
            case (.float, .int): return lanes { $0.isNaN ? 0 : bits(Int32(max(-2_147_483_648, min(2_147_483_520, $0)))) }
            case (.float, .uint): return lanes { $0.isNaN ? 0 : bits(UInt32(max(0, min(4_294_967_040, $0)))) }
            case (.int, .float): return (Self.one(FromInt.self, code, at, n, dst), dst)
            case (.uint, .float): return lanes { Float($0.bitPattern) }
            case (.bool, .int), (.bool, .uint): return (Self.one(FromBool.self, code, at, n, dst), dst)
            default: return (Self.one(Copy.self, code, at, n, dst), dst)
            }
        case let .swizzle(a, c):
            let (code, at) = try expr(a)
            let dst = try alloc(c.count)
            if c.count == 1 { return (code, at + c[0]) }
            return ({ s in
                code?(&s)
                for (k, lane) in c.enumerated() { s.r[dst + k] = s.r[at + lane] }
            }, dst)
        case let .index(a, i):
            let t = type(a)
            let (ac, aa) = try expr(a), (ic, ia) = try expr(i)
            let count = t.isArray ? t.count : t.isMatrix ? t.columns : t.size
            let width = t.element.components, dst = try alloc(width)
            let unsigned = type(i).scalar == .uint
            return ({ s in
                ac?(&s)
                ic?(&s)
                Self.gather(&s, ia, unsigned: unsigned, last: Int32(count - 1), width, aa, dst)
            }, dst)
        case let .sample(texture, uv, lod):
            let (uc, ua) = try expr(uv)
            var lc: Code?
            var la = -1
            if let lod { (lc, la) = try expr(lod) }
            let dst = try alloc(4)
            let box = samplers
            return ({ s in
                uc?(&s)
                lc?(&s)
                for i in 0 ..< 4 where s.active >> UInt32(i) & 1 != 0 {
                    let v = box.sample(texture, SIMD2(s.r[ua][i], s.r[ua + 1][i]), la >= 0 ? s.r[la][i] : nil)
                    for c in 0 ..< 4 { s.r[dst + c][i] = v[c] }
                }
            }, dst)
        }
    }

    private static func one<Op: One>(_: Op.Type, _ code: Code?, _ from: Int, _ n: Int, _ to: Int) -> Code {
        if n == 1 {
            return { s in
                code?(&s)
                s.r[to] = Op.of(s.r[from])
            }
        }
        return { s in
            code?(&s)
            for k in 0 ..< n { s.r[to &+ k] = Op.of(s.r[from &+ k]) }
        }
    }

    @inline(__always)
    private static func gather(_ s: inout LoomShaderLanes, _ at: Int, unsigned: Bool, last: Int32, _ width: Int, _ from: Int, _ to: Int) {
        let k = s.started == 1 ? I4(repeating: index(s.r[at].x, unsigned: unsigned, last)) : index(s.r[at], unsigned: unsigned, last)
        if s.started == 1 || isSame(k) {
            let from = from &+ Int(k.x) &* width
            for c in 0 ..< width { s.r[to &+ c] = s.r[from &+ c] }
        } else {
            let x = Int(k.x) &* width, y = Int(k.y) &* width, z = Int(k.z) &* width, w = Int(k.w) &* width
            for c in 0 ..< width {
                let at = from &+ c
                s.r[to &+ c] = F4(s.r[at &+ x].x, s.r[at &+ y].y, s.r[at &+ z].z, s.r[at &+ w].w)
            }
        }
    }

    @inline(__always)
    private static func each(_ lanes: UInt32, _ f: (Int) -> Float) -> F4 {
        lanes == 1 ? F4(f(0), 0, 0, 0) : F4(lanes & 1 != 0 ? f(0) : 0, lanes & 2 != 0 ? f(1) : 0, lanes & 4 != 0 ? f(2) : 0, lanes & 8 != 0 ? f(3) : 0)
    }

    mutating func binary(_ op: LoomShaderBinary, _ a: LoomShaderExpr, _ b: LoomShaderExpr, _ t: LoomShaderType) throws -> (Code?, Int) {
        let at = type(a), bt = type(b)
        let (ac, aa) = try expr(a), (bc, ba) = try expr(b)
        let dst = try alloc(t.components)
        if op == .multiply, at.isMatrix || bt.isMatrix, !(at.isScalar || bt.isScalar) {
            let rows = at.isMatrix ? at.size : 1
            let inner = at.isMatrix ? at.columns : at.size
            let cols = bt.isMatrix ? bt.columns : 1
            let rowsOut = at.isMatrix ? at.size : 1
            let vectorLeft = !at.isMatrix
            cost += Double((inner - 1) * t.components)
            return ({ s in
                ac?(&s)
                bc?(&s)
                if vectorLeft {
                    for c in 0 ..< cols {
                        var sum = F4.zero
                        for k in 0 ..< inner { sum += s.r[aa + k] * s.r[ba + c * bt.size + k] }
                        s.r[dst + c] = sum
                    }
                } else {
                    for c in 0 ..< cols {
                        for row in 0 ..< rowsOut {
                            var sum = F4.zero
                            for k in 0 ..< inner { sum += s.r[aa + k * rows + row] * s.r[ba + c * inner + k] }
                            s.r[dst + c * rowsOut + row] = sum
                        }
                    }
                }
            }, dst)
        }
        let n = max(at.components, bt.components)
        let sa = at.components == 1 ? 0 : 1, sb = bt.components == 1 ? 0 : 1
        func map<Op: Two>(_: Op.Type, swapped: Bool = false) -> (Code?, Int) {
            let (x, y, dx, dy) = swapped ? (ba, aa, sb, sa) : (aa, ba, sa, sb)
            if n == 1 {
                return ({ s in
                    ac?(&s)
                    bc?(&s)
                    s.r[dst] = Op.of(s.r[x], s.r[y])
                }, dst)
            }
            return ({ s in
                ac?(&s)
                bc?(&s)
                for k in 0 ..< n { s.r[dst &+ k] = Op.of(s.r[x &+ k &* dx], s.r[y &+ k &* dy]) }
            }, dst)
        }
        @inline(__always) func lanes(_ f: @escaping (Float, Float) -> Float) -> (Code?, Int) {
            ({ s in
                ac?(&s)
                bc?(&s)
                for k in 0 ..< n {
                    let x = s.r[aa + k * sa], y = s.r[ba + k * sb]
                    s.r[dst + k] = Self.each(s.active) { f(x[$0], y[$0]) }
                }
            }, dst)
        }
        switch (op, at.scalar) {
        case (.add, .float): return map(Add.self)
        case (.subtract, .float): return map(Subtract.self)
        case (.multiply, .float): return map(Multiply.self)
        case (.divide, .float): return map(Divide.self)
        case (.add, .int), (.add, .uint): return map(AddInt.self)
        case (.subtract, .int), (.subtract, .uint): return map(SubtractInt.self)
        case (.multiply, .int), (.multiply, .uint): return map(MultiplyInt.self)
        case (.divide, .int): return lanes { a, b in
                let x = Int32(bitPattern: a.bitPattern), y = Int32(bitPattern: b.bitPattern)
                return y == 0 || y == -1 && x == .min ? a : bits(x / y)
            }
        case (.divide, .uint): return lanes { $1.bitPattern == 0 ? $0 : bits($0.bitPattern / $1.bitPattern) }
        case (.remainder, .int): return lanes { a, b in
                let x = Int32(bitPattern: a.bitPattern), y = Int32(bitPattern: b.bitPattern)
                return y == 0 || y == -1 ? 0 : bits(x % y)
            }
        case (.remainder, .uint): return lanes { $1.bitPattern == 0 ? 0 : bits($0.bitPattern % $1.bitPattern) }
        case (.less, .float): return map(Less.self)
        case (.lessEqual, .float): return map(LessEqual.self)
        case (.greater, .float): return map(Less.self, swapped: true)
        case (.greaterEqual, .float): return map(LessEqual.self, swapped: true)
        case (.less, .int): return map(LessInt.self)
        case (.lessEqual, .int): return map(LessEqualInt.self)
        case (.greater, .int): return map(LessInt.self, swapped: true)
        case (.greaterEqual, .int): return map(LessEqualInt.self, swapped: true)
        case (.less, _): return map(LessUInt.self)
        case (.lessEqual, _): return map(LessEqualUInt.self)
        case (.greater, _): return map(LessUInt.self, swapped: true)
        case (.greaterEqual, _): return map(LessEqualUInt.self, swapped: true)
        case (.equal, .float), (.equal, .bool): return map(Equal.self)
        case (.notEqual, .float), (.notEqual, .bool): return map(NotEqual.self)
        case (.equal, _): return map(EqualBits.self)
        case (.notEqual, _): return map(NotEqualBits.self)
        case (.bitAnd, _): return map(BitAnd.self)
        case (.bitOr, _): return map(BitOr.self)
        case (.bitXor, _): return map(BitXor.self)
        case (.shiftLeft, _): return map(ShiftLeft.self)
        case (.shiftRight, .int): return map(ShiftRightInt.self)
        case (.shiftRight, _): return map(ShiftRight.self)
        case (.and, _), (.or, _):
            let isAnd = op == .and
            return ({ s in
                ac?(&s)
                let known = s.r[aa] .!= 0, open = s.active & LoomShaderLanes.bits(isAnd ? known : .!known)
                if open == 0 {
                    s.r[dst] = isAnd ? .zero : F4(repeating: 1)
                } else {
                    bc?(&s)
                    let other = s.r[ba] .!= 0
                    s.r[dst] = flag(isAnd ? known .& other : known .| other)
                }
            }, dst)
        default: return (nil, dst)
        }
    }

    mutating func intrinsic(_ k: LoomShaderIntrinsic, _ args: [LoomShaderExpr], _ t: LoomShaderType) throws -> (Code?, Int) {
        var codes: [Code?] = []
        var at: [Int] = []
        for a in args {
            let (c, o) = try expr(a)
            codes.append(c)
            at.append(o)
        }
        let kind = type(args[0])
        let n = kind.components
        let dst = try alloc(t.components)
        let integer = kind.scalar != .float
        switch k {
        case .exp, .exp2, .log, .log2, .sin, .cos, .tan, .asin, .acos, .atan, .sinh, .cosh, .tanh, .pow, .atan2: cost += Double(15 * n)
        default: break
        }
        let first = codes[0], second = codes.count > 1 ? codes[1] : nil, third = codes.count > 2 ? codes[2] : nil
        let a = at[0], b = at.count > 1 ? at[1] : 0, c = at.count > 2 ? at[2] : 0
        @inline(__always) func run(_ body: @escaping (inout LoomShaderLanes) -> Void) -> (Code?, Int) {
            ({ s in
                first?(&s)
                second?(&s)
                third?(&s)
                body(&s)
            }, dst)
        }
        func map<Op: One>(_: Op.Type) -> (Code?, Int) { (Self.one(Op.self, first, a, n, dst), dst) }
        func map<Op: Two>(_: Op.Type) -> (Code?, Int) {
            ({ s in
                first?(&s)
                second?(&s)
                for i in 0 ..< n { s.r[dst &+ i] = Op.of(s.r[a &+ i], s.r[b &+ i]) }
            }, dst)
        }
        func map<Op: Three>(_: Op.Type) -> (Code?, Int) {
            ({ s in
                first?(&s)
                second?(&s)
                third?(&s)
                for i in 0 ..< n { s.r[dst &+ i] = Op.of(s.r[a &+ i], s.r[b &+ i], s.r[c &+ i]) }
            }, dst)
        }
        @inline(__always) func call1(_ f: @escaping (Float) -> Float) -> (Code?, Int) {
            run { s in
                for i in 0 ..< n {
                    let x = s.r[a + i]
                    s.r[dst + i] = Self.each(s.active) { f(x[$0]) }
                }
            }
        }
        @inline(__always) func call2(_ f: @escaping (Float, Float) -> Float) -> (Code?, Int) {
            run { s in
                for i in 0 ..< n {
                    let x = s.r[a + i], y = s.r[b + i]
                    s.r[dst + i] = Self.each(s.active) { f(x[$0], y[$0]) }
                }
            }
        }
        @inline(__always) func dot(_ r: [F4], _ x: Int, _ y: Int) -> F4 {
            var sum = F4.zero
            for i in 0 ..< n { sum += r[x + i] * r[y + i] }
            return sum
        }
        let one = F4(repeating: 1)
        switch k {
        case .abs: return kind.scalar == .uint ? map(Copy.self) : integer ? map(AbsInt.self) : map(Abs.self)
        case .min: return kind.scalar == .uint ? map(MinUInt.self) : integer ? map(MinInt.self) : map(Min.self)
        case .max: return kind.scalar == .uint ? map(MaxUInt.self) : integer ? map(MaxInt.self) : map(Max.self)
        case .clamp: return kind.scalar == .uint ? map(ClampUInt.self) : integer ? map(ClampInt.self) : map(Clamp.self)
        case .sign: return map(Sign.self)
        case .floor: return map(Floor.self)
        case .ceil: return map(Ceil.self)
        case .round: return map(Round.self)
        case .trunc: return map(Trunc.self)
        case .fract: return map(Fract.self)
        case .sqrt: return map(Root.self)
        case .rsqrt: return map(InverseRoot.self)
        case .exp: return call1 { Foundation.exp($0) }
        case .exp2: return call1 { Foundation.exp2($0) }
        case .log: return call1 { Foundation.log($0) }
        case .log2: return call1 { Foundation.log2($0) }
        case .sin: return call1 { Foundation.sin($0) }
        case .cos: return call1 { Foundation.cos($0) }
        case .tan: return call1 { Foundation.tan($0) }
        case .asin: return call1 { Foundation.asin($0) }
        case .acos: return call1 { Foundation.acos($0) }
        case .atan: return call1 { Foundation.atan($0) }
        case .sinh: return call1 { Foundation.sinh($0) }
        case .cosh: return call1 { Foundation.cosh($0) }
        case .tanh: return call1 { Foundation.tanh($0) }
        case .saturate: return map(Saturate.self)
        case .radians: return map(Radians.self)
        case .degrees: return map(Degrees.self)
        case .fwidth, .dfdx, .dfdy:
            readsNeighbors = true
            return run { s in
                for i in 0 ..< n {
                    let v = s.r[a + i], isAlone = s.spread .== 0
                    let across = F4(v.y - v.x, v.y - v.x, v.w - v.z, v.w - v.z) * s.spread, down = F4(v.z - v.x, v.w - v.y, v.z - v.x, v.w - v.y) * s.spread
                    s.r[dst + i] = (k == .dfdx ? across : k == .dfdy ? down : Abs.of(across) + Abs.of(down)).replacing(with: 0, where: isAlone)
                }
            }
        case .pow: return call2 { Foundation.pow($0, $1) }
        case .atan2: return call2 { Foundation.atan2($0, $1) }
        case .fmod: return map(Remainder.self)
        case .mod: return map(Modulo.self)
        case .step: return map(Step.self)
        case .mix: return map(Mix.self)
        case .fma: return map(Fma.self)
        case .smoothstep: return map(Smoothstep.self)
        case .length: return run { s in s.r[dst] = dot(s.r, a, a).squareRoot() }
        case .dot: return run { s in s.r[dst] = dot(s.r, a, b) }
        case .distance: return run { s in
                var sum = F4.zero
                for i in 0 ..< n {
                    let d = s.r[a + i] - s.r[b + i]
                    sum += d * d
                }
                s.r[dst] = sum.squareRoot()
            }
        case .normalize: return run { s in
                let l = one / dot(s.r, a, a).squareRoot()
                for i in 0 ..< n { s.r[dst + i] = s.r[a + i] * l }
            }
        case .cross: return run { s in
                let x0 = s.r[a], y0 = s.r[a + 1], z0 = s.r[a + 2], x1 = s.r[b], y1 = s.r[b + 1], z1 = s.r[b + 2]
                s.r[dst] = y0 * z1 - z0 * y1
                s.r[dst + 1] = z0 * x1 - x0 * z1
                s.r[dst + 2] = x0 * y1 - y0 * x1
            }
        case .reflect: return run { s in
                let d = 2 * dot(s.r, b, a)
                for i in 0 ..< n { s.r[dst + i] = s.r[a + i] - d * s.r[b + i] }
            }
        case .faceforward: return run { s in
                let flip = pick(dot(s.r, c, b) .< 0, one, -one)
                for i in 0 ..< n { s.r[dst + i] = s.r[a + i] * flip }
            }
        case .refract: return run { s in
                let eta = s.r[c], d = dot(s.r, b, a)
                let kk = one - eta * eta * (one - d * d)
                for i in 0 ..< n { s.r[dst + i] = pick(kk .< 0, .zero, eta * s.r[a + i] - (eta * d + kk.squareRoot()) * s.r[b + i]) }
            }
        case .transpose:
            let size = kind.size
            return run { s in
                for col in 0 ..< size { for row in 0 ..< size { s.r[dst + row * size + col] = s.r[a + col * size + row] } }
            }
        case .determinant:
            let size = kind.size
            cost += size == 2 ? 7 : size == 3 ? 14 : 100
            @inline(__always) func minor(_ s: LoomShaderLanes, _ first: Int, _ x: Int, _ y: Int, _ z: Int) -> F4 {
                let p = a + first * size, q = p + size, r = q + size
                let one = s.r[q + y] * s.r[r + z] - s.r[r + y] * s.r[q + z], two = s.r[p + y] * s.r[r + z] - s.r[r + y] * s.r[p + z]
                return s.r[p + x] * one - s.r[q + x] * two + s.r[r + x] * (s.r[p + y] * s.r[q + z] - s.r[q + y] * s.r[p + z])
            }
            switch size {
            case 2: return run { s in s.r[dst] = s.r[a] * s.r[a + 3] - s.r[a + 2] * s.r[a + 1] }
            case 3: return run { s in s.r[dst] = minor(s, 0, 0, 1, 2) }
            default: return run { s in
                    var sum = F4.zero
                    sum += one * s.r[a] * minor(s, 1, 1, 2, 3)
                    sum += -one * s.r[a + 1] * minor(s, 1, 0, 2, 3)
                    sum += one * s.r[a + 2] * minor(s, 1, 0, 1, 3)
                    sum += -one * s.r[a + 3] * minor(s, 1, 0, 1, 2)
                    s.r[dst] = sum
                }
            }
        }
    }
}
