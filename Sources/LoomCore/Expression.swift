import CLoomBridge
import Foundation
import LoomBridge

public struct SlotField: Hashable {
    public let slot: Int
    public let name: String
}

public struct Expr: Hashable {
    private struct Edge: Equatable {
        let index: Int
        let base: Int?
    }

    private struct Reads: Equatable {
        var usesLocals = false
        var refinable = false
        var lowest = Int.max
        var deps = SlotSet(), whole = SlotSet()
        var fields: [SlotField] = []
        var edges: [Edge] = []

        init() {}

        init?(_ r: inout LoomRustReader) {
            guard let local = r.byte(), let refined = r.byte(), let low = r.count(),
                  let slots = r.counts(), let full = r.counts() else { return nil }
            usesLocals = local != 0
            refinable = refined != 0
            lowest = low == Int(UInt32.max) ? Int.max : low
            for slot in slots { deps.insert(slot) }
            for slot in full { whole.insert(slot) }
            guard let fields: [SlotField] = r.items(minimum: 8, { r in
                guard let slot = r.count(), let name = r.text() else { return nil }
                return SlotField(slot: slot, name: name)
            }), let edges: [Edge] = r.items(minimum: 8, { r in
                guard let index = r.count(), let base = r.count() else { return nil }
                return Edge(index: index, base: base == Int(UInt32.max) ? nil : base)
            }) else { return nil }
            self.fields = fields
            self.edges = edges
        }
    }

    private final class Program {
        let code: [[Instr]]
        let execution: Bool
        private let lock = NSLock()
        private var results: [Reads]?

        init(_ code: [[Instr]], execution: Bool = false) { self.code = code; self.execution = execution }
        init(_ value: Reads) { code = []; execution = false; results = [value] }

        func read(_ index: Int) -> Reads {
            lock.lock()
            defer { lock.unlock() }
            if let results { return results[index] }
            let packet = LoomRustPacket(.list(code.map { .list($0.map(Self.input)) })).bytes
            guard let bytes = try? loom_expression_reads(execution ? 1 : 0, packet, packet.count).bytes() else { return Reads() }
            var reader = LoomRustReader(bytes)
            guard let values = reader.items(minimum: 22, Reads.init), reader.isAtEnd, values.count == code.count else { return Reads() }
            results = values
            return values[index]
        }

        private static func input(_ op: Instr) -> Value {
            switch op {
            case let .slot(s): return .int(Int(s))
            case let .field(name): return .string(name)
            case let .local(l): return .list([.int(Int(l))])
            case let .apply(f, _): return .list([.int(Int(f)), .null])
            case let .each(_, f, base): return .list([.int(Int(f)), .int(Int(base))])
            default: return .null
            }
        }
    }

    public var code: [Instr]
    private var program: Program?
    private var index = 0

    public init(code: [Instr]) { self.code = code; program = Program([code]) }
    init(unlinked code: [Instr]) { self.code = code }

    public static func link(_ exprs: inout [Expr]) { link(&exprs, execution: true) }

    static func link(_ exprs: inout [Expr], execution: Bool) {
        guard !exprs.isEmpty else { return }
        let program = Program(exprs.map(\.code), execution: execution)
        for i in exprs.indices {
            exprs[i].program = program
            exprs[i].index = i
        }
    }

    private var reads: Reads {
        get { (program ?? Program([code])).read(index) }
        set { program = Program(newValue); index = 0 }
    }

    public var usesLocals: Bool {
        get { reads.usesLocals }
        set { reads.usesLocals = newValue }
    }
    public var calls: Bool { !reads.edges.isEmpty }
    var refinable: Bool { reads.refinable }
    public var lowestLocal: Int { reads.lowest }
    func callees() -> [(index: Int, base: Int?)] { reads.edges.map { ($0.index, $0.base) } }
    public var deps: SlotSet {
        get { reads.deps }
        set { reads.deps = newValue }
    }
    public var wholeDeps: SlotSet {
        get { reads.whole }
        set { reads.whole = newValue }
    }
    public var fieldDeps: [SlotField] {
        get { reads.fields }
        set { reads.fields = newValue }
    }

    public static func == (a: Expr, b: Expr) -> Bool {
        a.code == b.code && (a.program === b.program && a.index == b.index || a.reads == b.reads)
    }
    public func hash(into hasher: inout Hasher) { hasher.combine(code) }
}
