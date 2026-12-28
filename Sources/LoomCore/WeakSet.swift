public struct LoomWeakSet<Member: AnyObject> {
    private struct Box { weak var member: Member? }

    private var boxes: [ObjectIdentifier: Box] = [:]
    private var limit = 16

    public init() {}

    public var live: [Member] { boxes.values.compactMap { $0.member } }

    public mutating func insert(_ member: Member) {
        if boxes.count >= limit {
            boxes = boxes.filter { $0.value.member != nil }
            limit = max(16, boxes.count * 2)
        }
        boxes[ObjectIdentifier(member)] = Box(member: member)
    }

    public mutating func remove(_ member: Member) { boxes[ObjectIdentifier(member)] = nil }

    public func contains(_ member: Member) -> Bool { boxes[ObjectIdentifier(member)]?.member === member }
}

public struct LoomWeakMap<Key: AnyObject, Value> {
    private var entries: [ObjectIdentifier: (key: () -> Key?, value: Value)] = [:]

    public init() {}

    public subscript(_ key: Key) -> Value? {
        get { entries[ObjectIdentifier(key)].flatMap { $0.key() === key ? $0.value : nil } }
        set {
            entries = entries.filter { $0.value.key() != nil }
            entries[ObjectIdentifier(key)] = newValue.map { value in ({ [weak key] in key }, value) }
        }
    }

    public var values: [Value] { entries.values.compactMap { $0.key() == nil ? nil : $0.value } }
}
