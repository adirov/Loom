import Foundation
import LoomCore

func coreValue(_ value: Value, into data: inout Data) {
    func number<T: FixedWidthInteger>(_ n: T) {
        var little = n.littleEndian
        withUnsafeBytes(of: &little) { data.append(contentsOf: $0) }
    }
    switch value {
    case .null: data.append(0)
    case let .bool(x): data.append(x ? 2 : 1)
    case let .int(x): data.append(3); number(Int64(x))
    case let .double(x): data.append(4); number(x.bitPattern)
    case let .string(s):
        data.append(5)
        number(UInt32(s.utf8.count))
        data.append(contentsOf: s.utf8)
    case let .list(items):
        data.append(6)
        number(UInt32(items.count))
        for item in items { coreValue(item, into: &data) }
    case let .record(record):
        data.append(7)
        number(UInt32(record.count))
        for (key, v) in record.sorted(by: { $0.key.utf8.lexicographicallyPrecedes($1.key.utf8) }) {
            coreValue(.string(key), into: &data)
            coreValue(v, into: &data)
        }
    case let .spans(spans):
        data.append(8)
        coreValue(spans.asValueList(), into: &data)
    }
}

func encoded(_ fields: Value...) -> Data {
    fields.reduce(into: Data()) { coreValue($1, into: &$0) }
}

func packet(_ data: Data, to file: FileHandle) {
    var count = UInt32(data.count).littleEndian
    withUnsafeBytes(of: &count) { file.write(Data($0)) }
    file.write(data)
}
