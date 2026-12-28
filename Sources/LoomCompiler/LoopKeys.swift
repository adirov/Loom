import LoomCore

enum LoopIdentity: Equatable {
    case field(String)
    case idOrKey
    case position
    case records
    case dynamic
    case reorderable
    case value
}

extension Codegen {
    static let identityFields = ["id", "key"]
    static let scalarElementTypes: Set<String> = ["string", "int", "double", "number", "bool", "date"]
    static let motionProps: Set<PropKey> = [.offsetX, .offsetY, .animation, .transition, .keyframes, .matchedGeometry]

    func loopIdentity(_ items: ExprAST, _ scope: Scope, reorderable: Bool) -> LoopIdentity {
        let identity = loopIdentity(items, scope)
        guard reorderable else { return identity }
        switch identity {
        case .field, .idOrKey: return identity
        case .dynamic, .reorderable: return .reorderable
        case .position, .records, .value: return .value
        }
    }

    private func loopIdentity(_ items: ExprAST, _ scope: Scope) -> LoopIdentity {
        switch items {
        case let .list(elements) where !elements.isEmpty:
            let identity = literalIdentity(elements)
            guard identity == .dynamic else { return identity }
        case let .call(name, _, _) where name == "range": return .position
        default: break
        }
        let type = typeOf(items, scope)
        switch type.unwrapped {
        case .dictionary: return .field("key")
        case let .named(name):
            if let declaration = file.types[name] {
                if case .record = declaration.shape { return .field("key") }
            } else if name == "record" { return .field("key") }
        default: break
        }
        guard case let .named(name)? = type.element?.unwrapped else { return .dynamic }
        if let declaration = file.types[name]?.shape {
            guard case let .record(fields) = declaration else { return .position }
            if case .optional? = fields["id"], fields["key"] != nil { return .idOrKey }
            return Self.identityFields.first { fields[$0] != nil }.map(LoopIdentity.field) ?? .records
        }
        return Self.scalarElementTypes.contains(name) ? .position : .dynamic
    }

    private func literalIdentity(_ elements: [ExprAST]) -> LoopIdentity {
        var common: Set<String>?
        var records = 0
        for element in elements {
            switch element {
            case let .record(pairs):
                records += 1
                let names = Set(pairs.map(\.0))
                common = common.map { $0.intersection(names) } ?? names
            case .literal, .interpolation: continue
            default: return .dynamic
            }
        }
        guard records > 0 else { return .position }
        guard records == elements.count, let common else { return .dynamic }
        return Self.identityFields.first { common.contains($0) }.map(LoopIdentity.field) ?? .records
    }

    func defaultLoopKey(_ identity: LoopIdentity, item: String, index: String, loc: Location) -> ExprAST {
        let element = ExprAST.ident(item, loc)
        let position = ExprAST.ident(index, loc)
        switch identity {
        case let .field(name): return .field(element, name, loc)
        case .idOrKey: return .binary(.coalesce, .field(element, "id", loc), .field(element, "key", loc))
        case .position, .records: return position
        case .dynamic: return .binary(.coalesce, .field(element, "id", loc), .binary(.coalesce, .field(element, "key", loc), position))
        case .reorderable: return .binary(.coalesce, .field(element, "id", loc), .binary(.coalesce, .field(element, "key", loc), element))
        case .value: return element
        }
    }

    func positionalRecordWarning(_ identity: LoopIdentity, item: String, local: Int32, children: [Int32], loc: Location) -> CompileError? {
        switch identity {
        case .field, .idOrKey, .position, .reorderable, .value: return nil
        case .records: break
        case .dynamic:
            let reads = fieldsRead(of: local, in: children)
            guard !reads.isEmpty, Self.identityFields.allSatisfy({ !reads.contains($0) }) else { return nil }
        }
        guard movesOrAnimates(children) else { return nil }
        var warning = error("for \(item) in …: records without an id field are keyed by position, and these rows move or animate. Add `key \(item).<field>` with a field that stays the same while the row's values change, or `for \(item), i in … key i` to keep keying by position.", loc)
        warning.strict = true
        return warning
    }

    mutating func appendLoopKeyWarning(_ warning: CompileError) {
        guard !warnings.contains(where: { $0.strict && $0.line == warning.line && $0.column == warning.column && $0.file == warning.file }) else { return }
        warnings.append(warning)
    }

    private func subtreeNodes(_ roots: [Int32]) -> [Node] {
        var out: [Node] = []
        var pending = roots
        var seen = Set<Int32>()
        while let index = pending.popLast() {
            guard index >= 0, Int(index) < nodes.count, seen.insert(index).inserted else { continue }
            let node = nodes[Int(index)]
            out.append(node)
            pending.append(contentsOf: node.children)
        }
        return out
    }

    private func fieldsRead(of local: Int32, in roots: [Int32]) -> Set<String> {
        var fields = Set<String>()
        for node in subtreeNodes(roots) {
            for prop in node.props {
                guard case let .expr(x) = prop.value, x >= 0, Int(x) < exprs.count else { continue }
                let code = exprs[Int(x)].code
                for (i, instruction) in code.enumerated() {
                    switch instruction {
                    case let .localField(l, site) where l == local: fields.insert(site.name)
                    case let .local(l) where l == local:
                        if i + 1 < code.count, case let .field(site) = code[i + 1] { fields.insert(site.name) }
                    default: break
                    }
                }
            }
        }
        return fields
    }

    private func movesOrAnimates(_ roots: [Int32]) -> Bool {
        subtreeNodes(roots).contains { node in
            node.props.contains { prop in
                guard Self.motionProps.contains(prop.key) else { return false }
                switch prop.value {
                case let .constant(value): return value != .null && value != .int(0) && value != .double(0)
                default: return true
                }
            }
        }
    }
}
