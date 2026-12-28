enum Operand: Hashable {
    case constant(Value)
    case slot(Int)
    case slotField(Int, LoomFieldSite)
    case local(Int)
    case localField(Int, LoomFieldSite)

    init?(_ i: Instr) {
        switch i {
        case let .push(v): self = .constant(v)
        case let .slot(s): self = .slot(Int(s))
        case let .local(l): self = .local(Int(l))
        default: return nil
        }
    }
}

enum FastPath: Hashable {
    case none
    case operand(Operand)
    indirect case binary(Operand, Operand, BinaryOp)
}

public struct SlotField: Hashable {
    public let slot: Int
    public let name: String
}

final class ExprFieldDeps: Hashable {
    let whole: SlotSet
    let fields: [SlotField]

    init(whole: SlotSet, fields: [SlotField]) {
        self.whole = whole
        self.fields = fields
    }

    static func == (a: ExprFieldDeps, b: ExprFieldDeps) -> Bool { a === b || (a.whole == b.whole && a.fields == b.fields) }
    func hash(into h: inout Hasher) {
        h.combine(whole)
        h.combine(fields)
    }
}

public struct Expr: Hashable {
    var fast: FastPath = .none
    public var usesLocals: Bool
    public private(set) var calls = false
    private(set) var refinable = false
    public var code: [Instr]
    private var depSet: SlotSet
    private var fieldInfo: ExprFieldDeps?

    public var deps: SlotSet {
        @inline(__always) get { depSet }
        set {
            let whole = wholeDeps, fields = fieldDeps
            depSet = newValue
            setFieldInfo(whole: whole, fields: fields)
        }
    }

    public var wholeDeps: SlotSet {
        @inline(__always) get { fieldInfo?.whole ?? depSet }
        set { setFieldInfo(whole: newValue, fields: fieldDeps) }
    }

    public var fieldDeps: [SlotField] {
        @inline(__always) get { fieldInfo?.fields ?? [] }
        set { setFieldInfo(whole: wholeDeps, fields: newValue) }
    }

    private mutating func setFieldInfo(whole: SlotSet, fields: [SlotField]) {
        fieldInfo = whole == depSet && fields.isEmpty ? nil : ExprFieldDeps(whole: whole, fields: fields)
    }

    struct Selector: Hashable {
        let slot: Int
        let key: Operand
        let membership: Bool
    }

    private static func selectorFromPrefix(_ code: [Instr], end: Int) -> Selector? {
        guard end == 3 || end == 4 else { return nil }
        let membership = code[end - 1] == .call(.contains, 2)
        if !membership {
            guard case let .binary(op) = code[end - 1], op == .eq || op == .ne else { return nil }
        }
        let slot: Int32, start: Int
        if case let .slot(s) = code[0] { slot = s; start = 1 }
        else if !membership, case let .slot(s) = code[end - 2] { slot = s; start = 0 }
        else { return nil }
        let key: Operand
        switch code[start] {
        case let .local(l) where end == 3: key = .local(Int(l))
        case let .localField(l, site) where end == 3: key = .localField(Int(l), site)
        case let .local(l):
            guard case let .field(site) = code[start + 1] else { return nil }
            key = .localField(Int(l), site)
        default: return nil
        }
        return Selector(slot: Int(slot), key: key, membership: membership)
    }

    var selector: Selector? {
        if case let .binary(a, b, op) = fast, op == .eq || op == .ne {
            switch (a, b) {
            case let (.slot(s), k), let (k, .slot(s)):
                switch k {
                case .local, .localField: return Selector(slot: s, key: k, membership: false)
                default: return nil
                }
            default: return nil
            }
        }
        let end = code.last == .unary(.not) ? code.count - 1 : code.count
        if let direct = Self.selectorFromPrefix(code, end: end) { return direct }
        guard !calls, code.count >= 6 else { return nil }
        let condEnd: Int
        if case .jumpIfFalse = code[3] {
            condEnd = 3
        } else if code.count >= 7, case .jumpIfFalse = code[4] {
            condEnd = 4
        } else {
            return nil
        }
        guard let sel = Self.selectorFromPrefix(code, end: condEnd), depSet.isOnly(sel.slot) else { return nil }
        for i in (condEnd + 1)..<code.count {
            if case let .slot(other) = code[i], Int(other) == sel.slot { return nil }
        }
        return sel
    }

    struct Facts {
        fileprivate private(set) var usesLocals = false, iterates = false, applies = false
        fileprivate private(set) var deps = SlotSet(), whole = SlotSet()
        fileprivate private(set) var fields: [SlotField] = []
        fileprivate private(set) var callers: [(index: Int, end: Int, lowest: Int)] = []
        fileprivate private(set) var edges: [(index: Int32, base: UInt8?)] = []
        fileprivate private(set) var callsLater = false
        private var openSlot: Int?
        private var lowestLocal = Int.max
        private var expression = 0

        mutating func add(_ instruction: Instr) {
            if case let .field(site) = instruction { return add(field: site.name) }
            finishSlot()
            switch instruction {
            case let .slot(slot): add(slot: slot)
            case let .local(local): add(local: local)
            case let .apply(f, _): add(apply: f)
            case let .each(_, f, base): add(each: f, base)
            default: break
            }
        }

        @inline(__always)
        mutating func finishSlot() {
            guard let slot = openSlot else { return }
            whole.insert(slot)
            openSlot = nil
        }

        mutating func add(slot: Int32) {
            deps.insert(Int(slot))
            openSlot = Int(slot)
        }

        @inline(__always)
        mutating func add(field name: String) {
            if let slot = openSlot { add(slot: slot, field: name) }
        }

        @inline(never)
        private mutating func add(slot: Int, field name: String) {
            let field = SlotField(slot: slot, name: name)
            if !fields.contains(field) { fields.append(field) }
            openSlot = nil
        }

        mutating func add(local: Int32) {
            usesLocals = true
            lowestLocal = Swift.min(lowestLocal, Int(local))
        }

        mutating func add(apply f: Int32) {
            applies = true
            add(call: f, nil)
        }

        mutating func add(each f: Int32, _ base: UInt8) {
            iterates = true
            add(call: f, base)
        }

        private mutating func add(call f: Int32, _ base: UInt8?) {
            edges.append((f, base))
            if Int(f) > expression { callsLater = true }
        }

        fileprivate mutating func finish(calls: Bool) {
            if calls { callers.append((expression, edges.count, lowestLocal)) }
            expression += 1
            if !deps.isEmpty {
                deps = SlotSet()
                whole = SlotSet()
            }
            if !fields.isEmpty { fields = [] }
            usesLocals = false
            iterates = false
            applies = false
            lowestLocal = Int.max
            openSlot = nil
        }
    }

    @inline(__always)
    private static func scanCalls(_ code: [Instr], _ visit: (Int32, UInt8?) -> Void) -> Int {
        var lowest = Int.max
        for instruction in code {
            switch instruction {
            case let .local(local): lowest = Swift.min(lowest, Int(local))
            case let .apply(f, _): visit(f, nil)
            case let .each(_, f, base): visit(f, base)
            default: break
            }
        }
        return lowest
    }

    func callees() -> [(index: Int, base: Int?)] {
        var out: [(Int, Int?)] = []
        _ = Expr.scanCalls(code) { index, base in out.append((Int(index), base.map(Int.init))) }
        return out
    }

    public var lowestLocal: Int { Expr.scanCalls(code) { _, _ in } }

    public static func link(_ exprs: inout [Expr]) {
        guard exprs.contains(where: \.calls) else { return }
        var facts = Facts()
        for expr in exprs {
            if expr.calls { for instruction in expr.code { facts.add(instruction) } }
            facts.finish(calls: expr.calls)
        }
        link(&exprs, facts)
    }

    func start(before local: Int) -> Expr? {
        guard let join = code.last else { return nil }
        var made: [Int] = [], same = 0
        for (index, instruction) in code.dropLast().enumerated() {
            switch instruction {
            case .push, .slot, .field, .binary, .concat, .call(.str, _): if same == index { same += 1 }
            case let .local(read): if same == index, read < local { same += 1 }
            default: break
            }
            guard made.count >= instruction.popCount else { return nil }
            made.removeLast(instruction.popCount)
            made.append(index)
        }
        guard made.count == join.popCount, let last = made.dropLast().lastIndex(where: { $0 < same }) else { return nil }
        let start = Array(code[...made[last]])
        switch join {
        case .binary(.add): return Expr(code: start)
        case .concat: return Expr(code: start + [.concat(UInt16(last + 1))])
        default: return nil
        }
    }

    static func link(_ exprs: inout [Expr], _ facts: Facts) {
        let callers = facts.callers, edges = facts.edges
        guard !callers.isEmpty else { return }
        var captured: [Int: Int] = [:]
        var visits: [Int] = [], changes: [Int] = []
        if facts.callsLater {
            visits = [Int](repeating: 0, count: callers.count)
            changes = [Int](repeating: 0, count: exprs.count)
        }
        var time = 0
        for pass in 0...VM.callDepthLimit {
            var changed = false
            var start = 0
            for caller in callers.indices {
                let (i, end, direct) = callers[caller]
                let calls = start..<end
                start = end
                if pass > 0, !calls.contains(where: { exprs.indices.contains(Int(edges[$0].index)) && changes[Int(edges[$0].index)] > visits[caller] }) { continue }
                time += 1
                if facts.callsLater { visits[caller] = time }
                var deps = exprs[i].depSet
                var whole = exprs[i].wholeDeps
                var fields = exprs[i].fieldDeps
                let previous = pass == 0 ? direct : captured[i] ?? direct
                var lowest = previous
                var refinable = exprs[i].refinable
                for call in calls {
                    let (index, base) = edges[call], f = Int(index)
                    guard exprs.indices.contains(f) else { continue }
                    deps.formUnion(exprs[f].depSet)
                    if let info = exprs[f].fieldInfo {
                        whole.formUnion(info.whole)
                        for field in info.fields where !fields.contains(field) { fields.append(field) }
                    } else {
                        whole.formUnion(exprs[f].depSet)
                    }
                    if let base {
                        let local = captured[f] ?? exprs[f].lowestLocal
                        if local < Int(base) { lowest = Swift.min(lowest, local) }
                    }
                    if exprs[f].refinable { refinable = true }
                }
                let widened = exprs[i].widen(deps, whole, fields, refinable)
                if lowest != previous { captured[i] = lowest }
                if widened || lowest != previous {
                    if facts.callsLater { changes[i] = time }
                    changed = true
                }
                if lowest != Int.max && !exprs[i].usesLocals { exprs[i].usesLocals = true }
            }
            if !changed || !facts.callsLater { break }
        }
    }

    private mutating func widen(_ deps: SlotSet, _ whole: SlotSet, _ fields: [SlotField], _ refinable: Bool) -> Bool {
        guard deps != depSet || refinable != self.refinable || fields.count != (fieldInfo?.fields.count ?? 0) || whole != wholeDeps else { return false }
        depSet = deps
        setFieldInfo(whole: whole, fields: fields)
        self.refinable = refinable
        return true
    }

    static func operand(_ code: [Instr], _ i: inout Int, _ end: Int) -> Operand? {
        guard i < end else { return nil }
        if case let .local(l) = code[i], i + 1 < end, case let .field(f) = code[i + 1] {
            i += 2
            return .localField(Int(l), f)
        }
        if case let .slot(s) = code[i], i + 1 < end, case let .field(f) = code[i + 1] {
            i += 2
            return .slotField(Int(s), f)
        }
        guard let o = Operand(code[i]) else { return nil }
        i += 1
        return o
    }

    static func fastPath(_ code: [Instr]) -> FastPath {
        guard code.count <= 5 else { return .none }
        var i = 0
        if let o = operand(code, &i, code.count), i == code.count { return .operand(o) }
        guard case let .binary(op)? = code.last else { return .none }
        let end = code.count - 1
        i = 0
        guard let a = operand(code, &i, end), let b = operand(code, &i, end), i == end else { return .none }
        return .binary(a, b, op)
    }
}

extension Expr {
    public init(code: [Instr]) {
        var facts = Facts()
        for instruction in code { facts.add(instruction) }
        self = Expr.make(code, &facts)
    }

    static func make(_ code: [Instr], _ facts: inout Facts) -> Expr {
        facts.finishSlot()
        let calls = facts.applies || facts.iterates
        let fieldInfo = facts.fields.isEmpty && facts.whole == facts.deps ? nil : ExprFieldDeps(whole: facts.whole, fields: facts.fields)
        let deps = facts.deps, usesLocals = facts.usesLocals
        let refinable = facts.applies && !facts.whole.isEmpty
        facts.finish(calls: calls)
        return Expr(fast: fastPath(code), usesLocals: usesLocals, calls: calls, refinable: refinable, code: code, depSet: deps, fieldInfo: fieldInfo)
    }
}
