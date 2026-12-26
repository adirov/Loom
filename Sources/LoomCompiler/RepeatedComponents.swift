import LoomCore

struct ComponentUse: Hashable {
    let component: SourcePlace
    let values: [Int32]
    let localCount: Int32
    let isUnrolled: Bool
}

struct BuiltComponent {
    let nodes: Range<Int>
    let roots: [Int32]
    let calls: Range<Int>
    let sites: Range<Int>
    let timelines: Range<Int>
    let expansions: Int
    let depth: Int
    let replacements: Int
    let callSite: Int?
    let hasViewNames: Bool
}

struct RepeatedComponents {
    enum Part: Hashable {
        case literal(LiteralValue)
        case enumCase(String)
        case name(String, module: Int, isInPrelude: Bool)
        case local(Int32, isInPrelude: Bool)
        case lambdaParameter(Int)
        case typed(Int32, LoomType)
        case expression(Kind, name: String, module: Int, parts: [Int32])
        case record([String], parts: [Int32])
        case locals([String], [Int32])
    }

    enum Kind: Hashable {
        case binding, interpolation, list, ternary, field, index, call, lambda, awaitCall
        case unary(UnaryOp)
        case binary(BinaryOp)
    }

    struct LiteralValue: Hashable {
        let value: Value

        static func == (a: LiteralValue, b: LiteralValue) -> Bool { LoomCompiler.identicalLiteral(a.value, b.value) }
    }

    static let smallestReused = 4
    static let walkLimit = 1024

    var built: [ComponentUse: BuiltComponent?] = [:]
    var largest: [SourcePlace: Int] = [:]
    var budget = 0
    private var parts: [Part: Int32] = [:]
    private var replaced: [Int32: [(replacement: Int, node: Node)]] = [:]
    private(set) var replacements = 0

    mutating func number(_ part: Part) -> Int32 {
        let next = Int32(parts.count)
        return { (known: inout Int32?) in
            if let known { return known }
            known = next
            return next
        }(&parts[part])
    }

    mutating func keep(_ node: Node, at index: Int32) {
        replaced[index, default: []].append((replacements, node))
        replacements += 1
    }

    func original(_ index: Int32, of component: BuiltComponent) -> Node? {
        guard component.replacements < replacements else { return nil }
        return replaced[index]?.first { $0.replacement >= component.replacements }?.node
    }
}

private struct BuildProgress {
    let nodes: Int, calls: Int, sites: Int, timelines: Int, expansions: Int, unique: Int, hasPanels: Bool, viewNames: Int
}

extension Codegen {
    mutating func componentViews(_ component: ComponentAST, _ scope: Scope) throws -> [Int32] {
        let place = SourcePlace(module: scope.module, offset: component.loc.offset)
        let isLargeEnough = repeats.largest[place].map { $0 >= RepeatedComponents.smallestReused } ?? true
        guard isLargeEnough, !in3D, scope.componentSlots == nil, let use = componentUse(component, place, scope) else {
            let count = nodes.count
            let out = try views(component.body, scope)
            noteSize(nodes.count - count, of: place)
            return out
        }
        let known = repeats.built[use]
        if case let built?? = known, let copy = copyViews(of: built) {
            if built.hasViewNames { noteViewNames(ofCopied: component, scope) }
            return copy
        }
        let start = progress, out = try views(component.body, scope)
        noteSize(nodes.count - start.nodes, of: place)
        if case .some(.none) = known { return out }
        repeats.built[use] = .some(built(out, since: start))
        return out
    }

    private var progress: BuildProgress {
        BuildProgress(nodes: nodes.count, calls: recorder.symbols.calls.count, sites: recorder.nodeSites.count, timelines: timelines.count, expansions: expansions, unique: uniqueCount, hasPanels: panel3D, viewNames: branches.viewNameCount)
    }

    private func built(_ roots: [Int32], since start: BuildProgress) -> BuiltComponent? {
        guard start.unique == uniqueCount, start.hasPanels == panel3D else { return nil }
        return BuiltComponent(
            nodes: start.nodes..<nodes.count,
            roots: roots,
            calls: start.calls..<recorder.symbols.calls.count,
            sites: start.sites..<recorder.nodeSites.count,
            timelines: start.timelines..<timelines.count,
            expansions: expansions - start.expansions,
            depth: expansionDepth,
            replacements: repeats.replacements,
            callSite: recorder.callSites.last,
            hasViewNames: start.viewNames != branches.viewNameCount
        )
    }

    mutating func replaceNode(_ index: Int32, with node: Node) {
        repeats.keep(nodes[Int(index)], at: index)
        nodes[Int(index)] = node
    }

    private var uniqueCount: Int { warnings.count + dynamicRepeatWarnings.count + unscrolledLists.count + generatedActionCount }

    private mutating func noteSize(_ count: Int, of component: SourcePlace) {
        if count > repeats.largest[component] ?? -1 { repeats.largest[component] = count }
    }

    private mutating func copyViews(of built: BuiltComponent) -> [Int32]? {
        guard built.depth >= expansionDepth, max(expansions + built.expansions, nodes.count + built.nodes.count) <= Self.maxNodes else { return nil }
        let start = Int32(built.nodes.lowerBound), unused: Int32 = -1
        var places = [Int32](repeating: unused, count: built.nodes.count)
        var queue = built.roots
        for root in queue { places[Int(root - start)] = 0 }
        while let index = queue.popLast() {
            for child in (repeats.original(index, of: built) ?? nodes[Int(index)]).children where places[Int(child - start)] == unused {
                places[Int(child - start)] = 0
                queue.append(child)
            }
        }
        var next = Int32(nodes.count)
        for offset in places.indices where places[offset] != unused {
            places[offset] = next
            next += 1
        }
        work.add(Int(next) - nodes.count + built.nodes.count >> 4 + built.calls.count + built.sites.count)
        let call = recorder.call, firstCall = Int32(built.calls.lowerBound)
        let callOffset = Int32(recorder.symbols.calls.count) - firstCall
        func moved(_ old: Int32) -> Int32 { old >= firstCall ? old + callOffset : call }
        recorder.symbols.calls.reserveCapacity(recorder.symbols.calls.count + built.calls.count)
        for index in built.calls {
            var symbol = recorder.symbols.calls[index]
            symbol.parent = moved(symbol.parent)
            recorder.symbols.calls.append(symbol)
        }
        for offset in places.indices where places[offset] != unused {
            let index = start + Int32(offset)
            var node = repeats.original(index, of: built) ?? nodes[Int(index)]
            node.children.renumber(places, from: start)
            nodes.append(node)
            recorder.nodeCalls.append(moved(recorder.nodeCalls[Int(index)]))
            if let site = sourceMap?[index] { sourceMap?[places[offset]] = site == built.callSite ? recorder.callSites.last : site }
        }
        for index in built.sites {
            let (node, site) = recorder.nodeSites[index]
            if places[Int(node - start)] != unused { recorder.nodeSites.append((places[Int(node - start)], site)) }
        }
        for index in built.timelines {
            let timeline = timelines[index], node = places[Int(timeline.node - start)]
            if node != unused { timelines.append(TimelinePlace(node: node, source: timeline.source, isOwn: timeline.isOwn)) }
        }
        expansions += built.expansions
        return built.roots.map { places[Int($0 - start)] }
    }

    private mutating func componentUse(_ component: ComponentAST, _ place: SourcePlace, _ scope: Scope) -> ComponentUse? {
        repeats.budget = RepeatedComponents.walkLimit
        defer { work.add(RepeatedComponents.walkLimit - max(0, repeats.budget)) }
        var values: [Int32] = []
        values.reserveCapacity(component.params.count + 1)
        for (name, _) in component.params {
            guard let (argument, origin) = scope.params[name] else { return nil }
            var value = number(argument, origin, [])
            let type = scope.localTypes[name]
            let typed = type.map { repeats.number(.typed(value, $0)) } ?? value
            guard repeats.budget >= 0 else { return nil }
            scope.valueNumbers[name] = typed
            if component.paramTypes[name] == nil { value = typed }
            values.append(value)
        }
        if let caller = scope.caller { values.append(callerLocals(caller)) }
        return ComponentUse(component: place, values: values, localCount: scope.localCount, isUnrolled: unrolling > 0)
    }

    private mutating func callerLocals(_ scope: Scope) -> Int32 {
        let visible = scope.visibleLocals.sorted { $0.key < $1.key }
        work.add(visible.count)
        return repeats.number(.locals(visible.map(\.key), visible.map(\.value)))
    }

    private mutating func number(_ e: ExprAST, _ scope: Scope, _ lambdaParameters: [String]) -> Int32 {
        repeats.budget -= 1
        guard repeats.budget >= 0 else { return -1 }
        func parts(_ items: [ExprAST]) -> [Int32] { items.map { number($0, scope, lambdaParameters) } }
        func expression(_ kind: RepeatedComponents.Kind, _ items: [ExprAST], name: String = "") -> Int32 {
            repeats.number(.expression(kind, name: name, module: 0, parts: parts(items)))
        }
        switch e {
        case let .literal(value): return repeats.number(.literal(RepeatedComponents.LiteralValue(value: value)))
        case let .enumCase(name, _): return repeats.number(.enumCase(name))
        case let .ident(name, loc): return number(name, loc, scope, lambdaParameters)
        case let .binding(name, loc):
            return repeats.number(.expression(.binding, name: "", module: 0, parts: [number(name, loc, scope, lambdaParameters)]))
        case let .interpolation(items): return expression(.interpolation, items)
        case let .list(items): return expression(.list, items)
        case let .record(fields): return repeats.number(.record(fields.map(\.0), parts: parts(fields.map(\.1))))
        case let .unary(op, x): return expression(.unary(op), [x])
        case let .binary(op, a, b): return expression(.binary(op), [a, b])
        case let .ternary(a, b, c): return expression(.ternary, [a, b, c])
        case let .field(base, name, _): return expression(.field, [base], name: name)
        case let .index(base, index): return expression(.index, [base, index])
        case let .call(name, arguments, loc):
            let callee = number(name, loc, scope, lambdaParameters)
            return repeats.number(.expression(.call, name: name, module: scope.module, parts: [callee] + parts(arguments)))
        case let .lambda(names, body, _):
            return repeats.number(.expression(.lambda, name: "", module: names.count, parts: [number(body, scope, lambdaParameters + names)]))
        case let .awaitCall(name, arguments, timeout, _):
            return repeats.number(.expression(.awaitCall, name: name, module: arguments.count, parts: parts(arguments + (timeout.map { [$0] } ?? []))))
        }
    }

    private mutating func number(_ name: String, _ loc: Location, _ scope: Scope, _ lambdaParameters: [String]) -> Int32 {
        if let index = lambdaParameters.lastIndex(of: name) { return repeats.number(.lambdaParameter(lambdaParameters.count - index)) }
        let isInPrelude = loc.offset >= LoomCompiler.preludeBase
        switch scope.lookupReference(name) {
        case let .parameter(argument, origin, owner)?:
            if let known = owner.valueNumbers[name] { return known }
            var value = number(argument, origin, [])
            if let type = owner.localTypes[name] { value = repeats.number(.typed(value, type)) }
            if repeats.budget >= 0 { owner.valueNumbers[name] = value }
            return value
        case let .local(index)?:
            let value = repeats.number(.local(index, isInPrelude: isInPrelude))
            return scope.lookupType(name).map { repeats.number(.typed(value, $0)) } ?? value
        case nil:
            return repeats.number(.name(name, module: scope.module, isInPrelude: isInPrelude))
        }
    }
}

extension Scope {
    var visibleLocals: [String: Int32] {
        if let knownLocals { return knownLocals }
        var visible = (parent ?? caller)?.visibleLocals ?? [:]
        for name in visible.keys where params[name] != nil { visible[name] = nil }
        for local in locals.entries { visible[local.name.text] = local.value }
        knownLocals = visible
        return visible
    }
}
