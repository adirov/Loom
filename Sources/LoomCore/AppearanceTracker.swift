package final class LoomAppearanceTracker {
    private struct Row {
        let instance: ObjectIdentifier
        let handlers: [Element]
    }

    private var lists: [ObjectIdentifier: [Value: Row]] = [:]
    private var views: [Element] = []
    private var nodesWithHandlers: [Int32: Bool] = [:]
    private var generation = -1
    private var alternativeSwitches = -1

    package func update(_ runtime: LoomRustSession, switches: Int) -> Bool {
        guard runtime.pageSession == nil else { return false }
        guard runtime.hierarchyGeneration != generation || switches != alternativeSwitches else { return false }
        generation = runtime.hierarchyGeneration
        alternativeSwitches = switches
        var appeared: [(Element, Int32)] = []
        var leaving = Set(views.map(ObjectIdentifier.init))
        var seen: [Element] = []
        var current: [ObjectIdentifier: [Value: Row]] = [:]

        func visit(_ e: Element, inRow: Bool = false, replaced: Bool = false) {
            if e.style.onAppear != nil || e.style.onDisappear != nil {
                seen.append(e)
                if leaving.remove(ObjectIdentifier(e)) == nil, !replaced, let action = e.style.onAppear {
                    appeared.append((e, action))
                }
            }
            if !inRow, e.isLazy {
                let found = nodesWithHandlers[e.node] ?? runtime.document.handlesAppearance(under: e.node)
                nodesWithHandlers[e.node] = found
                if found { return track(e) }
            }
            for child in e.children where e.hostsChosenAlternative(child) {
                visit(child, inRow: inRow, replaced: replaced)
            }
        }

        func track(_ list: Element) {
            let id = ObjectIdentifier(list)
            var rows: [Value: Row] = [:]
            for row in list.children {
                guard let key = runtime.rowKey(of: row), rows[key] == nil else { continue }
                let instance = ObjectIdentifier(row), start = seen.count
                let previous = lists[id]?[key]
                let replaced = previous.map { $0.instance != instance } ?? false
                if replaced, let previous { for e in previous.handlers { leaving.remove(ObjectIdentifier(e)) } }
                visit(row, inRow: true, replaced: replaced)
                rows[key] = Row(instance: instance, handlers: Array(seen[start...]))
            }
            current[id] = rows
        }

        visit(runtime.root)
        let disappeared = views.filter { leaving.contains(ObjectIdentifier($0)) && $0.style.onDisappear != nil }
        (views, lists) = (seen, current)
        for e in disappeared { if let action = e.style.onDisappear { runtime.perform(action: action, on: e) } }
        for (e, action) in appeared { runtime.perform(action: action, on: e) }
        return !appeared.isEmpty || !disappeared.isEmpty
    }
}
