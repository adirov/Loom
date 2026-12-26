import LoomCore

struct GrowingLists {
    static let constant = "@prelude.growingLists"
    private static let containers: Set<String> = ["items", "rows", "list", "entries", "values", "all", "results", "visible"]
    private static let same: Set<String> = ["filter", "sortBy", "sort", "map", "reverse", "unique", "slice", "chunk", "keys", "groupBy", "flatten"]
    private static let limit = 20_000

    private let file: FileAST
    private let modules: ModuleGraph?
    private let words: Set<String>
    private let functions: [String: PureFunction]
    private var scope: [String: Set<String>] = [:]
    private var given: [String: Set<String>] = [:]
    private var running: Set<String> = []
    private var steps = 0
    private var module = 0
    private(set) var loops: Set<String> = []

    init(_ file: FileAST, modules: ModuleGraph?, words: Set<String>) {
        (self.file, self.modules, self.words) = (file, modules, words)
        functions = Dictionary(file.functions.map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })
        for _ in 0..<3 {
            loops = []
            show(file.roots)
            for (name, component) in file.components {
                let known = component.params.map { ($0.0, given[name + "." + $0.0] ?? [$0.0]) }
                scope = Dictionary(known, uniquingKeysWith: { first, _ in first })
                module = modules?.origins[name] ?? 0
                show(component.body)
                (scope, module) = ([:], 0)
            }
        }
    }

    static func place(_ file: String?, line: Int, column: Int) -> String { "\(file ?? ""):\(line):\(column)" }

    private func linked(_ name: String) -> String { modules?.symbol(name, module: module) ?? name }

    private mutating func show(_ views: [ViewAST]) {
        let outer = scope
        defer { scope = outer }
        steps += views.count
        for view in views where steps < Self.limit {
            switch view {
            case let .local(name, value, _, _): scope[name] = names(value) ?? [name]
            case let .conditional(_, then, otherwise):
                show(then)
                show(otherwise ?? [])
            case let .forEach(item, index, items, _, body, _, loc):
                if names(items)?.contains(where: grows) == true { loops.insert(Self.place(modules?.sources[module], line: loc.line, column: loc.column)) }
                let around = scope
                for name in [item, index].compactMap({ $0 }) { scope[name] = [] }
                show(body)
                scope = around
            case let .call(name, args, children, _, _, _):
                let callee = linked(name)
                if let component = file.components[callee] {
                    for (position, arg) in args.enumerated() {
                        guard case let .expr(value) = arg.value, let parameter = arg.label ?? (position < component.params.count ? component.params[position].0 : nil) else { continue }
                        given[callee + "." + parameter, default: []].formUnion(names(value) ?? [parameter])
                    }
                }
                show(children ?? [])
            case let .slot(_, params, body, _):
                let around = scope
                for case let .ident(name, _) in params { scope[name] = [] }
                show(body ?? [])
                scope = around
            case .inlineFor, .content: break
            }
        }
    }

    private func grows(_ name: String) -> Bool {
        words.contains(name.suffix(from: name.lastIndex(where: \.isUppercase) ?? name.startIndex).lowercased())
    }

    private func isConstant(_ bound: ExprAST) -> Bool {
        switch bound {
        case .literal: return true
        case let .ident(name, _): return file.constantNames.contains(name)
        case let .call("min", args, _): return args.contains(where: isConstant)
        default: return false
        }
    }

    private func isBounded(_ start: ExprAST, _ end: ExprAST) -> Bool {
        if case .call("count", _, _) = end { return false }
        if case .literal = start { return isConstant(end) }
        return true
    }

    private mutating func names(_ expression: ExprAST) -> Set<String>? {
        steps += 1
        guard steps < Self.limit else { return [] }
        switch expression {
        case let .ident(name, _): return scope[name] ?? [name]
        case let .field(base, name, _): return Self.containers.contains(name) ? (names(base) ?? []).union([name]) : [name]
        case let .ternary(_, yes, no): return (names(yes) ?? []).union(names(no) ?? [])
        case let .binary(operation, left, right) where operation == .add || operation == .coalesce: return (names(left) ?? []).union(names(right) ?? [])
        case .literal, .list, .record: return []
        case let .call("slice", args, _) where args.count == 3 && isBounded(args[1], args[2]): return []
        case let .call("range", _, _): return []
        case let .call(name, args, _):
            let callee = linked(name)
            if let function = functions[callee], running.insert(callee).inserted {
                let outer = scope
                scope = Dictionary(zip(function.params, args.map { names($0) ?? [] }), uniquingKeysWith: { first, _ in first })
                for binding in file.funcBindings[callee] ?? [] { scope[binding.name] = names(binding.value) ?? [binding.name] }
                let found = names(function.body)
                scope = outer
                running.remove(callee)
                return found ?? [name]
            }
            return Self.same.contains(name) ? args.first.flatMap { names($0) } : nil
        default: return nil
        }
    }
}
