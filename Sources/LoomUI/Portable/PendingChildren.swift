import LoomCore

struct LoomPendingChildren<Control: AnyObject> {
    private struct Item {
        weak var element: Element?
        let control: Control
    }

    private var measured: [UInt64: Element] = [:]
    mutating func target(_ id: UInt64, _ slots: LoomPageSlots, _ leaf: Element) -> Element {
        if let mounted = slots.mounts[id]?.element { return mounted }
        if let held = measured[id] { return held }
        measured[id] = leaf
        return leaf
    }
    mutating func bind(_ slots: LoomPageSlots) {
        for (id, leaf) in measured {
            if let target = slots.mounts[id]?.element, let child = take(for: leaf) { hold(child, for: target) }
        }
        measured.removeAll(keepingCapacity: true)
    }
    private var items: [ObjectIdentifier: Item] = [:]

    var count: Int { items.count }
    var isEmpty: Bool { items.isEmpty }

    func control(for element: Element) -> Control? {
        guard let item = items[ObjectIdentifier(element)], item.element === element else { return nil }
        return item.control
    }

    mutating func hold(_ control: Control, for element: Element) {
        items = items.filter { $0.value.element != nil }
        items[ObjectIdentifier(element)] = Item(element: element, control: control)
    }

    @discardableResult
    mutating func take(for element: Element) -> Control? {
        let held = control(for: element)
        items[ObjectIdentifier(element)] = nil
        return held
    }
}
