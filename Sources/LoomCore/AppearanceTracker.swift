package final class LoomAppearanceTracker {
    private struct View {
        let element: Element
        let position: Int
    }

    private struct Row {
        let instance: ObjectIdentifier
        let handlers: [View]
    }

    private struct Tracked {
        weak var list: Element?
        var rows: [Value: Row]
    }

    private var lists: [ObjectIdentifier: Tracked] = [:]
    private var views: [ObjectIdentifier: View] = [:]
    private var nodesWithHandlers: [Int32: Bool] = [:]
    private var generation = -1
    private var alternativeSwitches = -1

    private func listHasHandlers(_ list: Element, document: Document) -> Bool {
        if let known = nodesWithHandlers[list.node] { return known }
        let found = document.handlesAppearance(under: list.node)
        nodesWithHandlers[list.node] = found
        return found
    }

    private func handlers(in element: Element) -> [Element] {
        var found: [Element] = []
        if element.style.onAppear != nil || element.style.onDisappear != nil { found.append(element) }
        for child in element.children where element.hostsChosenAlternative(child) { found += handlers(in: child) }
        return found
    }

    package func update(_ runtime: LoomRuntime, engine: LayoutEngine) -> Bool {
        guard runtime.pageSession == nil else { return false }
        let switches = engine.alternativeSwitchCount
        guard runtime.hierarchyGeneration != generation || switches != alternativeSwitches else { return false }
        generation = runtime.hierarchyGeneration
        alternativeSwitches = switches
        let document = runtime.document
        var appeared: [(Element, Int32)] = []
        var disappeared: [View] = []
        var live = Set<ObjectIdentifier>()
        var seen: [ObjectIdentifier: View] = [:]
        var position = 0
        func place(_ e: Element) -> View {
            position += 1
            return View(element: e, position: position)
        }
        func visit(_ e: Element) {
            if e.style.onAppear != nil || e.style.onDisappear != nil {
                let id = ObjectIdentifier(e)
                seen[id] = place(e)
                if views.removeValue(forKey: id) == nil, let action = e.style.onAppear { appeared.append((e, action)) }
            }
            if e.isLazy, listHasHandlers(e, document: document) { return track(list: e) }
            for child in e.children where e.hostsChosenAlternative(child) { visit(child) }
        }
        func track(list: Element) {
            let id = ObjectIdentifier(list)
            live.insert(id)
            var previous = lists[id]?.rows ?? [:]
            var current: [Value: Row] = [:]
            for row in list.children {
                guard let key = runtime.rowKey(of: row), current[key] == nil else { continue }
                let instance = ObjectIdentifier(row)
                let found = handlers(in: row).map(place)
                let kept = previous.removeValue(forKey: key)
                current[key] = Row(instance: instance, handlers: found)
                if let kept, kept.instance != instance { continue }
                let known = kept?.handlers ?? []
                for view in found where !known.contains(where: { $0.element === view.element }) {
                    if let action = view.element.style.onAppear { appeared.append((view.element, action)) }
                }
                disappeared += known.filter { view in !found.contains { $0.element === view.element } }
            }
            for row in previous.values { disappeared += row.handlers }
            lists[id] = Tracked(list: list, rows: current)
        }
        visit(runtime.root)
        for (id, tracked) in lists where !live.contains(id) {
            for row in tracked.rows.values { disappeared += row.handlers }
            lists[id] = nil
        }
        disappeared += views.values
        disappeared.removeAll { $0.element.style.onDisappear == nil }
        disappeared.sort { $0.position < $1.position }
        views = seen
        for view in disappeared { if let action = view.element.style.onDisappear { runtime.perform(action: action, on: view.element) } }
        for (e, action) in appeared { runtime.perform(action: action, on: e) }
        return !appeared.isEmpty || !disappeared.isEmpty
    }
}
