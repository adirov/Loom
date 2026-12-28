typealias ValueBuffer = SafeBuffer<Value>

extension SafeBuffer where Element == Value {
    static var empty: ValueBuffer { ValueBuffer(ContiguousArray<Value>()) }
}

@usableFromInline
struct SafeBuffer<Element>: RandomAccessCollection {
    @usableFromInline let base: ContiguousArray<Element>
    @usableFromInline let offset: Int
    @usableFromInline let length: Int

    @inlinable @inline(__always)
    init(_ values: ContiguousArray<Element>) {
        base = values
        offset = 0
        length = values.count
    }

    @inlinable @inline(__always)
    init(_ values: [Element]) {
        self.init(ContiguousArray(values))
    }

    @inlinable @inline(__always)
    init(_ values: ArraySlice<Element>) {
        self.init(ContiguousArray(values))
    }

    @inlinable @inline(__always)
    init(_ values: ContiguousArray<Element>, count: Int) {
        base = values
        offset = 0
        length = Swift.max(0, Swift.min(count, values.count))
    }

    @inlinable @inline(__always)
    init(_ values: ContiguousArray<Element>, from start: Int) {
        base = values
        offset = Swift.max(0, Swift.min(start, values.count))
        length = values.count - offset
    }

    @inlinable @inline(__always)
    var startIndex: Int { 0 }

    @inlinable @inline(__always)
    var endIndex: Int { length }

    @inlinable @inline(__always)
    subscript(_ i: Int) -> Element {
        precondition(i >= 0 && i < length)
        return base[offset &+ i]
    }

    @inlinable @inline(__always)
    func at(_ i: Int) -> Element? {
        i >= 0 && i < length ? base[offset &+ i] : nil
    }
}
