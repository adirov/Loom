struct KConstant: Hashable {
    let value: Value

    static func == (a: KConstant, b: KConstant) -> Bool { identical(a.value, b.value) }

    static func identical(_ a: Value, _ b: Value) -> Bool {
        switch (a, b) {
        case let (.list(x), .list(y)): return x.count == y.count && zip(x, y).allSatisfy { identical($0, $1) }
        case let (.record(x), .record(y)):
            let sameKeys = x.shape === y.shape || x.count == y.count && zip(x.shape.keys, y.shape.keys).allSatisfy { LoomText.identical($0, $1) }
            return sameKeys && zip(x.values, y.values).allSatisfy { identical($0, $1) }
        default: return LazyEdit.identical(a, b)
        }
    }

    func hash(into hasher: inout Hasher) { hasher.combine(value) }
}
