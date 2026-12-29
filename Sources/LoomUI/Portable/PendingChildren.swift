import LoomCore

struct LoomPendingChildren<Control: AnyObject> {
    private struct Item {
        weak var element: Element?
        let control: Control
    }

    private var measured: [UInt64: Element] = [:]
    mutating func target(_ id: UInt64, _ slots: LoomPageSlots, _ leaf: Element) -> Element {
        if let target = measured[id] ?? slots.mounts[id]?.element, target.style.image == leaf.style.image { return target }
        measured[id] = leaf
        return leaf
    }
    mutating func bind(_ slots: LoomPageSlots) {
        for (id, leaf) in measured {
            if let target = slots.mounts[id]?.element, target.style.image == leaf.style.image, let child = take(for: leaf) { hold(child, for: target) }
        }
        measured.removeAll(keepingCapacity: true)
    }
    private var items: [ObjectIdentifier: Item] = [:]

    var count: Int { items.count }
    var isEmpty: Bool { items.isEmpty }

    func control(for element: Element) -> Control? {
        let item = items[ObjectIdentifier(element)]
        return item?.element === element ? item?.control : nil
    }

    mutating func hold(_ control: Control, for element: Element) {
        items = items.filter { $0.value.element != nil }
        items[ObjectIdentifier(element)] = Item(element: element, control: control)
    }

    mutating func take(for element: Element) -> Control? {
        let item = items.removeValue(forKey: ObjectIdentifier(element))
        return item?.element === element ? item?.control : nil
    }
}
