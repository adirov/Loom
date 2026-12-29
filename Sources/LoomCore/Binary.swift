import CLoomBridge
import LoomBridge
import Foundation
import LoomWireBytes

public struct DecodeError: Error, CustomStringConvertible {
    public let message: String
    public let offset: Int
    public init(message: String, offset: Int) {
        self.message = message
        self.offset = offset
    }
    public var description: String { "loom decode error at \(offset): \(message)" }
}

public struct DecodeLimits {
    public var maxBytes = 16 << 20
    public var maxNodes = 200_000
    public var maxExprs = 200_000
    public var maxInstrs = 64
    public var maxStrings = 200_000
    public var maxCollection = 100_000
    public var maxDepth = 64
    public var maxShapes = 16_384
    public var vectors = VectorLimits.app
    var checksVectors = true
    public init() {}

    public static let bundled: DecodeLimits = {
        var limits = DecodeLimits()
        limits.maxDepth = 128
        return limits
    }()
}

struct Writer {
    private struct UnicodeKey: Hashable {
        let text: String

        static func == (lhs: Self, rhs: Self) -> Bool {
            #if canImport(ObjectiveC)
            return (lhs.text as NSString).isEqual(to: rhs.text)
            #else
            return lhs.text.utf8.elementsEqual(rhs.text.utf8)
            #endif
        }

        func hash(into hasher: inout Hasher) {
            var digest: UInt64 = 0xcbf29ce484222325
            for byte in text.utf8 {
                digest = (digest ^ UInt64(byte)) &* 0x100000001b3
            }
            hasher.combine(digest)
        }
    }

    var bytes: [UInt8] = []
    private var asciiStrings: [String: Int] = [:]
    private var unicodeStrings: [UnicodeKey: Int] = [:]
    var stringList: [String] = []
    private var shapes: [ObjectIdentifier: Int] = [:]
    private var lastShape: (ObjectIdentifier, Int)?
    var shapeKeyIndices: [[Int]] = []
    var shaped = true
    var uses = LoomBinaryUses()

    mutating func instruction(_ tag: UInt8) {
        uses.instructions |= 1 << tag
        u8(tag)
    }

    mutating func u8(_ v: UInt8) { bytes.append(v) }

    mutating func propKey(_ key: PropKey) -> UInt8 {
        let raw = key.rawValue
        u8(UInt8(truncatingIfNeeded: raw))
        let high = UInt8(truncatingIfNeeded: raw >> 8)
        uses.high |= high
        return high << PropKey.valueTagBits
    }

    private static func store(_ text: String, index: inout Int, in list: inout [String]) -> Int {
        if index < 0 {
            index = list.count
            list.append(text)
        }
        return index
    }

    mutating func intern(_ s: String) -> Int {
        if s.utf8.count == s.utf16.count {
            if let last = stringList.last, last.utf8.count == s.utf8.count && last == s { return stringList.count - 1 }
            return Self.store(s, index: &asciiStrings[s, default: -1], in: &stringList)
        }
        return Self.store(s, index: &unicodeStrings[UnicodeKey(text: s), default: -1], in: &stringList)
    }

    mutating func shape(_ s: LoomShape) {
        let key = ObjectIdentifier(s)
        if let lastShape, lastShape.0 == key { uint(lastShape.1); return }
        let index = shapes[key] ?? shapeKeyIndices.count
        if index == shapeKeyIndices.count {
            let indices = s.keys.map { intern($0) }
            shapeKeyIndices.append(indices)
            shapes[key] = index
        }
        lastShape = (key, index)
        uint(index)
    }

    mutating func varint(_ v: UInt64) {
        var v = v
        while v >= 0x80 {
            bytes.append(UInt8(v & 0x7f) | 0x80)
            v >>= 7
        }
        bytes.append(UInt8(v))
    }

    mutating func uint(_ v: Int) { varint(UInt64(max(0, v))) }
    mutating func sint(_ v: Int) { varint(UInt64(bitPattern: Int64((v << 1) ^ (v >> 63)))) }

    mutating func string(_ s: String) {
        uint(intern(s))
    }

    mutating func double(_ d: Double) {
        let bits = d.bitPattern
        for i in 0..<8 { bytes.append(UInt8(truncatingIfNeeded: bits >> (UInt64(i) * 8))) }
    }

    mutating func value(_ v: Value) {
        switch v {
        case .null: u8(0)
        case let .bool(b): u8(b ? 2 : 1)
        case let .int(i): u8(3); sint(i)
        case let .double(d): u8(4); double(d)
        case let .string(s): u8(5); string(s)
        case let .list(l):
            u8(6); uint(l.count)
            for e in l { value(e) }
        case let .record(r):
            if r.isEmpty || !shaped {
                u8(7); uint(r.count)
                for (k, v) in r { string(k); value(v) }
            } else {
                u8(8); shape(r.shape)
                for v in r.values { value(v) }
            }
        case let .spans(s):
            value(s.asValueList())
        }
    }
}

struct Reader {
    let bytes: [UInt8]
    var pos = 0
    var version: UInt16 = 1
    var strings: [String] = []
    var shapes: [LoomShape] = []
    let limits: DecodeLimits
    var depth = 0
    var remainingValues = LoomRuntimeLimits.valueNodes
    var remainingInstructions = LoomRuntimeLimits.valueNodes
    var internsShapes = true

    init(_ bytes: [UInt8], limits: DecodeLimits) {
        self.bytes = bytes
        self.limits = limits
    }

    func fail(_ m: String) -> DecodeError { DecodeError(message: m, offset: pos) }

    static func hash(_ bytes: [UInt8], from start: Int, to end: Int) -> UInt64 {
        loom_document_fingerprint(bytes, bytes.count, start, end)
    }

    mutating func chargeInstructions(_ count: Int) throws {
        guard count <= remainingInstructions else { throw fail("too many instructions") }
        remainingInstructions -= count
    }

    mutating func u8() throws -> UInt8 {
        guard pos < bytes.count else { throw fail("unexpected end") }
        defer { pos += 1 }
        return bytes[pos]
    }

    @inline(__always)
    mutating func varint() throws -> UInt64 {
        if pos < bytes.count {
            let b = bytes[pos]
            if b < 0x80 {
                pos += 1
                return UInt64(b)
            }
        }
        return try readVarintSlow()
    }

    @inline(never)
    private mutating func readVarintSlow() throws -> UInt64 {
        if pos + 1 < bytes.count, bytes[pos + 1] < 0x80 {
            defer { pos += 2 }
            return UInt64(bytes[pos] & 0x7f) | UInt64(bytes[pos + 1]) << 7
        }
        return try accept(loom_binary_long(bytes, bytes.count, pos))
    }

    private mutating func accept(_ result: LoomBinaryRead) throws -> UInt64 {
        pos = result.offset
        guard result.failure.id == 0, result.failure.state == LOOM_BRIDGE_DONE else {
            throw fail(String(decoding: try result.failure.bytes(), as: UTF8.self))
        }
        return result.value
    }

    mutating func children(_ count: Int, nodes: Int) throws -> NodeChildren {
        guard count > 0 else { return NodeChildren() }
        var list: [Int32] = []
        let limit = UInt32(clamping: nodes)
        let first = try accept(loom_binary_children(bytes, bytes.count, pos, limit, count, &list, 0))
        if first > 0 { return NodeChildren(run: Int32(first - 1), count: count) }
        list = [Int32](repeating: 0, count: min(count, bytes.count - pos))
        _ = try accept(loom_binary_children(bytes, bytes.count, pos, limit, list.count, &list, list.count))
        if list.count < count { throw fail("unexpected end") }
        return NodeChildren(list: list)
    }

    @inline(never)
    private func overLimit(_ value: UInt64, _ max: Int) -> DecodeError {
        fail("value \(value) over limit \(max)")
    }

    @inline(__always)
    mutating func uint(max: Int = Int(Int32.max)) throws -> Int {
        let v = try varint()
        guard max >= 0, v <= UInt64(max) else { throw overLimit(v, max) }
        return Int(v)
    }

    @inline(__always)
    mutating func sint() throws -> Int {
        let v = try varint()
        return Int(Int64(bitPattern: (v >> 1) ^ (0 &- (v & 1))))
    }

    @inline(never)
    private func outOfRange(_ index: Int, _ count: Int) -> DecodeError { fail("index \(index) out of range \(count)") }

    @inline(never)
    private func noString(_ index: Int) -> DecodeError { fail("string index \(index)") }

    @inline(__always)
    mutating func index32(below count: Int) throws -> Int32 {
        let v = try uint()
        guard v < count else { throw outOfRange(v, count) }
        return Int32(truncatingIfNeeded: v)
    }

    @inline(__always)
    mutating func string() throws -> String {
        let i = try uint()
        guard i < strings.count else { throw noString(i) }
        return strings[i]
    }

    private var literals: [UInt64: (start: Int, length: Int, literal: LoomRecordLiteral)] = [:]

    mutating func literal(count: Int) throws -> LoomRecordLiteral {
        let start = pos
        for _ in 0..<count {
            let i = try uint()
            guard i < strings.count else { throw noString(i) }
        }
        let length = pos - start, hash = Reader.hash(bytes, from: start, to: pos)
        let known = literals[hash]
        if let known, known.length == length, loom_document_equal(bytes, bytes.count, known.start, start, length) { return known.literal }
        var keys: [String] = []
        keys.reserveCapacity(count)
        pos = start
        for _ in 0..<count { keys.append(try string()) }
        let literal = LoomRecordLiteral(keys)
        if known == nil { literals[hash] = (start, length, literal) }
        return literal
    }

    @inline(__always)
    mutating func shape() throws -> LoomShape {
        let i = try uint()
        guard i < shapes.count else { throw fail("shape index \(i)") }
        return shapes[i]
    }

    mutating func shapeTable() throws {
        let count = try uint(max: limits.maxShapes)
        var keysLeft = limits.maxStrings
        shapes.reserveCapacity(min(count, bytes.count - pos))
        for _ in 0..<count {
            let n = try uint(max: limits.maxCollection)
            keysLeft -= n
            guard n > 0, keysLeft >= 0 else { throw fail("bad shape") }
            var keys: [String] = []
            keys.reserveCapacity(n)
            for _ in 0..<n {
                let k = try string()
                if let last = keys.last, !(last < k) { throw fail("shape keys not sorted") }
                keys.append(k)
            }
            shapes.append(internsShapes ? LoomShape.of(sorted: keys) : LoomShape.detached(sorted: keys))
        }
    }

    mutating func double() throws -> Double {
        guard pos + 8 <= bytes.count else { throw fail("unexpected end") }
        defer { pos += 8 }
        return Double(bitPattern: LoomWireBytes.u64(bytes, at: pos))
    }

    @inline(__always)
    mutating func value() throws -> Value {
        guard remainingValues > 0 else { throw fail("too many constant values") }
        remainingValues -= 1
        guard depth < limits.maxDepth else { throw fail("value too deep") }
        let tag = try u8()
        if tag > 5 { return try collection(tag) }
        switch tag {
        case 0: return .null
        case 1: return .bool(false)
        case 2: return .bool(true)
        case 3: return .int(try sint())
        case 4: return .double(try double())
        default: return .string(try string())
        }
    }

    @inline(never)
    private mutating func collection(_ tag: UInt8) throws -> Value {
        depth += 1
        defer { depth -= 1 }
        switch tag {
        case 6:
            let n = try uint(max: limits.maxCollection)
            var l: [Value] = []
            l.reserveCapacity(min(n, bytes.count - pos))
            for _ in 0..<n { l.append(try value()) }
            return .list(l)
        case 7:
            let n = try uint(max: limits.maxCollection)
            var r: [String: Value] = [:]
            for _ in 0..<n { r[try string()] = try value() }
            return .record(r)
        case 8:
            let shape = try self.shape()
            var l: [Value] = []
            l.reserveCapacity(min(shape.count, bytes.count - pos))
            for _ in 0..<shape.count { l.append(try value()) }
            return .record(LoomRecord(shape: shape, values: l))
        default: throw fail("bad value tag")
        }
    }
}

struct PropListPool {
    private let nodes: Int
    private var plan: LoomPropPlan
    private var storage: [UInt32]

    init(nodes: Int) {
        self.nodes = nodes
        plan = loom_prop_plan(nodes, 0)
        storage = [UInt32](repeating: 0, count: plan.words)
        storage[0] = UInt32(plan.slots)
    }

    @inline(__always)
    mutating func recall(_ reader: inout Reader, from start: Int, count: Int) -> Int? {
        let hit = loom_prop_list(reader.bytes, reader.bytes.count, &storage, storage.count, start, 0, count, reader.remainingValues, 0)
        guard hit.index >= 0 else { return nil }
        reader.pos = hit.end
        reader.remainingValues = Int(hit.remaining)
        return Int(hit.index)
    }

    @inline(__always)
    mutating func share(_ bytes: [UInt8], from start: Int, to end: Int, count: Int, constantValues: Int, node: Int) -> Int? {
        if storage[1] == plan.capacity {
            plan = loom_prop_plan(nodes, plan.capacity)
            storage += [UInt32](repeating: 0, count: plan.words - storage.count)
        }
        let hit = loom_prop_list(bytes, bytes.count, &storage, storage.count, start, end, count, constantValues, node)
        return hit.index >= 0 && hit.index < node ? Int(hit.index) : nil
    }
}

extension Document {
    public func encoded() -> Data { encoded(formatVersion: Document.formatVersion) }

    func encoded(formatVersion requested: UInt16) -> Data {
        var body = Writer()
        let version = requested
        body.shaped = version >= 6
        body.bytes.reserveCapacity(actions.count * 16 + nodes.count * 8)
        body.string(title)
        body.uint(state.count)
        for s in state { body.string(s.name); body.value(s.initial) }
        if version >= 2 {
            body.uint(functions.count)
            for f in functions { body.string(f) }
        }
        body.uint(exprs.count)
        for e in exprs {
            body.uint(e.code.count)
            for i in e.code { Self.encode(i, &body) }
        }
        body.uint(actions.count)
        for a in actions { body.uses.actions |= a.wireTags; Self.encode(a.ops, &body) }
        body.uint(nodes.count)
        for n in nodes {
            body.u8(n.kind.rawValue)
            body.u8(n.locals)
            body.uint(n.props.count)
            for p in n.props {
                let keyHigh = body.propKey(p.key)
                switch p.value {
                case let .constant(v): body.u8(keyHigh); body.value(v)
                case let .expr(e): body.u8(keyHigh | 1); body.uint(Int(e))
                case let .binding(s): body.u8(keyHigh | 2); body.uint(Int(s))
                case let .action(a): body.u8(keyHigh | 3); body.uint(Int(a))
                }
            }
            body.uint(n.children.count)
            for c in n.children { body.uint(Int(c)) }
        }
        body.uint(Int(root))
        if version >= 3 {
            body.uint(handlers.count)
            for h in handlers { body.string(h.name); body.uint(h.parameters); body.uint(Int(h.action)) }
        }
        if version >= 4 {
            body.uint(sources.count)
            for s in sources {
                body.uint(Int(s.slot)); body.uint(Int(s.function)); body.uint(s.args.count)
                for a in s.args { body.uint(Int(a)) }
            }
            body.value(.record(meta))
        }
        let written = loom_binary_version(version, body.uses, hasAsyncActions, !body.shapeKeyIndices.isEmpty, !vectors.isEmpty)
        if written >= 5 {
            body.uint(vectors.count)
            for v in vectors { LoomVector.encode(v.content, &body) }
        }
        if written >= 7 {
            var exclusiveIndices: [Int] = []
            for (i, a) in actions.enumerated() where a.exclusive { exclusiveIndices.append(i) }
            if !exclusiveIndices.isEmpty {
                body.uint(exclusiveIndices.count)
                for i in exclusiveIndices { body.uint(i) }
            }
        }
        var out = Writer()
        out.bytes = Document.magic
        out.u8(UInt8(written & 0xff))
        out.u8(UInt8(written >> 8))
        out.uint(body.stringList.count)
        for s in body.stringList {
            let utf8 = s.utf8
            out.uint(utf8.count)
            out.bytes.append(contentsOf: utf8)
        }
        if written >= 6 {
            out.uint(body.shapeKeyIndices.count)
            for indices in body.shapeKeyIndices {
                out.uint(indices.count)
                for index in indices { out.uint(index) }
            }
        }
        out.bytes += body.bytes
        return Data(out.bytes)
    }

    static func encode(_ i: Instr, _ w: inout Writer) {
        switch i {
        case let .push(v): w.u8(0); w.value(v)
        case let .slot(s): w.u8(1); w.uint(Int(s))
        case let .local(l): w.u8(2); w.uint(Int(l))
        case let .field(name): w.u8(3); w.string(name)
        case .index: w.u8(4)
        case let .unary(op): w.u8(5); w.u8(op.rawValue)
        case let .binary(op): w.u8(6); w.u8(op.rawValue)
        case let .jump(t): w.u8(7); w.uint(Int(t))
        case let .jumpIfFalse(t): w.u8(8); w.uint(Int(t))
        case let .shortCircuit(op, t): w.instruction(18); w.u8(op.rawValue); w.uint(Int(t))
        case let .call(fn, argc):
            w.uses.builtin = max(w.uses.builtin, fn.rawValue)
            w.u8(9); w.u8(fn.rawValue); w.u8(argc)
        case let .host(index, argc): w.u8(13); w.uint(Int(index)); w.u8(argc)
        case let .apply(f, argc): w.u8(14); w.uint(Int(f)); w.u8(argc)
        case let .each(op, f, base):
            w.uses.each = max(w.uses.each, op.rawValue)
            w.u8(15); w.u8(op.rawValue); w.uint(Int(f)); w.u8(base)
        case let .frame(n): w.instruction(16); w.u8(n)
        case let .store(l): w.instruction(17); w.u8(l)
        case let .concat(n): w.u8(10); w.uint(Int(n))
        case let .makeList(n): w.u8(11); w.uint(Int(n))
        case let .makeRecord(literal):
            w.u8(12); w.uint(literal.keys.count)
            for k in literal.keys { w.string(k) }
        }
    }

    static func encode(_ ops: [ActionOp], _ w: inout Writer) {
        w.uint(ops.count)
        for op in ops {
            w.u8(op.wireTag)
            switch op {
            case let .set(s, e): w.uint(Int(s)); w.uint(Int(e))
            case let .append(s, e): w.uint(Int(s)); w.uint(Int(e))
            case let .remove(s, e): w.uint(Int(s)); w.uint(Int(e))
            case let .toggle(s): w.uint(Int(s))
            case let .emit(name, args):
                w.string(name); w.uint(args.count)
                for a in args { w.uint(Int(a)) }
            case let .setField(s, i, f, e): w.uint(Int(s)); w.uint(Int(i)); w.string(f); w.uint(Int(e))
            case let .animate(d, inner): w.uint(Int(d)); encode(inner, &w)
            case let .ifElse(c, t, o): w.uint(Int(c)); encode(t, &w); encode(o, &w)
            case let .host(f, args):
                w.uint(Int(f)); w.uint(args.count)
                for a in args { w.uint(Int(a)) }
            case let .bind(e): w.uint(Int(e))
            case let .setLocal(i, e): w.uint(Int(i)); w.uint(Int(e))
            case let .setIndex(s, i, e): w.uint(Int(s)); w.uint(Int(i)); w.uint(Int(e))
            case let .timer(kind, key, delay, target, inner):
                w.u8(kind.rawValue); w.uint(Int(delay))
                if let key { w.uint(Int(key) + 1) } else { w.uint(0) }
                switch target {
                case .discard: w.u8(0)
                case .bind: w.u8(1)
                case let .local(index): w.u8(2); w.uint(Int(index))
                case let .state(index): w.u8(3); w.uint(Int(index))
                }
                encode(inner, &w)
            case let .cancelTimer(expr):
                w.uint(Int(expr))
            case let .awaitHost(f, args, timeout, resultLocal, resume, catchLocal, onError):
                w.uint(Int(f))
                w.uint(args.count)
                for a in args { w.uint(Int(a)) }
                for index in [timeout, resultLocal, resume, catchLocal, onError] { w.uint(index < 0 ? 0 : Int(index) + 1) }
            case let .jump(target):
                w.uint(Int(target))
            case let .awaitGroup(race, branches, timeout, resultLocal, resume, catchLocal, onError):
                w.u8(race ? 1 : 0); w.uint(branches.count)
                for branch in branches {
                    w.uint(Int(branch.function)); w.uint(branch.args.count)
                    for arg in branch.args { w.uint(Int(arg)) }
                }
                for index in [timeout, resultLocal, resume, catchLocal, onError] { w.uint(index < 0 ? 0 : Int(index) + 1) }
            }
        }
    }

    public struct BinaryPrefix {
        fileprivate let reader: Reader
        public var encodedByteCount: Int { reader.bytes.count }
    }

    public init(data: Data, limits: DecodeLimits = DecodeLimits()) throws {
        try self.init(binaryPrefix: Self.prepareBinaryPrefix(data, limits: limits))
    }

    public struct Summary: Equatable {
        public let title: String
        public let state: [String]
        public let functions: [String]
    }

    public static func summary(of data: Data, limits: DecodeLimits = DecodeLimits()) throws -> Summary {
        var r = try prepareBinaryPrefix(data, limits: limits).reader
        r.internsShapes = false
        let (title, state, functions) = try readHeader(&r)
        return Summary(title: title, state: state.map(\.name), functions: functions)
    }

    private static func readHeader(_ r: inout Reader) throws -> (String, [StateSlot], [String]) {
        if r.version >= 6 { try r.shapeTable() }
        let title = try r.string()
        let stateCount = try r.uint(max: 4096)
        var state: [StateSlot] = []
        state.reserveCapacity(min(stateCount, r.bytes.count - r.pos))
        for _ in 0..<stateCount { state.append(StateSlot(name: try r.string(), initial: try r.value())) }
        var functions: [String] = []
        if r.version >= 2 {
            let functionCount = try r.uint(max: 1024)
            functions.reserveCapacity(min(functionCount, r.bytes.count - r.pos))
            for _ in 0..<functionCount {
                let name = try r.string()
                guard validName(name, limit: 128, dot: true) else { throw r.fail("bad function name") }
                functions.append(name)
            }
        }
        return (title, state, functions)
    }

    public static func prepareBinaryPrefix(_ data: Data, limits: DecodeLimits = DecodeLimits()) throws -> BinaryPrefix {
        guard data.count <= limits.maxBytes else { throw DecodeError(message: "too large", offset: 0) }
        var r = Reader([UInt8](data), limits: limits)
        guard r.bytes.count >= 6, Array(r.bytes[0..<4]) == Document.magic else { throw r.fail("bad magic") }
        r.pos = 4
        let version = UInt16(try r.u8()) | UInt16(try r.u8()) << 8
        guard version >= 1 && version <= Document.formatVersion else { throw r.fail("unsupported version \(version)") }
        r.version = version
        let stringCount = try r.uint(max: limits.maxStrings)
        r.strings.reserveCapacity(min(stringCount, r.bytes.count))
        for _ in 0..<stringCount {
            let len = try r.uint(max: min(r.bytes.count, LoomRuntimeLimits.stringBytes))
            guard len <= r.bytes.count - r.pos else { throw r.fail("string past end") }
            let slice = r.bytes[r.pos..<r.pos + len]
            let decoded = slice.starts(with: [0xEF, 0xBB, 0xBF]) ? String(bytes: slice, encoding: .utf8) : LoomWireBytes.text(slice)
            guard let s = decoded else { throw r.fail("bad utf8") }
            r.pos += len
            r.strings.append(s)
        }
        return BinaryPrefix(reader: r)
    }

    public init(binaryPrefix: BinaryPrefix) throws {
        var r = binaryPrefix.reader
        let version = r.version
        let limits = r.limits
        let (title, state, functions) = try Self.readHeader(&r)
        let stateCount = state.count
        let exprCount = try r.uint(max: limits.maxExprs)
        var exprs: [Expr] = []
        exprs.reserveCapacity(min(exprCount, r.bytes.count - r.pos))
        for _ in 0..<exprCount {
            let n = try r.uint(max: 4096)
            try r.chargeInstructions(n)
            var code: [Instr] = []
            code.reserveCapacity(min(n, r.bytes.count - r.pos))
            var invalidJump = false
            for pc in 0..<n { code.append(try Self.decodeInstr(&r, at: pc, of: n, &invalidJump, stateCount: stateCount, functionCount: functions.count, exprCount: exprCount)) }
            guard !invalidJump else { throw r.fail("bad jump target") }
            exprs.append(Expr(unlinked: code))
        }

        let actionCount = try r.uint(max: limits.maxExprs)
        var actions: [Action] = []
        actions.reserveCapacity(min(actionCount, r.bytes.count - r.pos))
        for _ in 0..<actionCount {
            var tags: UInt32 = 0
            let ops = try Self.decodeOps(&r, stateCount: stateCount, exprCount: exprCount, functionCount: functions.count, actionCount: actionCount, depth: 0, tags: &tags)
            actions.append(Action(ops: ops, tags: tags))
        }

        let nodeCount = try r.uint(max: limits.maxNodes)
        var nodes: [Node] = []
        let capacity = min(nodeCount, (r.bytes.count - r.pos) / 4)
        var propertyLists = PropListPool(nodes: capacity)
        nodes.reserveCapacity(capacity)
        var links = [Int32](repeating: 0, count: capacity + 1)
        links.reserveCapacity(capacity * 2 + 1)
        links[0] = Int32(clamping: links.count)
        for _ in 0..<nodeCount {
            guard let kind = NodeKind(rawValue: try r.u8()) else { throw r.fail("bad node kind") }
            let locals = try r.u8()
            let propsStart = r.pos
            let pc = try r.uint(max: 64)
            var props: [Prop] = []
            if pc > 0, let known = propertyLists.recall(&r, from: propsStart, count: pc) {
                props = nodes[known].props
            } else if pc > 0 {
                let remainingValues = r.remainingValues
                props.reserveCapacity(pc)
                for _ in 0..<pc {
                    let keyLow = try r.u8()
                    let tag = try r.u8()
                    let keyHigh = tag >> PropKey.valueTagBits
                    guard keyHigh == 0 || version >= 9 else { throw r.fail("bad prop tag") }
                    guard let key = PropKey(rawValue: UInt16(keyHigh) << 8 | UInt16(keyLow)) else { throw r.fail("bad prop key") }
                    switch tag & PropKey.valueTagMask {
                    case 0: props.append(Prop(key, .constant(try r.value())))
                    case 1:
                        let index = try r.index32(below: exprCount)
                        props.append(Prop(key, .expr(index)))
                    case 2: props.append(Prop(key, .binding(try r.index32(below: stateCount))))
                    case 3: props.append(Prop(key, .action(try r.index32(below: actionCount))))
                    default: throw r.fail("bad prop tag")
                    }
                }
                if let prior = propertyLists.share(r.bytes, from: propsStart, to: r.pos, count: pc, constantValues: remainingValues - r.remainingValues, node: nodes.count) {
                    props = nodes[prior].props
                }
            }
            let cc = try r.uint(max: nodeCount)
            let children = try r.children(cc, nodes: nodeCount)
            if cc != 0 { links.append(contentsOf: children) }
            nodes.append(Node(kind: kind, props: props, children: children, locals: locals))
            links[nodes.count] = Int32(clamping: links.count)
        }
        let root = try r.index32(below: max(nodeCount, 1))
        var handlers: [Handler] = []
        if version >= 3 {
            let handlerCount = try r.uint(max: 256)
            handlers.reserveCapacity(min(handlerCount, r.bytes.count - r.pos))
            for _ in 0..<handlerCount {
                let name = try r.string()
                guard Self.validName(name, limit: 64, dot: false) else { throw r.fail("bad handler name") }
                let parameters = try r.uint(max: 16)
                handlers.append(Handler(name: name, parameters: parameters, action: try r.index32(below: actionCount)))
            }
        }
        var sources: [Source] = []
        var meta = LoomRecord()
        if version >= 4 {
            let sourceCount = try r.uint(max: 64)
            sources.reserveCapacity(min(sourceCount, r.bytes.count - r.pos))
            for _ in 0..<sourceCount {
                let slot = try r.index32(below: stateCount)
                let function = try r.index32(below: functions.count)
                let args = try Self.arguments(&r, 16, exprCount)
                sources.append(Source(slot: slot, function: function, args: args))
            }
            guard case let .record(m) = try r.value() else { throw r.fail("bad meta") }
            guard m.count <= 64 else { throw r.fail("too much meta") }
            meta = m
        }
        var vectors: [LoomVector] = []
        if version >= 5 {
            let vectorCount = try r.uint(max: 4096)
            var nodesLeft = limits.vectors.maxNodes
            var pointsLeft = limits.vectors.maxPoints
            for _ in 0..<vectorCount {
                let v = try LoomVector.decode(&r)
                nodesLeft -= v.content.nodes.count + v.content.clipNodes.count
                pointsLeft -= v.content.pointCount
                guard nodesLeft >= 0, pointsLeft >= 0 else { throw r.fail("vectors over limit") }
                vectors.append(v)
            }
        }
        if version >= 7, r.pos < r.bytes.count {
            let exclusiveCount = try r.uint(max: actionCount)
            for _ in 0..<exclusiveCount {
                let idx = Int(try r.index32(below: actionCount))
                actions[idx].exclusive = true
            }
        }
        guard nodeCount > 0 else { throw r.fail("no nodes") }
        guard r.pos == r.bytes.count else { throw r.fail("trailing bytes") }
        let result = loom_document_validate(links, links.count, root, max(0, limits.maxDepth))
        if result != 0 {
            throw DecodeError(message: result < 0 ? "tree too deep" : "node graph is not a tree", offset: Int(abs(result) - 1))
        }
        Expr.link(&exprs, execution: false)
        self.init(title: title, state: state, linked: exprs, actions: actions, nodes: nodes, root: root, functions: functions, handlers: handlers, sources: sources, meta: meta, vectors: vectors)
    }

    static func validName(_ name: String, limit: Int, dot: Bool) -> Bool {
        if name.utf8.allSatisfy({ $0 < 128 }) {
            return loom_document_valid_name(name, name.utf8.count, max(0, limit), dot)
        }
        guard name.count <= limit else { return false }
        let letters = String(name.map { $0.isLetter || $0.isNumber ? "a" : $0 })
        return loom_document_valid_name(letters, letters.utf8.count, max(0, limit), dot)
    }

    static func decodeInstr(_ r: inout Reader, at pc: Int, of count: Int, _ invalidJump: inout Bool, stateCount: Int, functionCount: Int, exprCount: Int) throws -> Instr {
        let tag = try r.u8()
        switch tag {
        case 0: return .push(try r.value())
        case 1: return .slot(try r.index32(below: stateCount))
        case 2: return .local(Int32(try r.uint(max: 255)))
        case 3: return .field(try r.string())
        case 4:
            return .index
        case 5:
            guard let op = UnaryOp(rawValue: try r.u8()) else { throw r.fail("bad unary") }
            return .unary(op)
        case 6:
            guard let op = BinaryOp(rawValue: try r.u8()) else { throw r.fail("bad binary") }
            return .binary(op)
        case 7: return .jump(try jump(&r, from: pc, within: count, &invalidJump))
        case 8: return .jumpIfFalse(try jump(&r, from: pc, within: count, &invalidJump))
        case 9:
            guard let fn = Builtin(rawValue: try r.u8()), loom_binary_instruction(r.version, tag, fn.rawValue) else { throw r.fail("bad builtin") }
            return .call(fn, try r.u8())
        case 10: return .concat(UInt16(try r.uint(max: 4096)))
        case 11:
            return .makeList(UInt16(try r.uint(max: 4096)))
        case 12:
            return .makeRecord(try r.literal(count: try r.uint(max: 256)))
        case 13:
            let index = try r.index32(below: functionCount)
            let argc = try r.u8()
            guard argc <= 16 else { throw r.fail("too many arguments") }
            return .host(index, argc)
        case 14:
            let f = try r.index32(below: exprCount)
            let argc = try r.u8()
            guard argc <= 64 else { throw r.fail("too many arguments") }
            return .apply(f, argc)
        case 15:
            guard let op = EachOp(rawValue: try r.u8()), loom_binary_instruction(r.version, tag, op.rawValue) else { throw r.fail("bad each op") }
            let f = try r.index32(below: exprCount), base = try r.u8()
            return .each(op, f, base)
        case 16 where loom_binary_instruction(r.version, tag, 0):
            let n = try r.u8()
            guard n <= 64 else { throw r.fail("frame too large") }
            return .frame(n)
        case 17 where loom_binary_instruction(r.version, tag, 0):
            let l = try r.u8()
            guard l < 64 else { throw r.fail("bad store") }
            return .store(l)
        case 18 where loom_binary_instruction(r.version, tag, 0):
            guard let op = BinaryOp(rawValue: try r.u8()), op.shortCircuits else { throw r.fail("bad short circuit") }
            return .shortCircuit(op, try jump(&r, from: pc, within: count, &invalidJump))
        default: throw r.fail("bad instr")
        }
    }

    @inline(__always)
    private static func jump(_ r: inout Reader, from pc: Int, within count: Int, _ invalid: inout Bool) throws -> Int32 {
        let target = try r.uint(max: 4096)
        if target <= pc || target > count { invalid = true }
        return Int32(target)
    }

    private static func arguments(_ r: inout Reader, _ limit: Int, _ expressions: Int) throws -> [Int32] {
        let count = try r.uint(max: limit)
        var args: [Int32] = []
        args.reserveCapacity(count)
        for _ in 0..<count { args.append(try r.index32(below: expressions)) }
        return args
    }

    private static func continuation(_ r: inout Reader, _ expressions: Int, _ actions: Int) throws -> (Int32, Int32, Int32, Int32, Int32) {
        func index(_ limit: Int) throws -> Int32 { Int32(try r.uint(max: limit) - 1) }
        let locals = LoomRuntimeLimits.actionLocals
        return try (index(expressions), index(locals), index(actions), index(locals), index(actions))
    }

    static func decodeOps(_ r: inout Reader, stateCount: Int, exprCount: Int, functionCount: Int, actionCount: Int, depth: Int, tags: inout UInt32) throws -> [ActionOp] {
        func block(_ r: inout Reader) throws -> [ActionOp] {
            try decodeOps(&r, stateCount: stateCount, exprCount: exprCount, functionCount: functionCount, actionCount: actionCount, depth: depth + 1, tags: &tags)
        }
        guard depth < 16 else { throw r.fail("actions too deep") }
        let n = try r.uint(max: 1024)
        try r.chargeInstructions(n)
        var ops: [ActionOp] = []
        ops.reserveCapacity(min(n, r.bytes.count - r.pos))
        for _ in 0..<n {
            let tag = try r.u8()
            tags |= 1 << tag
            switch tag {
            case 0: ops.append(.set(slot: try r.index32(below: stateCount), expr: try r.index32(below: exprCount)))
            case 1: ops.append(.append(slot: try r.index32(below: stateCount), expr: try r.index32(below: exprCount)))
            case 2: ops.append(.remove(slot: try r.index32(below: stateCount), index: try r.index32(below: exprCount)))
            case 3: ops.append(.toggle(slot: try r.index32(below: stateCount)))
            case 4:
                let name = try r.string()
                let args = try arguments(&r, 64, exprCount)
                ops.append(.emit(name: name, args: args))
            case 5:
                ops.append(.setField(slot: try r.index32(below: stateCount), index: try r.index32(below: exprCount), field: try r.string(), expr: try r.index32(below: exprCount)))
            case 6:
                let d = Int32(try r.uint(max: 60_000))
                ops.append(.animate(duration: d, ops: try block(&r)))
            case 7:
                let c = try r.index32(below: exprCount)
                let t = try block(&r)
                let o = try block(&r)
                ops.append(.ifElse(cond: c, then: t, otherwise: o))
            case 8:
                let f = try r.index32(below: functionCount)
                let args = try arguments(&r, 16, exprCount)
                ops.append(.host(function: f, args: args))
            case 9: ops.append(.bind(expr: try r.index32(below: exprCount)))
            case 10: ops.append(.setLocal(index: Int32(try r.uint(max: 255)), expr: try r.index32(below: exprCount)))
            case 11: ops.append(.setIndex(slot: try r.index32(below: stateCount), index: try r.index32(below: exprCount), expr: try r.index32(below: exprCount)))
            case 12 where loom_binary_action(r.version, 12):
                guard let kind = LoomTimerKind(rawValue: try r.u8()) else { throw r.fail("bad timer kind") }
                let delay = try r.index32(below: exprCount)
                let key = try r.uint(max: exprCount)
                guard loom_binary_timer(kind.rawValue, key > 0) else { throw r.fail("bad timer key") }
                let target: LoomTimerTarget
                switch try r.u8() {
                case 0: target = .discard
                case 1: target = .bind
                case 2: target = .local(Int32(try r.uint(max: 255)))
                case 3: target = .state(try r.index32(below: stateCount))
                default: throw r.fail("bad timer target")
                }
                let inner = try block(&r)
                ops.append(.timer(kind: kind, key: key == 0 ? nil : Int32(key - 1), delay: delay, target: target, ops: inner))
            case 13 where loom_binary_action(r.version, 13):
                ops.append(.cancelTimer(expr: try r.index32(below: exprCount)))
            case 14 where loom_binary_action(r.version, 14):
                let f = try r.index32(below: functionCount)
                let args = try arguments(&r, 16, exprCount)
                let (timeout, resultLocal, resume, catchLocal, onError) = try continuation(&r, exprCount, actionCount)
                ops.append(.awaitHost(function: f, args: args, timeout: timeout, resultLocal: resultLocal, resume: resume, catchLocal: catchLocal, onError: onError))
            case 15 where loom_binary_action(r.version, 15):
                ops.append(.jump(action: try r.index32(below: actionCount)))
            case 16 where loom_binary_action(r.version, 16):
                let mode = try r.u8()
                let count = try r.uint(max: 8)
                guard mode <= 1, count >= 2 else { throw r.fail("bad await group") }
                var branches: [LoomAwaitBranch] = []
                for _ in 0..<count {
                    let function = try r.index32(below: functionCount)
                    let args = try arguments(&r, 16, exprCount)
                    branches.append(LoomAwaitBranch(function: function, args: args))
                }
                let (timeout, result, resume, errorLocal, onError) = try continuation(&r, exprCount, actionCount)
                ops.append(.awaitGroup(race: mode == 1, branches: branches, timeout: timeout, resultLocal: result, resume: resume, catchLocal: errorLocal, onError: onError))
            default: throw r.fail("bad action op")
            }
        }
        return ops
    }
}
