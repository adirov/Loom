struct LoomReads: Hashable {
    var whole = false
    var fields: [String] = []

    static let fieldLimit = 48
    static let everything = LoomReads(whole: true)

    @discardableResult
    mutating func add(field name: String) -> Bool {
        guard !whole, !fields.contains(name) else { return false }
        guard fields.count < LoomReads.fieldLimit else {
            whole = true
            fields = []
            return true
        }
        fields.append(name)
        return true
    }

    @discardableResult
    mutating func formUnion(_ other: LoomReads) -> Bool {
        if whole { return false }
        if other.whole {
            whole = true
            fields = []
            return true
        }
        var changed = false
        for name in other.fields where add(field: name) { changed = true }
        return changed
    }

    @inline(__always)
    func touches(_ keys: [String]) -> Bool {
        if whole { return true }
        for key in keys where fields.contains(key) { return true }
        return false
    }
}

struct LoomPushUse {
    var reads = LoomReads()
    var calls: [(callee: Int32, position: Int, argc: Int)] = []
}

enum LoomReadFlow {
    static let depthLimit = 8

    static func uses(_ code: [Instr]) -> [LoomPushUse]? {
        let count = code.count
        var uses = [LoomPushUse](repeating: LoomPushUse(), count: count)
        var pending: [Int: [Int]] = [:]
        var stack: [Int] = []
        var live = true

        func escape(_ tag: Int) {
            if tag >= 0 { uses[tag].reads = .everything }
        }
        func pop() -> Int { stack.popLast() ?? -1 }
        func merged(_ a: [Int], _ b: [Int]) -> [Int] {
            guard a.count == b.count else {
                for t in a { escape(t) }
                for t in b { escape(t) }
                return [Int](repeating: -1, count: Swift.max(a.count, b.count))
            }
            var out = a
            for k in out.indices where out[k] != b[k] {
                escape(out[k])
                escape(b[k])
                out[k] = -1
            }
            return out
        }
        func send(_ target: Int32, _ state: [Int]) {
            let t = Int(target)
            if let existing = pending[t] { pending[t] = merged(existing, state) } else { pending[t] = state }
        }

        var pc = 0
        while pc < count {
            if let incoming = pending.removeValue(forKey: pc) {
                stack = live ? merged(stack, incoming) : incoming
            } else if !live {
                stack.removeAll()
            }
            live = true
            switch code[pc] {
            case .push:
                stack.append(-1)
            case .slot, .local:
                stack.append(pc)
            case let .field(site):
                let t = pop()
                if t >= 0 { uses[t].reads.add(field: site.name) }
                stack.append(-1)
            case .index, .binary:
                escape(pop())
                escape(pop())
                stack.append(-1)
            case .unary:
                escape(pop())
                stack.append(-1)
            case let .jump(target):
                guard Int(target) > pc else { return nil }
                send(target, stack)
                live = false
            case let .jumpIfFalse(target):
                guard Int(target) > pc else { return nil }
                escape(pop())
                send(target, stack)
            case let .shortCircuit(_, target):
                guard Int(target) > pc else { return nil }
                escape(pop())
                send(target, stack + [-1])
            case let .call(_, argc), let .host(_, argc):
                for _ in 0..<Int(argc) { escape(pop()) }
                stack.append(-1)
            case let .concat(n):
                for _ in 0..<Int(n) { escape(pop()) }
                stack.append(-1)
            case let .makeList(n):
                for _ in 0..<Int(n) { escape(pop()) }
                stack.append(-1)
            case let .makeRecord(literal):
                for _ in 0..<literal.keys.count { escape(pop()) }
                stack.append(-1)
            case let .apply(callee, argc):
                var position = Int(argc) - 1
                while position >= 0 {
                    let t = pop()
                    if t >= 0 { uses[t].calls.append((callee, position, Int(argc))) }
                    position -= 1
                }
                stack.append(-1)
            case let .each(op, _, _):
                escape(pop())
                if op == .reduce { escape(pop()) }
                stack.append(-1)
            case .frame:
                break
            case .store:
                escape(pop())
            }
            pc += 1
        }
        if let incoming = pending.removeValue(forKey: count) { for t in incoming { escape(t) } }
        for (_, state) in pending { for t in state { escape(t) } }
        for t in stack { escape(t) }
        return uses
    }
}

final class LoomArgumentReads {
    private let exprs: [Expr]
    private var arity: [Int32: Int] = [:]
    private var direct: [Int32: [LoomReads]] = [:]
    private var delegations: [Int32: [(param: Int, callee: Int32, position: Int, argc: Int)]] = [:]
    private var resolved: [Int32: [LoomReads]] = [:]

    init(_ exprs: [Expr]) {
        self.exprs = exprs
    }

    func reads(_ callee: Int32, argc: Int, position: Int) -> LoomReads {
        guard position >= 0, position < argc else { return .everything }
        guard let table = table(callee, argc: argc), position < table.count else { return .everything }
        return table[position]
    }

    private func table(_ callee: Int32, argc: Int) -> [LoomReads]? {
        if let done = resolved[callee] { return done.count == argc ? done : nil }
        var order: [Int32] = []
        var queue: [(Int32, Int)] = [(callee, argc)]
        var failed = false
        while let (f, n) = queue.popLast() {
            if let known = arity[f] {
                if known != n { failed = true }
                continue
            }
            if resolved[f] != nil { continue }
            guard f >= 0, Int(f) < exprs.count, order.count < 512 else {
                failed = true
                break
            }
            arity[f] = n
            order.append(f)
            let (reads, delegated) = analyse(f, argc: n)
            direct[f] = reads
            delegations[f] = delegated
            for d in delegated {
                if let done = resolved[d.callee] {
                    if done.count <= d.position { failed = true }
                } else {
                    queue.append((d.callee, d.argc))
                }
            }
        }
        guard !failed else {
            for f in order { resolved[f] = [LoomReads](repeating: .everything, count: arity[f] ?? 0) }
            return resolved[callee]
        }
        var current: [Int32: [LoomReads]] = [:]
        for f in order { current[f] = direct[f] }
        var rounds = 0
        var changed = true
        while changed {
            changed = false
            rounds += 1
            if rounds > VM.callDepthLimit + 2 {
                for f in order { current[f] = [LoomReads](repeating: .everything, count: arity[f] ?? 0) }
                break
            }
            for f in order {
                guard var row = current[f] else { continue }
                for d in delegations[f] ?? [] where d.param < row.count {
                    let other = current[d.callee] ?? resolved[d.callee]
                    let inherited = other.flatMap { d.position < $0.count ? $0[d.position] : nil } ?? .everything
                    if row[d.param].formUnion(inherited) { changed = true }
                }
                current[f] = row
            }
        }
        for f in order {
            resolved[f] = current[f]
            direct[f] = nil
            delegations[f] = nil
        }
        return resolved[callee].flatMap { $0.count == argc ? $0 : nil }
    }

    static func visitKey(_ index: Int32, _ limit: Int) -> Int64 {
        Int64(index) << 32 | Int64(Swift.min(limit, Int(Int32.max)))
    }

    private func resolvedReads(_ base: LoomReads, calls: [(callee: Int32, position: Int, argc: Int)]) -> LoomReads {
        var read = base
        for call in calls where !read.whole {
            read.formUnion(reads(call.callee, argc: call.argc, position: call.position))
        }
        return read
    }

    private func visitLocals(_ index: Int32, limit: Int, onInvalid: (Int?) -> Bool, visit: (Int, LoomReads, [(callee: Int32, position: Int, argc: Int)]) -> Void) -> Bool {
        var seen = Set<Int64>()
        func walk(_ index: Int32, limit: Int, depth: Int) -> Bool {
            guard depth < LoomReadFlow.depthLimit, index >= 0, Int(index) < exprs.count else { return onInvalid(nil) }
            guard seen.insert(LoomArgumentReads.visitKey(index, limit)).inserted else { return true }
            let code = exprs[Int(index)].code
            guard let uses = LoomReadFlow.uses(code) else { return onInvalid(limit) }
            for (pc, instruction) in code.enumerated() {
                switch instruction {
                case let .local(l) where Int(l) < limit: visit(Int(l), uses[pc].reads, uses[pc].calls)
                case let .store(l) where Int(l) < limit: visit(Int(l), .everything, [])
                case let .each(_, body, base):
                    if !walk(body, limit: Swift.min(limit, Int(base)), depth: depth + 1) { return false }
                default: break
                }
            }
            return true
        }
        return walk(index, limit: limit, depth: 0)
    }

    private func analyse(_ f: Int32, argc: Int) -> ([LoomReads], [(param: Int, callee: Int32, position: Int, argc: Int)]) {
        var reads = [LoomReads](repeating: LoomReads(), count: argc)
        var delegated: [(param: Int, callee: Int32, position: Int, argc: Int)] = []
        _ = visitLocals(f, limit: argc, onInvalid: { limit in
            for k in 0..<(limit.map { Swift.min($0, argc) } ?? argc) { reads[k] = .everything }
            return true
        }) { local, read, calls in
            reads[local].formUnion(read)
            for call in calls { delegated.append((local, call.callee, call.position, call.argc)) }
        }
        return (reads, delegated)
    }

    func localReads(_ index: Int32) -> [(local: Int, reads: LoomReads)]? {
        var out: [(local: Int, reads: LoomReads)] = []
        let ok = visitLocals(index, limit: Int.max, onInvalid: { _ in false }) { local, read, calls in
            let resolved = resolvedReads(read, calls: calls)
            if let k = out.firstIndex(where: { $0.local == local }) { out[k].reads.formUnion(resolved) } else { out.append((local, resolved)) }
        }
        return ok ? out : nil
    }

    private var slotDepsMemo: [Int32: ExprFieldDeps] = [:]
    private var slotDepsVisiting = Set<Int32>()

    func slotDeps(_ index: Int32) -> ExprFieldDeps {
        guard index >= 0, Int(index) < exprs.count else { return ExprFieldDeps(whole: SlotSet(), fields: []) }
        let ex = exprs[Int(index)]
        if let known = slotDepsMemo[index] { return known }
        let fallback = ExprFieldDeps(whole: ex.wholeDeps, fields: ex.fieldDeps)
        guard ex.refinable, slotDepsVisiting.count < LoomReadFlow.depthLimit * 4, slotDepsVisiting.insert(index).inserted,
              let uses = LoomReadFlow.uses(ex.code) else { return fallback }
        defer { slotDepsVisiting.remove(index) }
        var whole = SlotSet()
        var fields: [SlotField] = []
        func add(_ slot: Int, _ name: String) {
            let field = SlotField(slot: slot, name: name)
            if !fields.contains(field) { fields.append(field) }
        }
        for (pc, instruction) in ex.code.enumerated() {
            switch instruction {
            case let .slot(s):
                let read = resolvedReads(uses[pc].reads, calls: uses[pc].calls)
                if read.whole {
                    whole.insert(Int(s))
                } else {
                    for name in read.fields { add(Int(s), name) }
                }
            case let .apply(f, _), let .each(_, f, _):
                guard f >= 0, Int(f) < exprs.count else { continue }
                let inner = slotDeps(f)
                whole.formUnion(inner.whole)
                for field in inner.fields { add(field.slot, field.name) }
            default:
                break
            }
        }
        let result = ExprFieldDeps(whole: whole, fields: fields)
        slotDepsMemo[index] = result
        return result
    }
}
