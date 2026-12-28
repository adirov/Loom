import LoomCore

final class InlineBody {
    let params: [String], body: ExprAST, module: Int
    var expansionCounts: [Int: Int] = [:]

    init(params: [String], body: ExprAST, module: Int) {
        (self.params, self.body, self.module) = (params, body, module)
    }
}

struct ParamUses {
    var whole = 0
    var indexes: [Int: Int] = [:]
    var fields: [String: Int] = [:]

    var total: Int { whole + indexes.values.reduce(0, +) + fields.values.reduce(0, +) }
}

extension Codegen {
    static let inlineNodeLimit = 48
    static let inlineDepthLimit = 6
    static let inlineGrowthLimit = 2

    func inlineCandidate(_ body: ExprAST, module: Int) -> Bool {
        var nodes = 0
        return inlineShape(body, module: module, &nodes) && nodes <= Self.inlineNodeLimit
    }

    private func inlineShape(_ e: ExprAST, module: Int, _ nodes: inout Int) -> Bool {
        nodes += 1
        guard nodes <= Self.inlineNodeLimit else { return false }
        switch e {
        case let .call(name, _, _):
            let symbol = modules?.symbol(name, module: module) ?? name
            let user = userFunctions[symbol] != nil && file.functionTypes[symbol]?.isHigherOrder != true
            let builtin = !user && !name.utf8.contains(UInt8(ascii: ".")) && Builtin.named(name) != nil && EachOp.named(name) == nil && name != "cubicBezier" && name != "match"
            guard user || builtin else { return false }
        case .lambda, .awaitCall, .binding: return false
        default: break
        }
        return !e.hasPart { !inlineShape($0, module: module, &nodes) }
    }

    func paramUses(_ name: String, in e: ExprAST, _ uses: inout ParamUses) {
        work.add(1)
        switch e {
        case let .ident(n, _):
            if n == name { uses.whole += 1 }
        case .literal, .enumCase, .binding, .lambda, .awaitCall: break
        case let .index(.ident(n, _), .literal(.int(k))) where n == name:
            uses.indexes[k, default: 0] += 1
        case let .field(.ident(n, _), field, _) where n == name:
            uses.fields[field, default: 0] += 1
        default:
            _ = e.hasPart {
                paramUses(name, in: $0, &uses)
                return false
            }
        }
    }

    func resolved(_ e: ExprAST, _ scope: Scope, depth: Int = 0, members: Bool = false) -> (ExprAST, Scope) {
        work.add(1)
        guard depth < 16, !work.isSpent else { return (e, scope) }
        switch e {
        case let .ident(name, _):
            guard let (ast, s) = scope.lookupParam(name) else { return (e, scope) }
            return resolved(ast, s, depth: depth + 1, members: members)
        case let .call("slice", args, _) where members && args.count == 3:
            let (b, s) = resolved(args[0], scope, depth: depth + 1, members: true)
            guard case let .list(items) = b,
                  case let (.literal(.int(from)), _) = resolved(args[1], scope, depth: depth + 1, members: true),
                  case let (.literal(.int(to)), _) = resolved(args[2], scope, depth: depth + 1, members: true) else { return (e, scope) }
            let lower = min(max(0, from), items.count)
            let rows = items[lower..<min(max(lower, to), items.count)]
            work.add(rows.count)
            return (.list(Array(rows)), s)
        case let .call(name, args, _):
            guard Self.closure(named: name, in: scope) == nil, enumConstructor(name, args, scope) == nil,
                  let (body, s) = inlined(modules?.symbol(name, module: scope.module) ?? name, args, scope, depth: depth + 1) else { return (e, scope) }
            return resolved(body, s, depth: depth + 1, members: members)
        case let .field(base, name, _) where members:
            let (b, s) = resolved(base, scope, depth: depth + 1, members: true)
            guard case let .record(fields) = b else { return (e, scope) }
            work.add(fields.count)
            guard let v = fields.last(where: { $0.0 == name }) else { return (e, scope) }
            return resolved(v.1, s, depth: depth + 1, members: true)
        case let .index(base, .literal(.int(k))) where members:
            let (b, s) = resolved(base, scope, depth: depth + 1, members: true)
            guard case let .list(items) = b, k >= 0, k < items.count else { return (e, scope) }
            return resolved(items[k], s, depth: depth + 1, members: true)
        default: return (e, scope)
        }
    }

    static let unrollLimit = 256

    func presence(_ a: ExprAST, _ b: ExprAST, _ scope: Scope) -> Bool? {
        let subject: ExprAST
        if case .literal(.null) = b { subject = a } else if case .literal(.null) = a { subject = b } else { return nil }
        guard Codegen.projects(subject) else { return nil }
        let (value, _) = resolved(subject, scope, members: true)
        switch value {
        case .literal(.null): return false
        case .literal, .list, .record: return true
        case let .call(name, args, _) where (name == "l10n" || name == "tr") && args.count == 1:
            if case .literal(.string) = args[0] { return true }
            return nil
        default: return nil
        }
    }

    func unrolledItems(_ e: ExprAST, _ scope: Scope) -> ([ExprAST], Scope)? {
        let (r, s) = resolved(e, scope, members: true)
        guard case let .list(items) = r, items.count <= Self.unrollLimit else { return nil }
        return (items, s)
    }

    mutating func emitUnrolledQuantifier(_ op: EachOp, _ args: [ExprAST], _ scope: Scope, _ code: inout [Instr]) throws -> Bool {
        guard unrolling > 0, op == .any || op == .all, args.count == 2, case let .lambda(parameters, body, _) = args[1], parameters.count == 1,
              let (items, origin) = unrolledItems(args[0], scope) else { return false }
        let decided = op == .any
        var pending: [Scope] = []
        for item in items {
            let inner = Scope(parent: scope)
            inner.params[parameters[0]] = (item, origin)
            guard let value = try constant(body, inner) else {
                pending.append(inner)
                continue
            }
            if value.isTruthy == decided {
                code.append(.push(.bool(decided)))
                return true
            }
        }
        guard !pending.isEmpty else {
            code.append(.push(.bool(!decided)))
            return true
        }
        let op: BinaryOp = decided ? .or : .and
        for (position, inner) in pending.enumerated() {
            let test = code.count
            if position > 0 { code.append(.shortCircuit(op, 0)) }
            try emit(body, inner, &code)
            code.append(.unary(.not))
            code.append(.unary(.not))
            if position > 0 { Self.closeShortCircuit(op, at: test, &code) }
        }
        return true
    }

    mutating func unrolledView(_ view: ViewAST, _ scope: Scope) throws -> [Int32]? {
        switch view {
        case let .inlineFor(item, index, items, body, loc): return try unrolledViews(item, index, items, body, scope, loc)
        case let .conditional(condition, then, otherwise) where unrolling > 0:
            guard let value = try constant(condition, scope) else { return nil }
            return try views(value.isTruthy ? then : otherwise ?? [], scope)
        default: return nil
        }
    }

    mutating func unrolledViews(_ item: String, _ index: String?, _ items: ExprAST, _ body: [ViewAST], _ scope: Scope, _ loc: Location) throws -> [Int32] {
        guard let (elements, origin) = unrolledItems(items, scope) else {
            throw error("inline for repeats a list literal when compiling: write the list in place or pass it through component parameters and record fields, with at most \(Self.unrollLimit) items; use for to repeat a list that is known only at run time", loc)
        }
        let elementType = checksTypes ? typeOf(items, scope).element : nil
        var out: [Int32] = []
        for (position, element) in elements.enumerated() {
            try countExpansion("inline for", loc)
            let inner = Scope(parent: scope)
            inner.params[item] = (element, origin)
            if let elementType { inner.localTypes[item] = elementType }
            if let index { inner.bindConstant(index, .int(position)) }
            unrolling += 1
            defer { unrolling -= 1 }
            out += try views(body, inner)
        }
        return out
    }

    mutating func emitUnrolled(_ e: ExprAST, _ scope: Scope, _ code: inout [Instr]) throws -> Bool {
        switch e {
        case let .binary(op, a, b) where op == .eq || op == .ne:
            guard let present = presence(a, b, scope) else { return false }
            code.append(.push(.bool(present == (op == .ne))))
            return true
        case let .field(base, name, loc):
            if let (fields, _) = recordLiteral(base, scope) {
                guard !fields.contains(where: { $0.0 == name }) else { return false }
                if checksTypes, try checkMember(base, name, scope: scope, loc: loc) != nil { return false }
                code.append(.push(.null))
                return true
            }
            guard name == "count" || name == "isEmpty", let (items, _) = listLiteral(base, scope) else { return false }
            code.append(.push(name == "count" ? .int(items.count) : .bool(items.isEmpty)))
            return true
        default: return false
        }
    }

    mutating func foldedBranch(_ condition: ExprAST, _ then: [StmtAST], _ otherwise: [StmtAST], _ scope: Scope) throws -> [StmtAST]? {
        guard unrolling > 0, let value = try constant(condition, scope) else { return nil }
        return value.isTruthy ? then : otherwise
    }

    func trivial(_ e: ExprAST, _ scope: Scope, depth: Int = 0) -> Bool {
        guard depth < 16 else { return false }
        switch e {
        case .literal, .enumCase, .binding: return true
        case let .ident(name, _):
            guard let (ast, s) = scope.lookupParam(name) else { return true }
            return trivial(ast, s, depth: depth + 1)
        case let .field(b, _, _): return trivial(b, scope, depth: depth + 1)
        case let .index(b, .literal): return trivial(b, scope, depth: depth + 1)
        default: return false
        }
    }

    private static func addNodeCounts(_ a: Int, _ b: Int) -> Int {
        let (sum, overflow) = a.addingReportingOverflow(b)
        return overflow ? .max : sum
    }

    private func expansionCount(_ symbol: String, depth: Int) -> Int {
        guard let entry = inlineBodies[symbol] else { return 0 }
        if depth >= 16 { return 1 }
        if let count = entry.expansionCounts[depth] { return count }
        let count = nodeCount(entry.body, nil, depth: depth)
        entry.expansionCounts[depth] = count
        return count
    }

    func nodeCount(_ e: ExprAST, _ scope: Scope?, depth: Int = 0) -> Int {
        work.add(1)
        guard depth < 16, !work.isSpent else { return 1 }
        var total = 1
        switch e {
        case let .ident(name, _):
            if let scope, let (ast, s) = scope.lookupParam(name) { return nodeCount(ast, s, depth: depth + 1) }
        case .lambda, .awaitCall: return 1
        case let .call(name, _, _):
            let symbol = scope.flatMap { modules?.symbol(name, module: $0.module) } ?? name
            total = Self.addNodeCounts(1, expansionCount(symbol, depth: depth + 1))
        default: break
        }
        _ = e.hasPart {
            total = Self.addNodeCounts(total, nodeCount($0, scope, depth: depth))
            return false
        }
        return total
    }

    func inlined(_ symbol: String, _ args: [ExprAST], _ caller: Scope, depth: Int = 0) -> (ExprAST, Scope)? {
        inlinedBody(symbol, args, caller, depth: depth).map { ($0.0, $0.1) }
    }

    func inlinedBody(_ symbol: String, _ args: [ExprAST], _ caller: Scope, depth: Int = 0) -> (ExprAST, Scope, Bool)? {
        work.add(1)
        guard inlineEnabled, !work.isSpent, depth < 16, inlineDepth < Self.inlineDepthLimit, !inlining.contains(symbol),
              let f = inlineBodies[symbol], f.params.count == args.count else { return nil }
        let scope = Scope(parent: nil, module: f.module)
        scope.localCount = caller.localCount
        var folded = false
        for (p, a) in zip(f.params, args) {
            var uses = ParamUses()
            paramUses(p, in: f.body, &uses)
            if uses.total <= 1 || trivial(a, caller) {
                scope.params[p] = (a, caller)
                continue
            }
            guard uses.whole == 0 else { return nil }
            let (bound, s) = resolved(a, caller, depth: depth + 1)
            switch bound {
            case let .list(items):
                for (k, n) in uses.indexes {
                    guard k >= 0, k < items.count, n <= 1 || trivial(items[k], s) else { return nil }
                }
                guard uses.fields.isEmpty else { return nil }
            case let .record(fields):
                work.add(fields.count * uses.fields.count)
                for (name, n) in uses.fields {
                    guard let v = fields.last(where: { $0.0 == name }), n <= 1 || trivial(v.1, s) else { return nil }
                }
                guard uses.indexes.isEmpty else { return nil }
            default: return nil
            }
            scope.params[p] = (bound, s)
            folded = true
        }
        return (f.body, scope, folded)
    }

    func listLiteral(_ e: ExprAST, _ scope: Scope) -> ([ExprAST], Scope)? {
        guard inlineEnabled else { return nil }
        let (r, s) = resolved(e, scope, members: unrolling > 0)
        if case let .list(items) = r { return (items, s) }
        return nil
    }

    func recordLiteral(_ e: ExprAST, _ scope: Scope, depth: Int = 0) -> ([(String, ExprAST)], Scope)? {
        guard inlineEnabled else { return nil }
        let (r, s) = resolved(e, scope, depth: depth, members: unrolling > 0)
        guard case let .record(fields) = r else { return nil }
        work.add(fields.count)
        return (fields, s)
    }

    mutating func emitInlined(_ symbol: String, _ args: [ExprAST], _ scope: Scope, _ code: inout [Instr]) throws -> Bool {
        guard let (body, s) = inlinableBody(symbol, args, scope) else { return false }
        inlining.insert(symbol)
        inlineDepth += 1
        defer {
            inlining.remove(symbol)
            inlineDepth -= 1
        }
        try emit(body, s, &code)
        return true
    }

    private mutating func inlinableBody(_ symbol: String, _ args: [ExprAST], _ scope: Scope) -> (ExprAST, Scope)? {
        guard let (body, s, folded) = inlinedBody(symbol, args, scope) else { return nil }
        if !folded {
            let bodyNodes = nodeCount(body, s)
            guard bodyNodes != .max else { return nil }
            var callNodes = 1 + Self.inlineGrowthLimit
            for argument in args { callNodes = Self.addNodeCounts(callNodes, nodeCount(argument, scope)) }
            if bodyNodes > callNodes { return nil }
        }
        return (body, s)
    }
}
