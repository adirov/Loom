import CLoomBridge
package struct LoomAccessibilityAction {
    package let name: String, handler: () -> Bool

    package init(name: String, handler: @escaping () -> Bool) {
        (self.name, self.handler) = (name, handler)
    }
}

public struct LoomNamedAction: Equatable {
    public let name: String, index: Int, action: Int32

    public static func offered(by e: Element) -> [LoomNamedAction] {
        guard let action = e.style.onAccessibilityAction, !e.style.disabled else { return [] }
        return names(of: e).enumerated().compactMap { index, name in
            name.isEmpty ? nil : LoomNamedAction(name: name, index: index, action: action)
        }
    }

    public func isOffered(by e: Element) -> Bool {
        if loomRustControls {
            let names = Self.names(of: e)
            return loom_access_allowed(e.style.disabled, e.style.hidden, e.style.onAccessibilityAction == action, names.indices.contains(index) && names[index] == name)
        }
        guard !e.style.disabled, !e.style.hidden, e.style.onAccessibilityAction == action else { return false }
        let names = Self.names(of: e)
        return names.indices.contains(index) && names[index] == name
    }

    private static func names(of e: Element) -> [String] {
        let names = e.style.accessibilityActions
        return names.isEmpty ? [e.style.accessibilityAction] : names
    }
}

public extension Element {
    var takesSliderSteps: Bool { loomRustControls ? loom_access_slider(kind.rawValue, style.disabled, isInteractive) : kind == .slider && !style.disabled && isInteractive }
    func accessibilityPressAction(trust: LoomTrust) -> Int32? { trust == .app ? style.onAccessibilityPress : nil }
    func takesAccessibilityActions(interactive: Bool, trust: LoomTrust, link: Bool, hasAdjustables: Bool) -> (press: Bool, adjust: Bool, edit: Bool) {
        if loomRustControls {
            let a = loom_access_actions(kind.rawValue, style.disabled, interactive, isInteractive, accessibilityPressAction(trust: trust) != nil, link, hasAdjustables && style.onAccessibilityAdjust != nil)
            return (a.press, a.adjust, a.edit)
        }
        let steps = takesSliderSteps || kind == .stepSlider && interactive
        return ((accessibilityPressAction(trust: trust) != nil || link) ? !style.disabled : interactive, steps || hasAdjustables && style.onAccessibilityAdjust != nil && !style.disabled, steps)
    }
}

public enum LoomSwipeAction {
    public static func offered(to e: Element) -> (row: Element, options: [LoomSwipeOptionFields])? {
        offered(to: e, excluding: LoomNamedAction.offered(by: e), make: LoomSwipeOptionFields.init(_:label:))
    }

    package static func labels(for e: Element, excluding named: [LoomNamedAction]) -> (row: Element, options: [(id: String, title: String)])? {
        offered(to: e, excluding: named) { _, label in label }
    }

    private static func offered<Option>(to e: Element, excluding named: [LoomNamedAction], make: (LoomRecord, (id: String, title: String)) -> Option) -> (row: Element, options: [Option])? {
        var row: Element? = e
        while let x = row, x.style.onReveal == nil { row = x.parent }
        guard let row, !row.style.disabled else { return nil }
        var result: [Option] = []
        options(of: row) { fields, label in
            if !label.title.isEmpty && !named.contains(where: { $0.name == label.title }) {
                result.append(make(fields, label))
            }
        }
        return (row, result)
    }

    public static func action(for id: String, of row: Element) -> Int32? {
        guard !row.style.disabled, let action = row.style.onReveal else { return nil }
        var found = false
        options(of: row) { _, label in if label.id == id { found = true } }
        return found ? action : nil
    }

    private static func options(of row: Element, _ visit: (LoomRecord, (id: String, title: String)) -> Void) {
        guard case let .record(fields) = row.style.reveal, !LoomSwipeOptionLists.drags(fields) else { return }
        let lists = LoomSwipeOptionLists(fields)
        func read(_ side: Value) {
            for case let .record(option) in side.asList ?? [] {
                visit(option, LoomSwipeOptionFields.label(in: option))
            }
        }
        read(lists.leading)
        read(lists.trailing)
    }
}

package struct LoomAccessibilityActions {
    package enum Command: Equatable {
        case move(Int), swipe(id: String, action: Int32), chart(ChartAccessibility.Step), named(LoomNamedAction)
    }

    package private(set) var names: [String] = []
    package private(set) weak var row: Element?
    private var commands: [Command] = [], controlsAt = 0

    package init(hostedNames: [String] = []) { names = hostedNames }

    package init(for e: Element, moves: [ReorderMove.Action], charts: [(name: String, step: ChartAccessibility.Step)]) {
        let named = LoomNamedAction.offered(by: e)
        let swipe = LoomSwipeAction.labels(for: e, excluding: named)
        let count = moves.count + (swipe?.options.count ?? 0) + charts.count + named.count
        names.reserveCapacity(count)
        commands.reserveCapacity(count)
        for move in moves { append(move.name, .move(move.offset)) }
        if let (target, options) = swipe, let action = target.style.onReveal, !options.isEmpty {
            row = target
            for option in options { append(option.title, .swipe(id: option.id, action: action)) }
        }
        controlsAt = commands.count
        for chart in charts { append(chart.name, .chart(chart.step)) }
        for item in named { append(item.name, .named(item)) }
    }

    private mutating func append(_ name: String, _ command: Command) {
        names.append(name)
        commands.append(command)
    }

    package func selection(at value: Double, matching current: @autoclosure () -> Self) -> Command? {
        let index = loomRustControls ? loom_access_index(value, commands.count) : Int(exactly: value) ?? -1
        guard commands.indices.contains(index) else { return nil }
        let other = current()
        guard row === other.row, commands == other.commands, names == other.names else { return nil }
        return commands[index]
    }

    package func actions(controls: [LoomAccessibilityAction], perform: @escaping (Command, String) -> Bool) -> [LoomAccessibilityAction] {
        var actions = zip(names, commands).map { name, command in
            LoomAccessibilityAction(name: name) { perform(command, name) }
        }
        actions.insert(contentsOf: controls, at: controlsAt)
        return actions
    }
}
