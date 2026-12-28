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
    private static func appendNumber(_ value: UInt32, to out: inout [UInt8]) {
        out.append(UInt8(truncatingIfNeeded: value))
        out.append(UInt8(truncatingIfNeeded: value &>> 8))
        out.append(UInt8(truncatingIfNeeded: value &>> 16))
        out.append(UInt8(truncatingIfNeeded: value &>> 24))
    }
    private static func appendNumber(_ tag: UInt8, _ value: UInt64, to out: inout [UInt8]) {
        out.append(tag)
        appendNumber(UInt32(truncatingIfNeeded: value), to: &out)
        appendNumber(UInt32(truncatingIfNeeded: value &>> 32), to: &out)
    }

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
            let bytes = string.utf8
            if compact && bytes.isEmpty { out.append(8) }
            else if compact && bytes.count <= 255 { out.append(12); out.append(UInt8(bytes.count)); out.append(contentsOf: bytes) }
            else { out.append(5); appendText(bytes, to: &out) }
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
            if compact, let known = shapes.firstIndex(where: { $0 === record.shape }) {
                out.append(18); appendNumber(UInt32(known), to: &out)
            } else if compact && shapes.count < 1024 {
                out.append(17); appendNumber(UInt32(shapes.count), to: &out); shapes.append(record.shape)
                appendNumber(UInt32(record.count), to: &out)
                for key in record.keys { appendText(key.utf8, to: &out) }
            } else {
                out.append(7); appendNumber(UInt32(record.count), to: &out)
                let keys = record.keys
                for i in record.values.indices {
                    appendText(keys[i].utf8, to: &out)
                    append(record.values[i], to: &out, compact: compact, shapes: &shapes)
                }
                return
            }
            for item in record.values { append(item, to: &out, compact: compact, shapes: &shapes) }
        case let .spans(parsed): append(parsed.asValueList(), to: &out, compact: compact, shapes: &shapes)
        }
    }
    private static func appendText(_ bytes: String.UTF8View, to out: inout [UInt8]) {
        appendNumber(UInt32(bytes.count), to: &out)
        out.append(contentsOf: bytes)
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

    package mutating func values() -> [Value]? {
        guard let total = count(), total <= end - at else { return nil }
        var items: [Value] = []; items.reserveCapacity(min(total, 64))
        for _ in 0..<total { guard let item = value() else { return nil }; items.append(item) }
        return items
    }

    package mutating func value() -> Value? {
        guard let tag = byte() else { return nil }
        switch tag {
        case 0: return .null
        case 1, 2: return .bool(tag == 2)
        case 3: return integer(8).map { .int(Int(Int64(bitPattern: $0))) }
        case 4: return double().map { .double($0) }
        case 5: return text().map { .string($0) }
        case 6: return values().map { .list($0) }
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
