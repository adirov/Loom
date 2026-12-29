struct LocalReads: Equatable {
    static let all = LocalReads(whole: true)
    var whole = false
    var fields: [String: LocalReads] = [:]

    mutating func add(_ path: ArraySlice<String>, _ other: LocalReads) {
        guard !whole else { return }
        if let name = path.first { fields[name, default: LocalReads()].add(path.dropFirst(), other) }
        else if other.whole { self = other }
        else { for (name, reads) in other.fields { fields[name, default: LocalReads()].add([], reads) } }
    }
}

struct LocalPick {
    private let shape: LoomShape?
    private let fields: [LocalPick]

    init(_ reads: LocalReads) {
        let names = reads.fields.keys.sorted()
        shape = reads.whole ? nil : LoomShape.of(names)
        fields = shape?.keys.map { LocalPick(reads.fields[$0] ?? .all) } ?? []
    }

    func changes(_ value: Value) -> Bool {
        if case .record = value { return shape != nil }
        return false
    }

    func narrowed(_ value: Value) -> Value {
        guard let shape, case let .record(record) = value else { return value }
        var values: [Value] = []
        values.reserveCapacity(fields.count)
        for (name, field) in zip(shape.keys, fields) { values.append(record[name].map(field.narrowed) ?? .null) }
        return .record(LoomRecord(shape: shape, values: values))
    }
}

final class LocalReadSummaries {
    private struct Origin: Hashable {
        let local: Int
        var path: [String] = []
    }

    private let exprs: [Expr]
    private var known: [Int: [Int: LocalReads]?] = [:]
    private var depth = 0
    private var picks: [Int: [LocalPick?]?] = [:]

    init(_ exprs: [Expr]) { self.exprs = exprs }

    func picked<L: RandomAccessCollection>(_ index: Int, from locals: L) -> [Value] where L.Element == Value {
        guard !locals.isEmpty, let picks = picks(index) else { return Array(locals) }
        func pick(_ i: L.Index) -> LocalPick? {
            let local = locals.distance(from: locals.startIndex, to: i)
            return local < picks.count ? picks[local] : nil
        }
        let changed = locals.indices.contains { local in
            if let pick = pick(local) { return pick.changes(locals[local]) }
            switch locals[local] {
            case .null, .bool, .int, .double: return false
            default: return true
            }
        }
        guard changed else { return Array(locals) }
        return locals.indices.map { pick($0)?.narrowed(locals[$0]) ?? .null }
    }

    private func picks(_ index: Int) -> [LocalPick?]? {
        if let found = picks[index] { return found }
        let found = reads(index).map { reads in (0..<(reads.keys.max().map { $0 + 1 } ?? 0)).map { reads[$0].map(LocalPick.init) } }
        picks.updateValue(found, forKey: index)
        return found
    }

    func reads(_ index: Int) -> [Int: LocalReads]? {
        if let found = known[index] { return found }
        guard exprs.indices.contains(index), depth < 64 else { return nil }
        known.updateValue(nil, forKey: index)
        depth += 1
        defer { depth -= 1 }
        let found = scan(exprs[index].code)
        known.updateValue(found, forKey: index)
        return found
    }

    private func scan(_ code: [Instr]) -> [Int: LocalReads]? {
        var out: [Int: LocalReads] = [:]
        var stack: [Set<Origin>]? = []
        var joins: [Int: [Set<Origin>]] = [:]
        func read(_ cell: Set<Origin>, _ reads: LocalReads = .all) {
            for origin in cell { out[origin.local, default: LocalReads()].add(origin.path[...], reads) }
        }
        func merged(_ a: [Set<Origin>]?, _ b: [Set<Origin>]) -> [Set<Origin>]? {
            guard let a else { return b }
            return a.count == b.count ? zip(a, b).map { $0.union($1) } : nil
        }
        func jump(_ cells: [Set<Origin>], from pc: Int, to target: Int32) -> Bool {
            guard Int(target) > pc, Int(target) <= code.count, let joined = merged(joins[Int(target)], cells) else { return false }
            joins[Int(target)] = joined
            return true
        }
        for (pc, instruction) in code.enumerated() {
            if let other = joins.removeValue(forKey: pc) {
                guard let joined = merged(stack, other) else { return nil }
                stack = joined
            }
            guard var cells = stack else { continue }
            guard cells.count >= instruction.popCount else { return nil }
            let popped = Array(cells.suffix(instruction.popCount))
            cells.removeLast(instruction.popCount)
            stack = nil
            switch instruction {
            case let .local(local): cells.append([Origin(local: Int(local))])
            case let .field(site): cells.append(Set(popped[0].map { Origin(local: $0.local, path: $0.path + [site.name]) }))
            case .push, .slot: cells.append([])
            case .unary, .binary, .index, .concat, .call, .host, .makeList, .makeRecord:
                popped.forEach { read($0) }
                cells.append([])
            case let .apply(f, _):
                let callee = reads(Int(f))
                for (argument, cell) in popped.enumerated() {
                    if let wanted = callee.map({ $0[argument] }) ?? .all { read(cell, wanted) }
                }
                cells.append([])
            case let .each(_, f, base):
                popped.forEach { read($0) }
                let body = reads(Int(f))
                for local in 0..<Int(base) {
                    if let wanted = body.map({ $0[local] }) ?? .all { read([Origin(local: local)], wanted) }
                }
                cells.append([])
            case .store: read(popped[0])
            case .frame:
                cells.forEach { read($0) }
                cells = []
            case let .jump(target):
                guard jump(cells, from: pc, to: target) else { return nil }
                continue
            case let .jumpIfFalse(target):
                read(popped[0])
                guard jump(cells, from: pc, to: target) else { return nil }
            case let .shortCircuit(_, target):
                read(popped[0])
                guard jump(cells + [[]], from: pc, to: target) else { return nil }
            }
            stack = cells
        }
        if let other = joins[code.count] {
            guard let joined = merged(stack, other) else { return nil }
            stack = joined
        }
        stack?.forEach { read($0) }
        return out
    }
}
