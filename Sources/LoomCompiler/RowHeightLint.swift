import LoomCore

extension Codegen {
    private static func visitRenderedRepeats(_ root: Int32, nodes: [Node], visit: (Int32, Node?) -> Void) {
        var pending: [(Int32, Int32)] = [(root, -1)]
        while let (index, parentIndex) = pending.popLast() {
            let node = nodes[Int(index)]
            if node.kind == .forEach { visit(index, parentIndex < 0 ? nil : nodes[Int(parentIndex)]) }
            let container = node.kind.isTransparent ? parentIndex : index
            for child in node.children.reversed() { pending.append((child, container)) }
        }
    }

    private mutating func checkExistingRepeat(_ index: Int32, parent: Node?, written: Set<Int32>, sites: inout Set<String>, effects: inout [(node: Int32, message: String)]) {
        guard let warning = dynamicRepeatWarnings[index], constantRepeatSlots[index].map(written.contains) ?? true else { return }
        if parent?.kind == .list || parent?.kind == .hlist {
            effects += rowEffects(in: nodes[Int(index)].children.array)
            return
        }
        let place = GrowingLists.place(warning.file, line: warning.line, column: warning.column)
        if growingLoops?.contains(place) ?? true, sites.insert(place).inserted { warnings.append(warning) }
    }

    mutating func warnAboutEagerRepeats(_ root: Int32, written: Set<Int32>) {
        var sites: Set<String> = [], effects: [(node: Int32, message: String)] = []
        Self.visitRenderedRepeats(root, nodes: nodes) { index, parent in
            checkExistingRepeat(index, parent: parent, written: written, sites: &sites, effects: &effects)
        }
        warnAtNodeSites(effects)
    }

    mutating func warnAboutCheckedRows(_ root: Int32, written: Set<Int32>, state: [StateSlot], sources: [Source]) {
        let sourceBound = Set(sources.map(\.slot))
        var eagerSites: Set<String> = [], heightSites: Set<String> = []
        var effects: [(node: Int32, message: String)] = []
        var fallbackSites: [Int32: (Double, Double)] = [:]

        func emit(_ before: Double, _ after: Double, file: String?, line: Int, column: Int) {
            guard heightSites.insert("\(file ?? ""):\(line):\(column)").inserted else { return }
            var warning = CompileError(message: "This list row changes height from \(before) to \(after) points when its appearance request returns a non-nil value, which can move the surrounding rows while scrolling. Reserve the same height before and after the request with a frame on the row, and show the loading content inside it (loom docs troubleshooting).", line: line, column: column)
            warning.file = file
            warnings.append(warning)
        }

        Self.visitRenderedRepeats(root, nodes: nodes) { index, parent in
            checkExistingRepeat(index, parent: parent, written: written, sites: &eagerSites, effects: &effects)
            let node = nodes[Int(index)]
            guard let parent, parent.kind == .list, parent.prop(.columns) == nil, parent.prop(.minCellWidth) == nil,
                  let change = lateRowHeightDifference(node.children.array, items: node.prop(.items), state: state, sourceBound: sourceBound) else { return }
            if let site = dynamicRepeatWarnings[index] {
                emit(change.before, change.after, file: site.file, line: site.line, column: site.column)
            } else {
                fallbackSites[change.placeholder] = (change.before, change.after)
            }
        }

        warnAtNodeSites(effects)

        if !fallbackSites.isEmpty {
            let moduleFiles = Set(modules?.sources.values.map { $0 } ?? [])
            for (node, site) in recorder.nodeSites {
                guard let change = fallbackSites[node],
                      site.file == sourceID || site.file.map(moduleFiles.contains) == true else { continue }
                emit(change.0, change.1, file: site.file == sourceID ? nil : site.file, line: site.line, column: site.column)
            }
        }
    }

    private enum LoadingRowValue: Equatable {
        case slot(Int32)
        case item(Int32, key: [Instr])
    }

    private func lateRowHeightDifference(_ children: [Int32], items: PropValue?, state: [StateSlot], sourceBound: Set<Int32>) -> (before: Double, after: Double, placeholder: Int32)? {
        switch items {
        case .constant(.list(let values))? where values.isEmpty: return nil
        case .constant(.record(let values))? where values.isEmpty: return nil
        case nil: return nil
        default: break
        }
        guard children.count == 1, let first = children.first else { return nil }
        let row = nodes[Int(first)]
        let conditional: Node
        let appearance: PropValue?
        if row.kind == .conditional {
            conditional = row
            appearance = nil
        } else {
            guard row.kind == .vstack || row.kind == .zstack, row.children.count == 1,
                  !hasVerticalConstraint(row, fixedHeight: false), let child = row.children.first else { return nil }
            conditional = nodes[Int(child)]
            appearance = row.prop(.onAppear)
        }
        guard conditional.kind == .conditional, conditional.children.count == 2,
              case let .expr(index)? = conditional.prop(.condition), let loading = loadingRowTest(index, state: state, sourceBound: sourceBound) else { return nil }
        let then = nodes[Int(conditional.children[0])]
        let otherwise = nodes[Int(conditional.children[1])]
        guard then.kind == .group, otherwise.kind == .group, then.children.count == 1, otherwise.children.count == 1,
              let yes = then.children.first, let no = otherwise.children.first else { return nil }
        let before = nodes[Int(loading.missingOnTrue ? yes : no)]
        let after = nodes[Int(loading.missingOnTrue ? no : yes)]
        guard let beforeHeight = fixedRowHeight(before), let afterHeight = fixedRowHeight(after),
              abs(beforeHeight - afterHeight) >= 2,
              setsRequestResult(appearance, target: loading.value, state: state, sourceBound: sourceBound) || setsRequestResult(before.prop(.onAppear), target: loading.value, state: state, sourceBound: sourceBound) else { return nil }
        return (beforeHeight, afterHeight, loading.missingOnTrue ? yes : no)
    }

    private func fixedRowHeight(_ node: Node) -> Double? {
        guard !node.kind.isTransparent, !hasVerticalConstraint(node, fixedHeight: true),
              case let .constant(value)? = node.prop(.height), let height = value.asFiniteDouble,
              height > 0, height <= 4096 else { return nil }
        return height
    }

    private func hasVerticalConstraint(_ node: Node, fixedHeight: Bool) -> Bool {
        node.props.contains { prop in
            switch prop.key {
            case .height: return !fixedHeight
            case .minHeight, .maxHeight, .grow, .aspect, .hidden, .animation, .transition, .padding, .paddingV, .paddingTop, .paddingBottom,
                 .margin, .marginV, .marginTop, .marginBottom:
                return true
            default: return false
            }
        }
    }

    private func loadingRowTest(_ index: Int32, state: [StateSlot], sourceBound: Set<Int32>) -> (value: LoadingRowValue, missingOnTrue: Bool)? {
        let code = exprs[Int(index)].code
        guard (3...6).contains(code.count), case let .binary(comparison)? = code.last,
              comparison == .eq || comparison == .ne else { return nil }
        let operands = code.dropLast()
        let read: ArraySlice<Instr>
        if operands.first == .push(.null) { read = operands.dropFirst() }
        else if operands.last == .push(.null) { read = operands.dropLast() }
        else { return nil }
        guard case let .slot(slot)? = read.first, state.indices.contains(Int(slot)), !sourceBound.contains(slot) else { return nil }
        let missingOnTrue = comparison == .eq
        if read.count == 1, state[Int(slot)].initial == .null { return (.slot(slot), missingOnTrue) }
        guard read.last == .index, case let .record(record) = state[Int(slot)].initial, record.isEmpty else { return nil }
        let key = Array(read.dropFirst().dropLast())
        switch key.count {
        case 1:
            switch key[0] {
            case .local, .localField: break
            default: return nil
            }
        case 2:
            guard case .local = key[0], case .field = key[1] else { return nil }
        default: return nil
        }
        return (.item(slot, key: key), missingOnTrue)
    }

    private func setsRequestResult(_ appearance: PropValue?, target: LoadingRowValue, state: [StateSlot], sourceBound: Set<Int32>) -> Bool {
        guard case let .action(index)? = appearance else { return false }
        var ops = actions[Int(index)].ops
        if ops.count == 1, case let .ifElse(condition, then, otherwise) = ops[0],
           let test = loadingRowTest(condition, state: state, sourceBound: sourceBound), test.value == target {
            guard (test.missingOnTrue ? otherwise : then).isEmpty else { return false }
            ops = test.missingOnTrue ? then : otherwise
        }
        var capturedKey: Int32?
        if ops.count == 2, case let .item(_, key) = target,
           case let .setLocal(captured, expression) = ops[0], exprs[Int(expression)].code == key {
            capturedKey = captured
        } else if ops.count != 1 { return false }
        guard case let .awaitHost(function, _, _, local, resume, _, _)? = ops.last, local >= 0, resume >= 0,
              let resultType = libraries.function(functions[Int(function)], kind: .async)?.returnType,
              resultType != "nil", resultType != "void" else { return false }
        let continuation = actions[Int(resume)].ops
        guard continuation.count == 1 else { return false }
        switch (target, continuation[0]) {
        case let (.slot(slot), .set(destination, value)):
            return destination == slot && exprs[Int(value)].code == [.local(local)]
        case let (.item(slot, key), .setIndex(destination, index, value)):
            let expectedKey: [Instr] = capturedKey.map { [.local($0)] } ?? key
            return destination == slot && exprs[Int(index)].code == expectedKey && exprs[Int(value)].code == [.local(local)]
        default: return false
        }
    }
}
