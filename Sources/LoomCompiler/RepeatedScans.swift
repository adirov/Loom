import LoomCore

struct RepeatedScans {
    private struct Seen {
        var levels: UInt64 = 0
        var list: Int?
        var searched: Set<Int> = []
        var repeats: [(search: String, call: Location, isShared: Bool)] = []

        static func + (a: Seen, b: Seen) -> Seen {
            let hasRoom = a.searched.count + b.searched.count <= RepeatedScans.limit && a.repeats.count + b.repeats.count <= RepeatedScans.limit
            return Seen(levels: a.levels | b.levels, searched: hasRoom ? a.searched.union(b.searched) : a.searched,
                        repeats: hasRoom ? a.repeats + b.repeats : a.repeats)
        }
    }

    private typealias Pass = (list: Int, level: UInt64, items: ExprAST, kind: String, loc: Location, inner: Set<String>)

    private static let unknown: UInt64 = 1 << 63
    private static let limit = 32
    private static let depthLimit = 64
    private static let textLimit = 200
    private static let advice = "Work it out once before that, or build a dictionary there with groupBy and look each item up in it (the troubleshooting topic, Search a list once)"
    private static let views: Set<String> = ["VStack", "HStack", "ZStack", "Group", "ScrollView", "Scroll", "List", "LazyVStack", "LazyGrid", "LazyVGrid", "HList", "LazyHStack"]
    private static let changing: Set<String> = ["random", "uuid", "relativeDate"]
    private static let searches: Set<String> = ["filter", "any", "count", "len", "first", "find"]

    private let file: FileAST
    private let work: CompileWork
    private let states: Set<String>
    private let functions: [String: PureFunction]
    private var summaries: [String: Seen] = [:]
    private var running: [String] = []
    private var scope: [String: Seen] = [:]
    private var pass: Pass?
    private var level: UInt64 = 1
    private var depth = 0
    private var lists: [String: Int] = [:]
    private var lastList = 0
    private(set) var warnings: [CompileError] = []
    private var lambdas: Set<String> = []
    private var shared: [Int: (search: String, call: Int, pass: Int, inner: Set<String>)] = [:]

    init(file: FileAST, work: CompileWork, repair: SourceRepair? = nil) {
        self.file = file
        self.work = work
        states = Set(file.state.map { $0.0 }).subtracting(file.constantNames)
        functions = Dictionary(file.functions.map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })
        for function in file.functions { _ = summary(of: function) }
        for component in file.components.values.sorted(by: { $0.loc.offset < $1.loc.offset }) {
            scope = [:]
            for (name, _) in component.params { scope[name] = Seen() }
            show(component.body)
        }
        scope = [:]
        show(file.roots)
        if work.isSpent { warnings = [] }
        for (index, place) in shared.sorted(by: { $0.key < $1.key }) where warnings.indices.contains(index) {
            let calls = shared.values.filter { $0.search == place.search }.map { (offset: $0.call, pass: $0.pass, inner: $0.inner) }.sorted { $0.offset < $1.offset }
            warnings[index].fix = repair?.hoist(place.search, at: place.call, outOf: place.pass, among: calls)
        }
        warnings.sort { ($0.line, $0.column) < ($1.line, $1.column) }
    }

    private mutating func list(at path: String? = nil) -> Int {
        if let known = path.flatMap({ lists[$0] }) { return known }
        lastList += 1
        if let path { lists[path] = lastList }
        return lastList
    }

    private mutating func enter() -> Bool {
        depth += 1
        work.add(depth > Self.depthLimit ? CompileWork.limit + 1 : 1)
        return !work.isSpent
    }

    private mutating func inside(_ list: Int?, _ items: ExprAST, _ kind: String, _ loc: Location, binding names: [String], _ body: (inout Self) -> Void) {
        let outer = (scope, pass, lambdas)
        level <<= 1
        if kind != "loop" { lambdas.formUnion(names) }
        pass = list.flatMap { $0 < 0 ? nil : Pass(list: $0, level: level, items: items, kind: kind, loc: loc, inner: lambdas.union(names)) }
        for name in names { scope[name] = Seen(levels: level, list: self.list()) }
        body(&self)
        level >>= 1
        (scope, pass, lambdas) = outer
    }

    private mutating func summary(of function: PureFunction) -> Seen {
        if let known = summaries[function.name] { return known }
        guard !running.contains(function.name) else { return Seen(levels: Self.unknown) }
        let outer = (scope, pass, level)
        running.append(function.name)
        (scope, pass, level) = ([:], nil, 1)
        for (index, name) in function.params.enumerated() { scope[name] = Seen(list: -1 - index) }
        var all = Seen()
        for binding in file.funcBindings[function.name] ?? [] {
            let value = value(binding.value)
            all = all + value
            scope[binding.name] = value
        }
        let result = value(function.body)
        all = Seen(levels: all.levels | result.levels, list: result.list, searched: (all + result).searched)
        (scope, pass, level) = outer
        running.removeLast()
        summaries[function.name] = all
        return all
    }

    private mutating func show(_ views: [ViewAST]) {
        let outer = (scope, pass)
        defer { (depth, scope, pass) = (depth - 1, outer.0, outer.1) }
        guard enter() else { return }
        for view in views {
            switch view {
            case let .local(name, value, _, _):
                scope[name] = report(value)
                pass?.inner.insert(name)
            case let .conditional(condition, then, otherwise):
                if readsRow(report(condition)) { pass = nil }
                if case let .binary(operation, .call("count", _, _), .literal) = condition, operation == .lt || operation == .le {} else { show(then) }
                show(otherwise ?? [])
            case let .forEach(item, index, items, key, body, _, loc):
                inside(report(items).list, items, "loop", loc, binding: [item, index].compactMap { $0 }) {
                    if let key { $0.report(key) }
                    $0.show(body)
                }
            case let .call(name, args, children, _, modifiers, _):
                let isBuiltin = NodeKind.named(name) != nil && file.components[name] == nil
                if !isBuiltin { pass = nil }
                for case let .expr(value) in (args + modifiers.flatMap(\.args)).map(\.value) { report(value) }
                if !Self.views.contains(name) || modifiers.contains(where: { $0.name == "hidden" }) { pass = nil }
                if Self.views.contains(name) || !isBuiltin { show(children ?? []) }
            case .inlineFor, .content, .slot: break
            }
            pass = outer.1
        }
    }

    private func readsRow(_ seen: Seen) -> Bool { pass.map { seen.levels >= $0.level } ?? false }

    @discardableResult
    private mutating func report(_ expression: ExprAST) -> Seen {
        let seen = value(expression)
        guard let pass, !seen.repeats.isEmpty, !work.isSpent, let list = name(of: pass.items) else { return seen }
        for (search, call, isShared) in seen.repeats where warnings.count < 100 && search.utf8.count <= Self.textLimit {
            if isShared { shared[warnings.count] = (search, call.offset, pass.loc.offset, pass.inner) }
            let message = "\(search) goes through the whole list \(list) again for every item of the \(pass.kind) at \(pass.loc.line):\(pass.loc.column). \(Self.advice)"
            warnings.append(CompileError(message: message, line: call.line, column: call.column))
        }
        return seen
    }

    private func root(of expression: ExprAST) -> String? {
        var expression = expression
        while case let .field(base, _, _) = expression { expression = base }
        guard case let .ident(name, _) = expression else { return nil }
        return name
    }

    private static func bounded(_ name: String) -> String? { name.utf8.count <= textLimit ? name : nil }

    private mutating func values(_ expressions: [ExprAST]) -> Seen { expressions.reduce(Seen()) { $0 + value($1) } }

    private mutating func value(_ expression: ExprAST) -> Seen {
        defer { depth -= 1 }
        guard enter() else { return Seen(levels: Self.unknown) }
        switch expression {
        case .literal, .enumCase: return Seen()
        case let .ident(name, _):
            if let known = scope[name] { return Seen(levels: known.levels, list: known.list) }
            if states.contains(name) { return Seen(list: list(at: name)) }
            return Seen(levels: file.constantNames.contains(name) ? 0 : Self.unknown)
        case let .interpolation(parts), let .list(parts): return values(parts)
        case let .record(fields): return values(fields.map(\.1))
        case let .unary(_, operand): return values([operand])
        case let .binary(operation, left, right):
            let first = value(left)
            var second = value(right)
            if operation.shortCircuits, readsRow(first) { second.repeats = [] }
            var all = first + second
            if operation == .coalesce { all.list = first.list }
            return all
        case let .ternary(condition, yes, no):
            let test = value(condition)
            var branches = value(yes) + value(no)
            if readsRow(test) { branches.repeats = [] }
            return test + branches
        case let .field(base, name, _):
            var seen = value(base)
            seen.list = seen.list.flatMap { $0 < 0 ? nil : list(at: "\($0).\(name)") }
            return seen
        case let .index(base, position): return values([base, position])
        case let .call(name, args, loc):
            var seen = scope[name] == nil ? call(name, args, loc) : Seen(levels: Self.unknown) + values(args)
            if let pass, seen.levels < pass.level, seen.searched.contains(pass.list), functions[name] != nil || seen.repeats.isEmpty { seen.repeats = [(name, loc, true)] }
            return seen
        case .binding, .lambda, .awaitCall: return Seen(levels: Self.unknown)
        }
    }

    private mutating func call(_ name: String, _ args: [ExprAST], _ loc: Location) -> Seen {
        if EachOp.named(name) != nil, args.count > 1, case let .lambda(params, body, _)? = args.last { return each(name, args, params, body, loc) }
        let given = args.map { value($0) }
        var seen = given.reduce(Seen(), +)
        guard let function = functions[name] else {
            if Builtin.named(name) == nil && EachOp.named(name) == nil || Self.changing.contains(name) { seen.levels |= Self.unknown }
            if ["sort", "reverse", "sortBy", "map"].contains(name) { seen.list = given.first?.list }
            return seen
        }
        let inside = summary(of: function)
        func outside(_ list: Int) -> Int? { list > 0 ? list : given.indices.contains(-1 - list) ? given[-1 - list].list : nil }
        seen = seen + Seen(levels: inside.levels, searched: Set(inside.searched.compactMap(outside)))
        seen.list = inside.list.flatMap(outside)
        return seen
    }

    private mutating func each(_ name: String, _ args: [ExprAST], _ params: [String], _ body: ExprAST, _ loc: Location) -> Seen {
        let list = value(args[0])
        var seen = values(Array(args.dropFirst().dropLast())) + list
        var result = Seen()
        inside(list.list, args[0], name, loc, binding: params) { result = $0.report(body) }
        seen = seen + Seen(levels: result.levels & ~(level << 1), searched: result.searched.union(list.list.map { [$0] } ?? []))
        if name == "map" || name == "sortBy" { seen.list = list.list }
        if name == "filter", list.list != nil, leavesOut(body), running.last.map({ functions[$0]?.params.isEmpty == true }) ?? true {
            seen.list = self.list()
            seen.searched.insert(lastList)
        }
        if let pass, Self.searches.contains(name), params.count == 1, seen.levels & Self.unknown == 0, list.list == pass.list, looksUp(body, params[0]) {
            seen.repeats = [(name, loc, false)]
        }
        return seen
    }

    private mutating func looksUp(_ test: ExprAST, _ item: String) -> Bool {
        guard !work.isSpent, case let .binary(operation, left, right) = test else { return false }
        if operation == .and { return looksUp(left, item) || looksUp(right, item) }
        guard operation == .eq, let first = root(of: left), let second = root(of: right), (first == item) != (second == item) else { return false }
        return readsRow(value(first == item ? right : left))
    }

    private func leavesOut(_ test: ExprAST) -> Bool {
        switch test {
        case let .binary(.and, left, right): return leavesOut(left) && leavesOut(right)
        case .binary(.ne, _, _), .unary(.not, .call), .unary(.not, .field): return true
        default: return false
        }
    }

    private func name(of items: ExprAST) -> String? {
        switch items {
        case let .binary(.coalesce, items, _): return name(of: items)
        case let .call(function, args, _): return functions[function] == nil ? args.first.flatMap(name) : Self.bounded("\(function)()")
        case let .field(base, field, _): return name(of: base).flatMap { Self.bounded("\($0).\(field)") }
        case let .ident(name, _): return Self.bounded(name)
        default: return nil
        }
    }
}
