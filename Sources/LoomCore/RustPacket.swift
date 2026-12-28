import Foundation

package struct LoomRustPacket {
    private static let hundredths: [UInt64] = (0 ..< 256).map { (Double($0) / 100.0).bitPattern }

    package let bytes: [UInt8]

    package init(_ value: Value, compact: Bool = false) {
        if compact, case let .list(items) = value {
            var out = [UInt8](repeating: 0, count: 512), shapes: [LoomShape] = []
            let n = Self.encodeChunk(items, range: items.indices, into: &out, shapes: &shapes)
            out.removeLast(out.count - n)
            bytes = out
        } else { bytes = Self.encodeFallback(value, compact: compact) }
    }

    package static func size(_ size: CGSize) -> [UInt8] {
        var bytes: [UInt8] = [0x4c, 0x50, 0x49, 0x31, 6, 2, 0, 0, 0]
        bytes.reserveCapacity(27)
        appendNumber(4, Double(size.width).bitPattern, to: &bytes)
        appendNumber(4, Double(size.height).bitPattern, to: &bytes)
        return bytes
    }

    package static func column(_ items: [Value], _ field: Int, into out: inout [UInt8]) -> Bool {
        guard case let .record(first)? = items.first, field < first.count else { return false }
        let runs = if case let .string(text) = first.values[field], items.count > 1, case let .record(next) = items[1],
           field < next.count, case let .string(other) = next.values[field] { text.utf8.elementsEqual(other.utf8) } else { false }
        var shapes: [LoomShape] = [], at = 0, previous: String?
        out.removeAll(keepingCapacity: true)
        out.reserveCapacity(9 + (runs ? items.count : 3 * items.count))
        out.append(contentsOf: runs ? [0x4c, 0x50, 0x52, 0x31, 6] : [0x4c, 0x50, 0x49, 0x32, 6])
        appendNumber(UInt32(items.count), to: &out)
        for case let .record(row) in items {
            guard field < row.count else { return false }
            switch row.values[field] {
            case .list, .record, .spans: return false
            case let .string(text) where runs:
                if let previous, out[at] < 255, text.utf8.elementsEqual(previous.utf8) { out[at] += 1; continue }
                previous = text
            default: previous = nil
            }
            if runs { at = out.count; out.append(0) }
            append(row.values[field], to: &out, compact: true, shapes: &shapes)
            if out.count > 2 << 20 { return false }
        }
        return true
    }
    package static func snapshot(_ items: [Value]) -> [UInt8]? {
        guard case let .record(first)? = items.first, first.count > 0, first.count <= 32 else { return nil }
        let shape = first.shape, keyBytes = shape.keys.reduce(0) { $0 + $1.utf8.count + 8 }
        var bounds: [Value] = [], amount = 0, bytes = 0
        bounds.reserveCapacity((items.count + 31) / 32)
        for i in items.indices {
            guard case let .record(row) = items[i], row.shape === shape else { return nil }
            bytes += keyBytes
            guard tally(row.values, amount: &amount, bytes: &bytes, depth: 1) else { return nil }
            if i % 32 == 31 || i + 1 == items.count {
                bounds.append(.int(amount << 32 | bytes))
                (amount, bytes) = (0, 0)
            }
        }
        return LoomRustPacket(.list([.list(shape.keys.map(Value.string)), .list(bounds)]), compact: true).bytes
    }
    private static func tally(_ values: [Value], amount: inout Int, bytes: inout Int, depth: Int) -> Bool {
        amount += values.count
        guard amount <= 32000, depth <= 16 else { return false }
        for index in values.indices {
            switch values[index] {
            case let .string(value):
                bytes += value.utf8.count
            case let .list(list):
                guard tally(list, amount: &amount, bytes: &bytes, depth: depth + 1) else { return false }
            case let .record(record):
                for key in record.keys { bytes += key.utf8.count + 8 }
                guard tally(record.values, amount: &amount, bytes: &bytes, depth: depth + 1) else { return false }
            case .spans: return false
            default: break
            }
        }
        return bytes <= 1 << 20
    }

    package static func encodeChunk(_ items: [Value], range: Range<Int>, into out: inout [UInt8], shapes: inout [LoomShape]) -> Int {
        #if compiler(>=6.4) && canImport(Swift, _version: 6.4)
        if #available(macOS 26.0, *) {
            if out.count < 4 { out = [UInt8](repeating: 0, count: 64 << 10) }
            while true {
                shapes.removeAll(keepingCapacity: true)
                let written: Int = {
                    var span = out.mutableSpan
                    store4(0x3249_504c, into: &span, at: 0)
                    return chunkList(items, from: range.lowerBound, count: range.count, into: &span, at: 4, shapes: &shapes)
                }()
                if written >= 0 { return written }
                if shapes.count == 1024 || out.count >= 16 << 20 { break }
                out = [UInt8](repeating: 0, count: out.count * 2)
            }
        }
        #endif
        out = encodeFallback(.list(Array(items[range])), compact: true)
        return out.count
    }

    #if compiler(>=6.4) && canImport(Swift, _version: 6.4)
    @available(macOS 26.0, *)
    private static func chunkShape(_ shape: LoomShape, into span: inout MutableSpan<UInt8>, at pos: Int, shapes: inout [LoomShape]) -> (Int, Int) {
        if let id = shapes.firstIndex(where: { $0 === shape }) {
            guard pos <= span.count - 5 else { return (-1, -1) }
            return (id, putU32(UInt32(id), tag: 18, into: &span, at: pos))
        }
        let id = shapes.count
        guard id < 1024, pos <= span.count - 9 else { return (-1, -1) }
        shapes.append(shape)
        var p = putU32(UInt32(id), tag: 17, into: &span, at: pos)
        store4(UInt32(shape.keys.count), into: &span, at: p)
        p += 4
        for key in shape.keys {
            let utf8 = key.utf8Span.span
            guard p <= span.count - 4 - utf8.count else { return (-1, -1) }
            store4(UInt32(utf8.count), into: &span, at: p)
            p = copy(utf8, from: 0, count: utf8.count, into: &span, at: p + 4)
        }
        return (id, p)
    }
    @available(macOS 26.0, *) @inline(never) private static func chunkString(_ string: String, into span: inout MutableSpan<UInt8>, at p: Int) -> Int {
        let utf8 = string.utf8Span.span, n = utf8.count
        if n <= 255 { guard p <= span.count - 2 - n else { return -1 }; span[p + 1] = UInt8(n); span[p] = 12; return copy(utf8, from: 0, count: n, into: &span, at: p + 2) }
        guard p <= span.count - 5 - n else { return -1 }; return copy(utf8, from: 0, count: n, into: &span, at: putU32(UInt32(n), tag: 5, into: &span, at: p))
    }
    @available(macOS 26.0, *) @inline(__always) private static func chunkValues(_ values: [Value], into span: inout MutableSpan<UInt8>, at startPos: Int, shapes: inout [LoomShape]) -> Int {
        var p = startPos
        for value in values {
            p = chunkValue(value, into: &span, at: p, shapes: &shapes)
            if p < 0 { return -1 }
        }
        return p
    }
    @available(macOS 26.0, *) @inline(__always) private static func chunkValue(_ value: Value, into span: inout MutableSpan<UInt8>, at p: Int, shapes: inout [LoomShape]) -> Int {
        let limit = span.count
        switch value {
        case .null: guard p < limit else { return -1 }; span[p] = 0; return p + 1
        case let .bool(flag): guard p < limit else { return -1 }; span[p] = flag ? 2 : 1; return p + 1
        case let .int(int):
            if int >= 0 && int <= 255 { guard p <= limit - 2 else { return -1 }; span[p + 1] = UInt8(truncatingIfNeeded: int); span[p] = 10; return p + 2 }
            if int >= Int(Int16.min) && int <= Int(Int16.max) { guard p <= limit - 3 else { return -1 }; let v = UInt16(bitPattern: Int16(int)); span[p + 2] = UInt8(truncatingIfNeeded: v &>> 8); span[p + 1] = UInt8(truncatingIfNeeded: v); span[p] = 11; return p + 3 }
            guard p <= limit - 9 else { return -1 }; return putU64(UInt64(bitPattern: Int64(int)), tag: 3, into: &span, at: p)
        case let .double(double): guard p <= limit - 9 else { return -1 }; return putU64(double.bitPattern, tag: 4, into: &span, at: p)
        case let .string(string):
            if string.isEmpty { guard p < limit else { return -1 }; span[p] = 8; return p + 1 }
            return chunkString(string, into: &span, at: p)
        case let .list(items): return chunkList(items, from: 0, count: items.count, into: &span, at: p, shapes: &shapes)
        case let .record(record):
            let (_, q) = chunkShape(record.shape, into: &span, at: p, shapes: &shapes)
            return q < 0 ? -1 : chunkValues(record.values, into: &span, at: q, shapes: &shapes)
        case let .spans(parsed): return chunkValue(parsed.asValueList(), into: &span, at: p, shapes: &shapes)
        }
    }
    @available(macOS 26.0, *) @inline(never) private static func chunkList(_ items: [Value], from start: Int, count: Int, into span: inout MutableSpan<UInt8>, at startPos: Int, shapes: inout [LoomShape]) -> Int {
        let limit = span.count
        if count == 0 { guard startPos < limit else { return -1 }; span[startPos] = 9; return startPos + 1 }
        let end = start + count
        if case .double = items[start] {
            guard startPos <= limit - 5 - count else { return -1 }
            let h = hundredths, base = putU32(UInt32(count), tag: 16, into: &span, at: startPos)
            var j = 0
            while j < count {
                guard case let .double(d) = items[start + j] else { break }
                let candidate = UInt8(truncatingIfNeeded: (d * 100 + 0x1p52).bitPattern)
                guard h[Int(candidate)] == d.bitPattern else { break }
                span[base + j] = candidate; j += 1
            }
            if j == count { return base + count }
            if startPos <= limit - 5 - count * 8 {
                var p = base
                for index in start ..< end {
                    guard case let .double(d) = items[index] else { break }
                    store8(d.bitPattern, into: &span, at: p)
                    p += 8
                }
                if p == base + count * 8 { span[startPos] = 14; return p }
            } else if items[start ..< end].allSatisfy({ if case .double = $0 { return true }; return false }) {
                return -1
            }
        }
        guard startPos <= limit - 5 else { return -1 }
        var p = putU32(UInt32(count), tag: 6, into: &span, at: startPos), i = start
        if case let .record(first) = items[start], count > 1 {
            let (wid, q) = chunkShape(first.shape, into: &span, at: p, shapes: &shapes)
            if q < 0 { return -1 }
            p = chunkValues(first.values, into: &span, at: q, shapes: &shapes); if p < 0 { return -1 }
            i = start + 1
            while i < end {
                guard case let .record(record) = items[i], record.shape === first.shape else { break }
                guard p <= limit - 5 else { return -1 }
                p = chunkValues(record.values, into: &span, at: putU32(UInt32(wid), tag: 18, into: &span, at: p), shapes: &shapes)
                if p < 0 { return -1 }; i += 1
            }
        }
        while i < end { p = chunkValue(items[i], into: &span, at: p, shapes: &shapes); if p < 0 { return -1 }; i += 1 }
        return p
    }
    @available(macOS 26.0, *) @inline(__always) private static func store8(_ w: UInt64, into span: inout MutableSpan<UInt8>, at p: Int) {
        guard p >= 0, p <= span.count - 8 else { preconditionFailure() }
        span[p + 7] = UInt8(truncatingIfNeeded: w &>> 56); span[p + 6] = UInt8(truncatingIfNeeded: w &>> 48); span[p + 5] = UInt8(truncatingIfNeeded: w &>> 40); span[p + 4] = UInt8(truncatingIfNeeded: w &>> 32)
        span[p + 3] = UInt8(truncatingIfNeeded: w &>> 24); span[p + 2] = UInt8(truncatingIfNeeded: w &>> 16); span[p + 1] = UInt8(truncatingIfNeeded: w &>> 8); span[p] = UInt8(truncatingIfNeeded: w)
    }
    @available(macOS 26.0, *) @inline(__always) private static func store16(_ w0: UInt64, _ w1: UInt64, into span: inout MutableSpan<UInt8>, at p: Int) {
        guard p >= 0, p <= span.count - 16 else { preconditionFailure() }
        span[p + 15] = UInt8(truncatingIfNeeded: w1 &>> 56); span[p + 14] = UInt8(truncatingIfNeeded: w1 &>> 48); span[p + 13] = UInt8(truncatingIfNeeded: w1 &>> 40); span[p + 12] = UInt8(truncatingIfNeeded: w1 &>> 32)
        span[p + 11] = UInt8(truncatingIfNeeded: w1 &>> 24); span[p + 10] = UInt8(truncatingIfNeeded: w1 &>> 16); span[p + 9] = UInt8(truncatingIfNeeded: w1 &>> 8); span[p + 8] = UInt8(truncatingIfNeeded: w1)
        span[p + 7] = UInt8(truncatingIfNeeded: w0 &>> 56); span[p + 6] = UInt8(truncatingIfNeeded: w0 &>> 48); span[p + 5] = UInt8(truncatingIfNeeded: w0 &>> 40); span[p + 4] = UInt8(truncatingIfNeeded: w0 &>> 32)
        span[p + 3] = UInt8(truncatingIfNeeded: w0 &>> 24); span[p + 2] = UInt8(truncatingIfNeeded: w0 &>> 16); span[p + 1] = UInt8(truncatingIfNeeded: w0 &>> 8); span[p] = UInt8(truncatingIfNeeded: w0)
    }
    @available(macOS 26.0, *) @inline(__always) private static func store4(_ w: UInt32, into span: inout MutableSpan<UInt8>, at p: Int) {
        guard p >= 0, p <= span.count - 4 else { preconditionFailure() }
        span[p + 3] = UInt8(truncatingIfNeeded: w &>> 24); span[p + 2] = UInt8(truncatingIfNeeded: w &>> 16); span[p + 1] = UInt8(truncatingIfNeeded: w &>> 8); span[p] = UInt8(truncatingIfNeeded: w)
    }
    @available(macOS 26.0, *) @inline(__always) private static func putU32(_ v: UInt32, tag: UInt8, into span: inout MutableSpan<UInt8>, at p: Int) -> Int {
        guard p >= 0, p <= span.count - 5 else { preconditionFailure() }
        span[p + 4] = UInt8(truncatingIfNeeded: v &>> 24); span[p + 3] = UInt8(truncatingIfNeeded: v &>> 16); span[p + 2] = UInt8(truncatingIfNeeded: v &>> 8); span[p + 1] = UInt8(truncatingIfNeeded: v); span[p] = tag; return p + 5
    }
    @available(macOS 26.0, *) @inline(__always) private static func putU64(_ v: UInt64, tag: UInt8, into span: inout MutableSpan<UInt8>, at p: Int) -> Int {
        guard p >= 0, p <= span.count - 9 else { preconditionFailure() }
        span[p + 8] = UInt8(truncatingIfNeeded: v &>> 56); span[p + 7] = UInt8(truncatingIfNeeded: v &>> 48); span[p + 6] = UInt8(truncatingIfNeeded: v &>> 40); span[p + 5] = UInt8(truncatingIfNeeded: v &>> 32)
        span[p + 4] = UInt8(truncatingIfNeeded: v &>> 24); span[p + 3] = UInt8(truncatingIfNeeded: v &>> 16); span[p + 2] = UInt8(truncatingIfNeeded: v &>> 8); span[p + 1] = UInt8(truncatingIfNeeded: v); span[p] = tag; return p + 9
    }
    @available(macOS 26.0, *) @inline(__always) private static func copy(_ src: Span<UInt8>, from start: Int, count n: Int, into span: inout MutableSpan<UInt8>, at p: Int) -> Int {
        guard p >= 0, start >= 0, n >= 0, p <= span.count - n, start <= src.count - n else { preconditionFailure() }
        if n >= 64 { for i in 0 ..< n { span[p + i] = src[start + i] } }
        else if n >= 16 {
            let raw = src.bytes; var i = 0
            while i + 16 < n { store16(UInt64(littleEndian: raw.load(fromByteOffset: start + i, as: UInt64.self)), UInt64(littleEndian: raw.load(fromByteOffset: start + i + 8, as: UInt64.self)), into: &span, at: p + i); i += 16 }
            store16(UInt64(littleEndian: raw.load(fromByteOffset: start + n - 16, as: UInt64.self)), UInt64(littleEndian: raw.load(fromByteOffset: start + n - 8, as: UInt64.self)), into: &span, at: p + n - 16)
        } else if n >= 8 { let raw = src.bytes; store8(UInt64(littleEndian: raw.load(fromByteOffset: start, as: UInt64.self)), into: &span, at: p); store8(UInt64(littleEndian: raw.load(fromByteOffset: start + n - 8, as: UInt64.self)), into: &span, at: p + n - 8) }
        else if n >= 4 { let raw = src.bytes; store4(UInt32(littleEndian: raw.load(fromByteOffset: start, as: UInt32.self)), into: &span, at: p); store4(UInt32(littleEndian: raw.load(fromByteOffset: start + n - 4, as: UInt32.self)), into: &span, at: p + n - 4) }
        else { for i in 0 ..< n { span[p + i] = src[start + i] } }
        return p + n
    }

    #endif

    package static func encodeFallback(_ value: Value, compact: Bool = false) -> [UInt8] {
        var out: [UInt8] = [0x4c, 0x50, 0x49, compact ? 0x32 : 0x31], shapes: [LoomShape] = []
        append(value, to: &out, compact: compact, shapes: &shapes)
        return out
    }
    private static func appendNumber(_ value: UInt32, to out: inout [UInt8]) { for shift in stride(from: 0, to: 32, by: 8) { out.append(UInt8(truncatingIfNeeded: value &>> shift)) } }
    private static func appendNumber(_ tag: UInt8, _ value: UInt64, to out: inout [UInt8]) { out.append(tag); for shift in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: value &>> shift)) } }

    private static func append(_ value: Value, to out: inout [UInt8], compact: Bool, shapes: inout [LoomShape]) {
        switch value {
        case .null: out.append(0)
        case let .bool(flag): out.append(flag ? 2 : 1)
        case let .int(int):
            if compact && int >= 0 && int <= 255 { out.append(10); out.append(UInt8(int)) }
            else if compact && int >= Int(Int16.min) && int <= Int(Int16.max) { let v = UInt16(bitPattern: Int16(int)); out.append(contentsOf: [11, UInt8(truncatingIfNeeded: v), UInt8(truncatingIfNeeded: v &>> 8)]) }
            else { appendNumber(3, UInt64(bitPattern: Int64(int)), to: &out) }
        case let .double(double): appendNumber(4, double.bitPattern, to: &out)
        case let .string(string):
            let n = string.utf8.count
            if compact && n == 0 { out.append(8) }
            else if compact && n <= 255 { out.append(12); out.append(UInt8(n)); out.append(contentsOf: string.utf8) }
            else { out.append(5); appendNumber(UInt32(n), to: &out); out.append(contentsOf: string.utf8) }
        case let .list(items):
            if compact && items.isEmpty { out.append(9); return }
            if compact, case .double? = items.first {
                let start = out.count
                out.append(16)
                appendNumber(UInt32(items.count), to: &out)
                for item in items {
                    guard case let .double(d) = item else { break }
                    let index = UInt8(truncatingIfNeeded: (d * 100 + 0x1p52).bitPattern)
                    guard hundredths[Int(index)] == d.bitPattern else { break }
                    out.append(index)
                }
                if out.count == start + 5 + items.count { return }
                out.removeLast(out.count - start)
                out.append(14)
                appendNumber(UInt32(items.count), to: &out)
                for item in items {
                    guard case let .double(d) = item else { break }
                    appendNumber(UInt32(truncatingIfNeeded: d.bitPattern), to: &out)
                    appendNumber(UInt32(truncatingIfNeeded: d.bitPattern >> 32), to: &out)
                }
                if out.count == start + 5 + items.count * 8 { return }
                out.removeLast(out.count - start)
            }
            out.append(6); appendNumber(UInt32(items.count), to: &out)
            for item in items { append(item, to: &out, compact: compact, shapes: &shapes) }
        case let .record(record):
            let known = compact ? shapes.firstIndex(where: { $0 === record.shape }) : nil
            let define = compact && known == nil && shapes.count < 1024
            if let known { out.append(18); appendNumber(UInt32(known), to: &out) }
            else {
                if define { out.append(17); appendNumber(UInt32(shapes.count), to: &out); shapes.append(record.shape) }
                else { out.append(7) }
                appendNumber(UInt32(record.count), to: &out)
                if define { for key in record.keys { appendKey(key, to: &out) } }
            }
            for i in record.values.indices {
                if !define && known == nil { appendKey(record.keys[i], to: &out) }
                append(record.values[i], to: &out, compact: compact, shapes: &shapes)
            }
        case let .spans(parsed): append(parsed.asValueList(), to: &out, compact: compact, shapes: &shapes)
        }
    }
    private static func appendKey(_ key: String, to out: inout [UInt8]) {
        appendNumber(UInt32(key.utf8.count), to: &out)
        out.append(contentsOf: key.utf8)
    }
}

package final class LoomRustSpans {
    fileprivate var bytes = Data(), ends: [Int] = [], items: [Value] = []
    package init() {}
}

package struct LoomRustReader {
    private let bytes: [UInt8], end: Int
    private var at: Int

    package init(_ bytes: [UInt8], start: Int = 0, count: Int? = nil) { self.bytes = bytes; at = start; end = min(count ?? bytes.count, bytes.count) }
    package var firstFlag: Bool { at < end && bytes[at] != 0 }
    package var isAtEnd: Bool { at >= end }
    package mutating func slice(_ n: Int) -> LoomRustReader? { guard at + n <= end else { return nil }; defer { at += n }; return LoomRustReader(bytes, start: at, count: at + n) }

    package mutating func byte() -> UInt8? { guard at < end else { return nil }; defer { at += 1 }; return bytes[at] }

    package mutating func integer(_ size: Int) -> UInt64? {
        guard at + size <= end else { return nil }
        var result: UInt64 = 0
        for index in 0 ..< size { result |= UInt64(bytes[at + index]) << (8 * UInt64(index)) }
        at += size; return result
    }

    package mutating func count() -> Int? { integer(4).map { Int($0) } }
    package mutating func counts() -> [Int]? {
        guard let n = count(), n <= (end - at) / 4 else { return nil }
        return (0..<n).compactMap { _ in count() }
    }
    package mutating func double() -> Double? { integer(8).map { Double(bitPattern: $0) } }

    package mutating func size() -> CGSize? { guard let w = double(), let h = double() else { return nil }; return CGSize(width: w, height: h) }
    package mutating func rect() -> CGRect? {
        guard let x = double(), let y = double(), let width = double(), let height = double() else { return nil }
        return CGRect(x: x, y: y, width: width, height: height)
    }

    package mutating func text() -> String? {
        guard let count = count(), at + count <= end else { return nil }
        defer { at += count }
        return String(decoding: bytes[at ..< at + count], as: UTF8.self)
    }

    package mutating func values(snapshots: [Int: [Value]]? = nil) -> [Value]? {
        guard let total = count(), snapshots == nil || total <= VM.collectionLimit else { return nil }
        var items: [Value] = []; items.reserveCapacity(snapshots == nil ? min(total, 64) : total)
        while items.count < total {
            guard let n = snapshots == nil ? 0 : count(), n <= total - items.count else { return nil }
            if n == 0 { guard let item = value() else { return nil }; items.append(item) }
            else {
                guard let slot = count(), let rows = snapshots?[slot], let start = count(), start + n <= rows.count else { return nil }
                items.append(contentsOf: rows[start ..< start + n])
            }
        }
        return items
    }

    package mutating func value(snapshots: [Int: [Value]] = [:]) -> Value? {
        guard let tag = byte() else { return nil }
        switch tag {
        case 0: return .null
        case 1, 2: return .bool(tag == 2)
        case 3: return integer(8).map { .int(Int(Int64(bitPattern: $0))) }
        case 4: return double().map { .double($0) }
        case 5: return text().map { .string($0) }
        case 6: return values().map { .list($0) }
        case 9: return count().flatMap { snapshots[$0] }.map(Value.list)
        case 10: return values(snapshots: snapshots).map(Value.list)
        case 7:
            guard let count = count() else { return nil }
            var fields = Dictionary<String, Value>(minimumCapacity: min(count, 64))
            for _ in 0 ..< count { guard let key = text(), let item = value() else { return nil }; fields[key] = item }
            return .record(fields)
        case 8:
            guard let string = text(), byte() != nil, let count = count() else { return nil }
            let source = string as NSString
            var runs: [Value] = []; runs.reserveCapacity(min(count, 64))
            for _ in 0 ..< count {
                guard let location = self.count(), let length = self.count(), let attributes = value(), location + length <= source.length else { return nil }
                var fields: [String: Value] = [:]
                if case let .record(record) = attributes { for (key, item) in record { fields[key] = item } }
                fields["text"] = .string(source.substring(with: NSRange(location: location, length: length)))
                runs.append(.record(fields))
            }
            return runs.isEmpty ? .string(string) : .list(runs)
        default: return nil
        }
    }

    package mutating func slot() -> Int? {
        guard at < end, bytes[at] == 11 else { return nil }
        at += 1; return count()
    }

    package mutating func spans(_ kept: LoomRustSpans) -> Value? {
        let start = at
        guard end - start > 1024, byte() == 6, let total = count(), total <= VM.collectionLimit else { at = start; return value() }
        let body = at, rest = Data(bytes[at ..< end])
        var same = 0, differs = min(kept.bytes.count, rest.count), known = 0
        if kept.bytes[..<differs] == rest[..<differs] { same = differs }
        while differs - same > 32 {
            let middle = (same + differs) / 2
            if kept.bytes[same ..< middle] == rest[same ..< middle] { same = middle } else { differs = middle }
        }
        while known < min(kept.ends.count, total), kept.ends[known] <= same { known += 1 }
        if known < total || known < kept.items.count {
            kept.items.removeSubrange(known...); kept.ends.removeSubrange(known...)
            at += kept.ends.last ?? 0
            while kept.items.count < total { guard let item = value() else { (kept.bytes, kept.ends, kept.items) = (Data(), [], []); return nil }; kept.items.append(item); kept.ends.append(at - body) }
            kept.bytes = rest[..<(at - body)]
        }
        at = body + (kept.ends.last ?? 0)
        return .list(kept.items)
    }

    package mutating func skipValue() -> Bool {
        guard let tag = byte() else { return false }
        switch tag {
        case 0, 1, 2: return true
        case 3, 4: guard at + 8 <= end else { return false }; at += 8; return true
        case 5: guard let n = count(), at + n <= end else { return false }; at += n; return true
        case 6: guard let n = count() else { return false }; for _ in 0 ..< n { if !skipValue() { return false } }; return true
        case 7:
            guard let n = count() else { return false }
            for _ in 0 ..< n { guard let k = count(), at + k <= end else { return false }; at += k; if !skipValue() { return false } }
            return true
        case 8:
            guard let s = count(), at + s <= end else { return false }; at += s
            guard byte() != nil, let n = count() else { return false }
            for _ in 0 ..< n { guard at + 8 <= end else { return false }; at += 8; if !skipValue() { return false } }
            return true
        default: return false
        }
    }

    package mutating func rows() -> [LoomElementRow]? {
        var rows: [LoomElementRow] = []
        while !isAtEnd {
            guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let count = count() else { return nil }
            var properties: [(PropKey, Value)] = []; properties.reserveCapacity(min(count, 64))
            for _ in 0 ..< count {
                guard let code = integer(2), let value = value() else { return nil }
                if let key = PropKey(rawValue: UInt16(code)) { properties.append((key, value)) }
            }
            rows.append(LoomElementRow(kind: kind, properties: properties))
        }
        return rows
    }
}
