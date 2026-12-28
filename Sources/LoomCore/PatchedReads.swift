struct LoomNodeReads: Equatable {
    static let scopes: UInt64 = 1 << 63
    static let known: UInt64 = 1 << 62
    static let everyName: UInt64 = known - 1
    static let everything = LoomNodeReads(locals: ~0, whole: ~0, names: everyName | known)

    var locals: UInt64 = 0
    var whole: UInt64 = 0
    var names: UInt64 = 0

    var hasScopes: Bool { names & LoomNodeReads.scopes != 0 }

    @inline(__always)
    static func bit(_ local: Int) -> UInt64 {
        local < 0 ? ~0 : 1 << UInt64(Swift.min(local, 63))
    }

    mutating func add(_ local: Int32) {
        let bit = LoomNodeReads.bit(Int(local))
        locals |= bit
        whole |= bit
    }

    mutating func add(_ local: Int32, name: UInt64) {
        locals |= LoomNodeReads.bit(Int(local))
        names |= name
    }

    mutating func addEverything() {
        locals = ~0
        whole = ~0
        names |= LoomNodeReads.everyName
    }

    mutating func formUnion(_ other: LoomNodeReads) {
        locals |= other.locals
        whole |= other.whole
        names |= other.names
    }
}

struct LoomPatchedReads {
    var whole: UInt64 = 0
    var locals: UInt64 = 0
    var names: UInt64 = 0

    @inline(__always)
    func touches(_ reads: LoomNodeReads) -> Bool {
        if reads.locals & whole | reads.whole & locals != 0 { return true }
        return reads.locals & locals != 0 && reads.names & names != 0
    }
}

final class LoomNodeReadTable {
    private let document: Document
    private var table: [LoomNodeReads] = []
    private var nameBits: [String: UInt64] = [:]
    private var recent: [(names: [String], bits: UInt64)] = []
    private static let recentLimit = 4

    init(_ document: Document) {
        self.document = document
    }

    @inline(__always)
    func reads(_ node: Int32) -> LoomNodeReads {
        let n = Int(node)
        return n >= 0 && n < table.count ? table[n] : find(n)
    }

    func names(_ names: [String]) -> UInt64 {
        for known in recent where known.names == names { return known.bits }
        if table.isEmpty { _ = find(0) }
        var bits: UInt64 = 0
        for name in names { bits |= nameBits[name, default: 0] }
        if recent.count == LoomNodeReadTable.recentLimit { recent.removeFirst() }
        recent.append((names, bits))
        return bits
    }

    private func find(_ n: Int) -> LoomNodeReads {
        if table.isEmpty { (table, nameBits) = document.memoized("nodeReads") { LoomNodeReadWalk.run(document) } }
        return table.indices.contains(n) ? table[n] : .everything
    }
}

struct LoomNodeReadWalk {
    private let nodes: [Node]
    private let exprs: [Expr]
    private var table: [LoomNodeReads]
    private var scanned: [LoomNodeReads]
    private var nameBits: [String: UInt64] = [:]

    static func run(_ document: Document) -> ([LoomNodeReads], [String: UInt64]) {
        let nodes = document.nodes, exprs = document.exprs
        var walk = LoomNodeReadWalk(nodes: nodes, exprs: exprs, table: .init(repeating: LoomNodeReads(), count: nodes.count), scanned: .init(repeating: LoomNodeReads(), count: exprs.count))
        _ = walk.reads(document.root)
        return (walk.table.map { $0.names & LoomNodeReads.known == 0 ? .everything : $0 }, walk.nameBits)
    }

    private mutating func name(_ name: String) -> UInt64 {
        if let known = nameBits[name] { return known }
        let bit: UInt64 = 1 << UInt64(min(nameBits.count, 61))
        nameBits[name] = bit
        return bit
    }

    private mutating func reads(_ id: Int32) -> LoomNodeReads {
        let n = Int(id)
        guard nodes.indices.contains(n) else { return .everything }
        var reads = table[n]
        if reads.names & LoomNodeReads.known != 0 { return reads }
        let props = nodes[n].props, kind = nodes[n].kind
        for k in props.indices {
            if case let .expr(x) = props[k].value { reads.formUnion(expression(x)) }
        }
        for child in nodes[n].children { reads.formUnion(self.reads(child)) }
        reads.names |= kind == .bind || kind == .forEach ? LoomNodeReads.known | LoomNodeReads.scopes : LoomNodeReads.known
        table[n] = reads
        return reads
    }

    private mutating func expression(_ x: Int32) -> LoomNodeReads {
        guard scanned.indices.contains(Int(x)) else { return .everything }
        var reads = scanned[Int(x)]
        if reads.names & LoomNodeReads.known != 0 { return reads }
        reads.names = LoomNodeReads.known
        scan(x, depth: 0, &reads)
        scanned[Int(x)] = reads
        return reads
    }

    private mutating func scan(_ x: Int32, depth: Int, _ reads: inout LoomNodeReads) {
        guard depth < LoomReadFlow.depthLimit, x >= 0, Int(x) < exprs.count else {
            reads.addEverything()
            return
        }
        let code = exprs[Int(x)].code
        var targets: [Int32] = []
        for n in code.indices {
            switch code[n] {
            case let .local(local):
                if n + 1 < code.count, case let .field(site) = code[n + 1], !targets.contains(Int32(n + 1)) {
                    reads.add(local, name: name(site.name))
                } else {
                    reads.add(local)
                }
            case let .store(local):
                reads.add(Int32(local))
            case let .each(_, body, _):
                scan(body, depth: depth + 1, &reads)
            case let .jump(target), let .jumpIfFalse(target), let .shortCircuit(_, target):
                if Int(target) <= n { reads.addEverything() }
                targets.append(target)
            default:
                break
            }
        }
    }
}
