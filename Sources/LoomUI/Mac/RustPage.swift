import AppKit
import CLoomBridge
import LoomBridge
import CLoomMacDisplay
import CLoomBridge
import LoomBridge
import LoomCore

final class LoomRustHandle {
    let id: UInt64
    init?(_ answer: LoomRustAnswer) { guard answer.state == 0 else { return nil }; id = answer.id }
    deinit { _ = LoomRustFree(id) }

    static func bytes(_ answer: LoomRustAnswer) -> [UInt8]? {
        guard let kept = LoomRustHandle(answer) else { return nil }
        var bytes = [UInt8](repeating: 0, count: answer.length)
        return withExtendedLifetime(kept) { LoomRustRead(kept.id, &bytes, bytes.count) } ? bytes : nil
    }
}

struct LoomRustPacket {
    private static let hundredths: [UInt64] = (0 ..< 256).map { (Double($0) / 100.0).bitPattern }

    let bytes: [UInt8]

    init(_ value: Value, compact: Bool = false) {
        if compact, case let .list(items) = value {
            var out = [UInt8](repeating: 0, count: 512), shapes: [LoomShape] = []
            let n = Self.encodeChunk(items, range: items.indices, into: &out, shapes: &shapes)
            out.removeLast(out.count - n)
            bytes = out
        } else { bytes = Self.encodeFallback(value, compact: compact) }
    }

    static func size(_ size: CGSize) -> [UInt8] {
        var bytes: [UInt8] = [0x4c, 0x50, 0x49, 0x31, 6, 2, 0, 0, 0]
        bytes.reserveCapacity(27)
        appendNumber(4, Double(size.width).bitPattern, to: &bytes)
        appendNumber(4, Double(size.height).bitPattern, to: &bytes)
        return bytes
    }

    static func column(_ items: [Value], _ field: Int, into out: inout [UInt8]) -> Bool {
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
    static func snapshot(_ items: [Value]) -> [UInt8]? {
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

    static func encodeChunk(_ items: [Value], range: Range<Int>, into out: inout [UInt8], shapes: inout [LoomShape]) -> Int {
        #if compiler(>=6.4)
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

    #if compiler(>=6.4)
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

    static func encodeFallback(_ value: Value, compact: Bool = false) -> [UInt8] {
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

package protocol LoomPageAudio: LoomPageScene {
    var pageAudioAllowed: Bool { get }
    func endPageAudio()
    func receiveAudio(_ reader: inout LoomRustReader)
    func receiveEffects(_ reader: inout LoomRustReader)
}

package struct LoomRustReader {
    private let bytes: [UInt8]
    private let end: Int
    private var at = 0

    init(_ bytes: [UInt8], start: Int = 0, count: Int? = nil) { self.bytes = bytes; at = start; end = min(count ?? bytes.count, bytes.count) }
    package var isAtEnd: Bool { at >= end }
    mutating func slice(_ n: Int) -> LoomRustReader? { guard at + n <= end else { return nil }; defer { at += n }; return LoomRustReader(bytes, start: at, count: at + n) }

    package mutating func byte() -> UInt8? {
        guard at < end else { return nil }
        at += 1; return bytes[at - 1]
    }

    mutating func integer(_ size: Int) -> UInt64? {
        guard at + size <= end else { return nil }
        var result: UInt64 = 0
        for index in 0 ..< size { result |= UInt64(bytes[at + index]) << (8 * UInt64(index)) }
        at += size; return result
    }

    mutating func count() -> Int? { integer(4).map { Int($0) } }
    package mutating func double() -> Double? { integer(8).map { Double(bitPattern: $0) } }

    mutating func rect() -> CGRect? {
        guard let x = double(), let y = double(), let width = double(), let height = double() else { return nil }
        return CGRect(x: x, y: y, width: width, height: height)
    }

    package mutating func text() -> String? {
        guard let count = count(), at + count <= end else { return nil }
        defer { at += count }
        return String(decoding: bytes[at ..< at + count], as: UTF8.self)
    }

    mutating func values() -> [Value]? {
        guard let count = count() else { return nil }
        var items: [Value] = []; items.reserveCapacity(min(count, 64))
        for _ in 0 ..< count { guard let item = value() else { return nil }; items.append(item) }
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

    mutating func skipValue() -> Bool {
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

    mutating func readLeaf(into style: inout Style) -> (kind: NodeKind, font: FontSpec, foreground: ColorRef?)? {
        guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let own = count() else { return nil }
        for _ in 0 ..< own {
            guard let code = integer(2) else { return nil }
            guard let key = PropKey(rawValue: UInt16(code)), !(Element.isBoxKey(key) && !(kind == .radialProgress && key == .background)) else {
                guard skipValue() else { return nil }; continue
            }
            guard let v = value() else { return nil }
            if key == .binding { style.apply(.value, v); if kind == .text || kind.isFieldInput { style.apply(.text, v) } }
            else if key != .svg { style.apply(key, v) }
        }
        var font = style.font, foreground = style.foreground
        while !isAtEnd {
            guard byte().flatMap(NodeKind.init(rawValue:)) != nil, let n = count() else { return nil }
            var ancFont = FontSpec(), ancFontSet = false, ancFg: ColorRef?
            for _ in 0 ..< n {
                guard let code = integer(2) else { return nil }
                if let key = PropKey(rawValue: UInt16(code)) { guard let v = value() else { return nil }; Style.applyInherited(key, v, font: &ancFont, fontSet: &ancFontSet, foreground: &ancFg) }
                else if !skipValue() { return nil }
            }
            if ancFontSet { font = font.merged(with: ancFont) }
            if foreground == nil { foreground = ancFg }
        }
        return (kind, font, foreground)
    }

    mutating func rows() -> [LoomElementRow]? {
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

final class LoomRustSession: LoomPageSession {
    private struct Host { weak var session: LoomRustSession? }
    private static var hosts: [UInt64: Host] = [:], next: UInt64 = 0
    fileprivate static var pages: [LoomRustPage] { hosts.values.compactMap { $0.session?.owner } }
    private let id: UInt64
    private weak var runtime: LoomRuntime?
    weak var owner: LoomRustPage?
    private(set) var handle: LoomRustHandle?
    private var wake: DispatchWorkItem?, due = Double.infinity
    private(set) var dirty = true
    private var chunks: [UInt8] = [], chunkShapes: [LoomShape] = [], snapshots: [Int: [Value]] = [:]

    static func start(_ runtime: LoomRuntime) -> LoomPageSession? {
        guard LoomRustPage.isOn, Thread.isMainThread, runtime.trust == .app else { return nil }
        return LoomRustSession(runtime)
    }

    init?(_ runtime: LoomRuntime, owner: LoomRustPage? = nil, settings: Value? = nil, colors: Value = .record([:]), backdrop: Value = .null) {
        id = Self.next + 1; Self.next = id
        self.runtime = runtime; self.owner = owner
        Self.hosts[id] = Host(session: self)
        let document = [UInt8]((owner == nil ? runtime.document : runtime.document.withoutBehaviour()).encoded())
        let settings: Value = settings ?? .list([.int(0), .int(0), .int(0), .int(1), .int(1), .int(0), .null, .int(0)])
        var fields = [settings, Self.bindings(runtime), Self.initial(runtime), colors, backdrop]
        if owner == nil { fields.append(.bool(true)) }
        let config = LoomRustPacket(.list(fields), compact: true)
        handle = LoomRustHandle(LoomRustOpenPage(document, document.count, UInt32(runtime.trust.rawValue), config.bytes, config.bytes.count, id, Self.ask))
        chunks = []; chunkShapes = []
        if handle == nil { return nil }
        if owner == nil { _ = send([.int(2), .int(0)]) }
    }
    deinit {
        wake?.cancel()
        let key = id
        if Thread.isMainThread { Self.hosts[key] = nil } else { DispatchQueue.main.async { Self.hosts[key] = nil } }
    }
    static func bindings(_ runtime: LoomRuntime) -> Value {
        var bindings: [Value] = []
        for name in runtime.document.functions {
            for function in runtime.functions(named: name) where runtime.trust.allows(function.access) {
                bindings.append(.list([.string(name), .int(Int(function.kind.rawValue)), .int(Int(function.access.rawValue)), .int(function.arity.lowerBound), .int(function.arity.upperBound)]))
            }
        }
        return .list(bindings)
    }
    static func initial(_ runtime: LoomRuntime) -> Value {
        .list(runtime.slots.enumerated().map {
            if case let .list(items) = $0.element, items.count >= 256 { return .list([.int($0.offset), .null, .int(items.count), .bool(true)]) }
            return .list([.int($0.offset), $0.element])
        })
    }
    private static let ask: LoomRustAsk = { host, kind, request, length in
        guard let session = hosts[host]?.session, let runtime = session.runtime else { return }
        var bytes = [UInt8](repeating: 0, count: length)
        guard LoomRustRead(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes)
        let answer: [UInt8]?
        switch kind {
        case 2:
            guard let name = reader.text(), let args = reader.values() else { return }
            answer = (runtime.answer(function: name, args) ?? (name == "time.media" ? .double(LoomTraceClock.uptime()) : nil)).map { LoomRustPacket($0).bytes }
        case 3:
            guard let code = reader.byte(), let args = reader.values() else { return }
            answer = runtime.answer(builtin: code, args).map { LoomRustPacket($0).bytes }
        case 4:
            let message = String(decoding: bytes, as: UTF8.self)
            if let owner = session.owner { owner.reason = message } else { NSLog("Loom page session %@", message) }
            return
        case 7, 9:
            guard let slot = reader.count(), let start = reader.count(), let count = reader.count(), reader.isAtEnd, runtime.document.state.indices.contains(slot) else { return }
            if kind == 9, count == 0 {
                if start == 0 {
                    guard case let .list(items) = runtime.slotValue(slot), let data = LoomRustPacket.snapshot(items) else { return }
                    session.snapshots[slot] = items
                    answer = data
                } else {
                    guard let items = session.snapshots[slot], LoomRustPacket.column(items, start - 1, into: &session.chunks) else { return }
                    _ = LoomRustReply(request, session.chunks, session.chunks.count)
                    return
                }
            } else {
                if kind == 7 { session.snapshots[slot] = nil }
                let source = kind == 7 ? runtime.slotValue(slot) : session.snapshots[slot].map(Value.list)
                guard case let .list(items)? = source, start <= items.count, count <= items.count - start else { return }
                let n = LoomRustPacket.encodeChunk(items, range: start ..< start + count, into: &session.chunks, shapes: &session.chunkShapes)
                _ = LoomRustReply(request, session.chunks, n)
                return
            }
        default: answer = session.owner?.answer(kind, reader)
        }
        if let answer { _ = LoomRustReply(request, answer, answer.count) }
    }
    private func request(_ command: [Value]) -> LoomRustReader? {
        guard let handle else { return nil }
        let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(command), compact: true).bytes
        return LoomRustHandle.bytes(LoomRustAdvance(handle.id, packet, packet.count)).map { LoomRustReader($0) }
    }
    func snapshot() -> [Value] {
        var reader = request([.string("read"), .null])
        return reader?.values() ?? Array(repeating: .null, count: runtime?.document.state.count ?? 0)
    }
    func read(_ slot: Int) -> Value {
        var reader = request([.string("read"), .int(slot)])
        return reader?.value() ?? .null
    }
    func evaluate(_ expression: Int32, _ locals: [Value]) -> Value {
        var reader = request([.string("evalShared"), .int(Int(expression)), .list(locals)])
        return reader?.value(snapshots: snapshots) ?? .null
    }
    func send(_ event: [Value]) -> [Int] {
        accept([.string("send"), .double(ProcessInfo.processInfo.systemUptime), .list(event)]) ?? []
    }
    func control(_ name: String, _ id: UInt64?) {
        if name == "resume" { _ = accept([.string(name)]) }
        else { _ = request([.string(name)] + (id.map { [.int(Int($0))] } ?? [])) }
    }
    func render(_ settings: [Value], _ scrolls: [Value]) -> Bool {
        dirty = false
        return accept([.string("render"), .list(settings), .list(scrolls)]) != nil
    }
    func theme(_ colors: Value, _ wallpaper: Value) -> Bool { accept([.string("theme"), colors, wallpaper]) != nil }
    private func accept(_ command: [Value]) -> [Int]? {
        let previous = runtime?.observedPageState
        guard let runtime, var reader = request(command), let ms = reader.count(), let deadline = reader.double(), let count = reader.count() else { return nil }
        var changed: [Int] = []
        for _ in 0 ..< count { guard let slot = reader.count() else { return nil }; changed.append(slot) }
        if !changed.isEmpty { dirty = true }
        if deadline != due {
            wake?.cancel()
            due = deadline
            if deadline.isFinite {
                let item = DispatchWorkItem { [weak self] in self?.due = .infinity; _ = self?.send([.int(2), .int(0)]) }
                wake = item
                DispatchQueue.main.asyncAfter(deadline: .now() + max(0, deadline - ProcessInfo.processInfo.systemUptime), execute: item)
            }
        }
        runtime.pageChanged(changed, animation: Double(ms) / 1000, previous: previous)
        guard let effects = reader.count() else { return nil }
        for _ in 0 ..< effects {
            guard let kind = reader.byte() else { return nil }
            var request: UInt64 = 0, branch = 0, slot = 0
            if kind <= 1 {
                guard let token = reader.integer(8), let index = reader.byte() else { return nil }
                request = token; branch = Int(index)
                if kind == 1 { runtime.pageEffect(kind, "", [], request: request, branch: branch); continue }
                guard reader.double() != nil else { return nil }
            } else if kind == 4 {
                guard let index = reader.count(), let generation = reader.integer(8) else { return nil }
                slot = index; request = generation
            }
            guard let name = reader.text(), let args = reader.values() else { return nil }
            runtime.pageEffect(kind, name, args, slot: slot, request: request, branch: branch)
        }
        return changed
    }
}

final class LoomRustPage {
    static var isOn = ProcessInfo.processInfo.environment["TG_RUST_UI"] == "1" || LoomSwiftTrial.enabled
    private final class OpeningText {
        let key: TextKey, theme: Int
        var metrics: [CGFloat: (CGSize, Bool?)] = [:]
        var raster: (size: CGSize, scale: CGFloat, color: LoomColor, gravity: CALayerContentsGravity, image: LoomPixelImage)?
        init(_ key: TextKey, _ theme: Int) { self.key = key; self.theme = theme }
    }
    private static let textAnswers: NSCache<NSNumber, OpeningText> = {
        let cache = NSCache<NSNumber, OpeningText>()
        cache.countLimit = 160; cache.totalCostLimit = 4 << 20
        return cache
    }()
    private var pendingTextRasters: [() -> Void] = []

    private func openingText(_ key: TextKey) -> OpeningText? {
        guard !isLive, view.trust == .app, !key.secret, key.host == nil, !key.hostFallback, key.markdown.isEmpty,
              key.text.utf8.count <= 512, view.textSystem.sharedBoxes === LoomSharedTextBoxes.shared else { return nil }
        if !key.spans.isNull {
            guard case let .list(runs) = key.spans, runs.count <= 4 else { return nil }
            for run in runs {
                guard case let .record(fields) = run, fields.count <= 2 else { return nil }
                for (name, value) in fields {
                    guard name == "text" || name == "color", case let .string(text) = value, text.utf8.count <= 512 else { return nil }
                }
            }
        }
        let id = NSNumber(value: key.hashValue), theme = view.renderer.theme.identity
        if let prior = Self.textAnswers.object(forKey: id), prior.theme == theme, prior.key == key { return prior }
        let entry = OpeningText(key, theme)
        Self.textAnswers.setObject(entry, forKey: id, cost: 512)
        return entry
    }
    private var displaySession: LoomRustSession?

    private struct Measured { weak var element: Element?; let size: CGSize }
    private struct Opening: Equatable { let document: ObjectIdentifier, theme: Int, isDark: Bool, locale: String, wallpaper: LoomWallpaperMode?, wallpaperPhase: Int }
    private struct Surface: Equatable { let size: CGSize, scale: CGFloat, flags: Int, resources: Int, top: CGFloat, bottom: CGFloat, hasInsets: Bool }
    private struct Drawn { let request: [UInt8], size: CGSize, theme: Int, element: Element, ancestors: [Element], renderer: Renderer, layer: CALayer }
    private final class Root: CALayer { var show: (() -> Void)?; override func layoutSublayers() { show?() } }
    private struct Row { let node: Int32, index: Int, place: CGFloat }
    private struct Scroll { let instance: Int, node: Int32, offset: CGPoint, content: CGSize, size: CGSize; var row: Row? }

    private struct Place {
        weak var element: Element?, rows: Element?
        let instance: Int, offset: CGPoint, row: Row?, count: Int
        var isSameList: Bool { rows.map { $0.rowCount == count } ?? false }
        var bounce: CGFloat { element.map { $0.rendered && $0.kind == .scroll ? $0.overscroll : 0 } ?? 0 }

        func distance(deferred: Bool) -> CGFloat? {
            guard let element, element.rendered else { return nil }
            if !deferred, let rows, let row, rows.offsetsLaidOut, let place = rows.verticalListPlace, place.scroll === element, row.index <= rows.rowOffsets.count {
                let top = row.index < rows.rowOffsets.count ? rows.rowOffsets[row.index] : rows.totalHeight
                return row.place - (top + place.top - element.scrollPosition)
            }
            return element.kind == .hscroll ? element.scrollOffset.x - offset.x : element.scrollPosition - offset.y
        }

        func request(deferred: Bool) -> Value? {
            guard let distance = distance(deferred: deferred).map({ $0 - bounce }), abs(distance) > 0.01 else { return nil }
            return .list([.int(instance), .double(Double(distance))])
        }
    }

    private unowned let view: LoomView
    private let root = Root(), display: LoomMacDisplay
    private var page: LoomRustHandle?, opening: Opening?, surface: Surface?, resources = 1
    fileprivate var reason: String?
    private var deadline = Double.infinity, isMoving = false, stopFrames: (() -> Void)?, commitObserver: CFRunLoopObserver?, observing = false
    private var drawn: [UInt64: Drawn] = [:], elementBytes = [UInt8](repeating: 0, count: 4096), isWorking = false, waiting: (reason: LoomRustTimes.Reason, swift: Double)?
    private var scrollBranches: [Bool] = [], places: [Place] = [], slid: Int?, shown: CGFloat = 0
    private(set) var isLive = false, hasFailed = false, hasBusy = false
    var shownContent: CALayer? { isLive ? root : nil }
    private var comparison: DispatchWorkItem?, isTicking = false
    private weak var adopted: CALayer?
    private var medias: [Int32: [Element]]?, measured: [ObjectIdentifier: Measured] = [:], routesChanged = false
    private var hosted: [Hosted] = [], pinnedLayers: [ObjectIdentifier: CALayer] = [:]
    private var flying: [(key: String, content: CALayer, layers: [CALayer])] = []
    private final class Fill {
        weak var element: Element?
        let layer = CALayer()
        var anchor: (layer: CALayer, offset: CGPoint)?
        init(element: Element) { self.element = element }
    }
    private var fills: [ObjectIdentifier: Fill] = [:], ripples: [Fill] = []
    private let fieldPlaces = NSHashTable<CALayer>.weakObjects(), looseFields = NSHashTable<Element>.weakObjects()
    private let placedFields = NSMapTable<Element, CALayer>.weakToWeakObjects()
    private let selectionMark = CAShapeLayer()

    init(_ view: LoomView) {
        self.view = view
        root.anchorPoint = .zero
        root.actions = ["bounds": NSNull(), "position": NSNull(), "sublayers": NSNull(), "backgroundColor": NSNull()]
        display = LoomMacDisplay(root: root)
        display.providesSearchFields = view.nativeKinds.contains(.searchField)
        display.providesTextFields = view.nativeKinds.contains(.textField)
        display.maskImage = { [weak self] name, use in
            if let image = self?.view.renderer.theme.images?(name) { use(image) }
            else if LoomImageNames.isWatched(name) { self?.pendingImages.insert(name) }
        }
        display.wallpaperImage = { [weak view] _, use in if case let .pattern(image, _, _, _, _)? = view?.renderer.theme.currentWallpaper.mode { use(image) } }
        display.shaderSource = { ($0.sublayers?.first as? LoomLayer)?.shader?.source }
        display.resourceContent = { [weak self] kind, identity, instance, frame in self?.resource(kind, identity, instance, frame) }
        display.bindDeferredPaint = { TextRasterizer.shared.bindDeferred($0, to: $1) }
        root.show = { [weak self] in self?.flushPendingSync() }
    }

    deinit { if let commitObserver { CFRunLoopObserverInvalidate(commitObserver) }; stopFrames?() }

    fileprivate func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? {
        var request = request
        switch kind {
        case 0:
            guard let width = request.double(), request.integer(8) != nil else { return nil }
            var fallback = request, style = Style()
            guard let leaf = request.readLeaf(into: &style) else { return nil }
            let maxWidth: CGFloat = width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude
            let size: CGSize, broke: Bool?
            if !style.hasCounter {
                let box = view.textSystem.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: maxWidth)
                (size, broke) = (box.size, view.textSystem.textBrokeLines(box))
            } else {
                guard let rows = fallback.rows(), let made = Element.detached(rows, vectors: [], contentOnly: true) else { return nil }
                (size, broke) = withExtendedLifetime(made.ancestors) { (view.textSystem.measureText(made.element, maxWidth: maxWidth), view.textSystem.textBrokeLines(made.element)) }
            }
            var out = LoomRustPacket.size(size); out[5] = 3; out.append(broke == true ? 2 : broke == false ? 1 : 0); return out
        case 1: var style = Style(); return request.readLeaf(into: &style).map { LoomRustPacket.size(view.textSystem.imageSize(style, font: $0.font)) }
        case 5:
            guard let width = request.double(), let height = request.double(), let node = request.integer(4), let index = request.count(),
                  let rows = request.rows(), let made = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: true) else { return nil }
            let known = medias ?? elements { $0.kind == .media }; medias = known
            let same = known[Int32(truncatingIfNeeded: node)] ?? [], shown = index < same.count ? same[index] : nil
            let offered = CGSize(width: width.isFinite ? CGFloat(width) : .infinity, height: height.isFinite ? CGFloat(height) : .infinity)
            guard let size = withExtendedLifetime(made.ancestors, { view.textSystem.mediaSize(shown ?? made.element, offered: offered) }) else { return nil }
            if let shown { measured[ObjectIdentifier(shown)] = Measured(element: shown, size: shown.frame.size) }
            return LoomRustPacket.size(size)
        case 6:
            guard let width = request.double(), let rows = request.rows(),
                  let made = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: true), view.nativeKinds.contains(made.element.kind),
                  let size = withExtendedLifetime(made.ancestors, { view.textSystem.measureControl(made.element, maxWidth: width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude) }) else { return nil }
            return LoomRustPacket.size(size)
        case 8:
            guard let count = request.count() else { return nil }
            let ts = view.textSystem, mainOnly = ts.requiresMainThreadHostText
            var results: [(TextKey?, OpeningText?, CGFloat)] = [], jobs: [(key: TextKey, widths: [CGFloat])] = [], exact: Set<Int> = []
            results.reserveCapacity(count)
            for _ in 0 ..< count {
                guard let wc = request.byte().map(Int.init), let ideal = request.byte() else { return nil }
                var ws: [CGFloat] = []; ws.reserveCapacity(wc)
                for _ in 0 ..< wc { guard let w = request.double() else { return nil }; ws.append(w.isFinite ? max(0, CGFloat(w).rounded(.down)) : .greatestFiniteMagnitude) }
                guard let len = request.count(), var sub = request.slice(len) else { return nil }
                var style = Style(), key: TextKey?
                if let leaf = sub.readLeaf(into: &style), !style.hasCounter {
                    let k = ts.key(style, font: leaf.font, foreground: leaf.foreground)
                    if !mainOnly || (k.host == nil && LoomHostText.id(k.spans) == nil) { key = k }
                }
                let entry = isLive ? nil : key.flatMap(openingText)
                if ideal != 0 { results.append((key, entry, .greatestFiniteMagnitude)) }
                for w in ws { results.append((key, entry, w)) }
                if let key, entry == nil || (ideal != 0 && entry?.metrics[.greatestFiniteMagnitude] == nil) || ws.contains(where: { entry?.metrics[$0] == nil }) {
                    if ideal == 0 && !ws.isEmpty { exact.insert(jobs.count) }
                    jobs.append((key, ws))
                }
            }
            if !jobs.isEmpty { ts.prepare(jobs, exact: exact) }
            var out: [UInt8] = []; out.reserveCapacity(results.count * 17)
            for (key, entry, width) in results {
                var metric = entry?.metrics[width]
                if metric == nil, let key, let box = ts.cachedBox(key, width: width) {
                    metric = (box.size, ts.textBrokeLines(box))
                    if let entry, entry.metrics.count < 4 { entry.metrics[width] = metric }
                }
                let w = Double(metric?.0.width ?? -1).bitPattern, h = Double(metric?.0.height ?? -1).bitPattern
                for s in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: w &>> s)) }
                for s in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: h &>> s)) }
                let b = metric?.1; out.append(b == true ? 2 : b == false ? 1 : 0)
            }
            return out
        default: return nil
        }
    }

    private func directLeaf(_ kind: LoomMacResource, _ s: borrowing Style, _ font: FontSpec, _ foreground: ColorRef?, _ size: CGSize) -> Any? {
        let scale = view.renderer.scale, theme = view.renderer.theme
        if kind == .text {
            guard s.isDirectText else { return nil }
            #if (DEBUG || LOOM_BENCH) && os(macOS)
            guard !GPUIText.enabled else { return nil }
            #endif
            let color = theme.color(foreground, default: "text")
            let entry = isLive || s.pushesContent ? nil : openingText(view.textSystem.key(s, font: font, foreground: foreground))
            if let hit = entry?.raster, hit.size == size, hit.scale == scale, hit.color == color {
                return LoomMacPaintImage(hit.image, scale, hit.gravity, false, ImageLayer.fullCenter, true)
            }
            let box = view.textSystem.box(s, font: font, foreground: foreground, maxWidth: size.width)
            guard box.spoilers.isEmpty, box.emojis.isEmpty, TextRasterizer.tallBitmap(size: size, scale: scale, outset: box.outset) == nil else { return nil }
            guard size.width > 0, size.height > 0, !(s.pushesContent && box.string.length == 0) else {
                return LoomMacPaintImage(nil, scale, .center, false, ImageLayer.fullCenter, true)
            }
            let plan = TextRasterizer.plan(box, color: color, size: size, scale: scale, inset: Insets(), align: s.textAlign, space: LoomRasterSpace.sRGB)
            let gravity = TextRasterizer.Plan.gravity(plan.mode)
            if let cached = TextRasterizer.shared.hit(plan.key, box: box) { return LoomMacPaintImage(cached, scale, gravity, false, ImageLayer.fullCenter, true) }
            if let entry, pendingTextRasters.count < Self.textAnswers.countLimit {
                pendingTextRasters.append {
                    guard let image = TextRasterizer.shared.hit(plan.key, box: box) else { return }
                    entry.raster = (size, scale, color, gravity, image)
                    Self.textAnswers.setObject(entry, forKey: NSNumber(value: entry.key.hashValue), cost: image.rasterByteCount)
                }
            }
            let store = entry != nil || !TextLayer.storable(box)
            if let job = TextRasterizer.shared.deferDirect(plan, box: box, color: color, scale: scale, store: store) { return LoomMacPaintDeferred(job, scale, gravity) }
            let image = TextRasterizer.raster(plan, box: box, color: color, scale: scale)
            if store, let image { TextRasterizer.shared.store(plan.key, image, box: box) }
            return LoomMacPaintImage(image, scale, gravity, false, ImageLayer.fullCenter, true)
        }
        guard kind == .picture, s.isPlainLeaf else { return nil }
        let img = s.leafImage
        guard img.checkmark.isEmpty, !s.image.hasPrefix(LoomFlights.ghostPrefix) else { return nil }
        let mode = img.mode, clips = ImageLayer.clips(mode) || s.clip
        if let source = view.renderer.images, source.handles(s.image) {
            guard size.width > 0, size.height > 0, !source.appliesTransforms(s.image), source.hasReadyImage(s.image, size: size, scale: scale, options: LoomImageOptions()) else { return nil }
            var loaded: CGImage?
            if let req = source.loadImage(s.image, size: size, scale: scale, update: { img, _ in loaded = img }) { req.cancel(); return nil }
            let tint = ImageLayer.ownTint(s, theme: theme), shade = img.linearGray && tint == nil ? loaded.map(LoomLinearGray.image) : loaded
            let image = tint.flatMap { t in shade.map { ImageLayer.tinted($0, t, grey: img.greyTint) } } ?? shade
            return LoomMacPaintImage(image, scale, ImageLayer.ordinaryGravity(mode), clips, ImageLayer.fullCenter, false)
        }
        let symbolFallback = LoomSymbolStyle.fallback(img.symbol, name: s.image), name = symbolFallback ?? s.image
        guard theme.symbolsOnly || LoomImageNames.watched.isEmpty || LoomImageNames.watched[name] == nil else { return nil }
        let r = name.isEmpty ? nil : ImageLayer.resolvePlain(s, font: font, foreground: foreground, name: name, symbolFallback: symbolFallback, size: size, scale: scale, theme: theme, space: nil, tint: ImageLayer.ownTint(s, theme: theme))
        return LoomMacPaintImage(r?.image, scale, ImageLayer.gravity(mode), clips, r?.center ?? ImageLayer.fullCenter, false)
    }

    private func pieceRenderer(_ root: CALayer, glass: Bool = false) -> Renderer {
        let renderer = Renderer(theme: view.renderer.theme, root: root)
        renderer.scale = view.renderer.scale; renderer.textSystem = view.textSystem; renderer.images = view.renderer.images; renderer.trust = view.trust
        if glass { renderer.glassFactory = view.renderer.glassFactory; renderer.glassGroupFactory = view.renderer.glassGroupFactory; renderer.hostView = view.renderer.hostView }
        else { renderer.isPiece = true; renderer.shaderLibrary = view.renderer.shaderLibrary; renderer.portableShaders = view.renderer.portableShaders; renderer.hostedLayers = view.renderer.hostedLayers }
        return renderer
    }

    private func resource(_ kind: LoomMacResource, _ identity: UInt64, _ instance: UInt32, _ frame: CGRect) -> Any? {
        guard let page else { return nil }
        let answer = LoomRustElementInto(page.id, instance, &elementBytes, elementBytes.count)
        guard answer.state == 0 else { return nil }
        let owned = answer.id == 0 ? nil : LoomRustHandle.bytes(answer), count = answer.length
        if answer.id != 0 && owned == nil { return nil }
        let raw = owned ?? elementBytes, id = identity << 8 | UInt64(kind.rawValue), theme = view.renderer.theme.identity
        if !drawn.isEmpty, let old = drawn[id], old.size == frame.size, old.theme == theme, old.renderer.scale == view.renderer.scale,
           old.request.count == count, old.request.elementsEqual(raw[0 ..< count]) { return old.layer }
        var reader = LoomRustReader(raw, count: count)
        if kind == .text || kind == .picture {
            var fast = reader, style = Style()
            if let leaf = fast.readLeaf(into: &style), let paint = directLeaf(kind, style, leaf.font, leaf.foreground, frame.size) {
                if !drawn.isEmpty, let old = drawn.removeValue(forKey: id) { clear(old) }
                return paint
            }
        }
        guard let rows = reader.rows() else { return nil }
        let bytes = owned ?? Array(raw[0 ..< count])
        if kind == .glass || kind == .glassGroup { return surface(id, rows, bytes, frame, theme, group: kind == .glassGroup) }
        guard let made = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: true) else { return nil }
        let layer = CALayer()
        if [.codeField, .timePicker, .scene3D].contains(made.element.kind) { fieldPlaces.add(layer); return layer }
        if view.nativeKinds.contains(made.element.kind), view.renderer.hostedLayers?(made.element) == nil {
            if made.element.kind.isInkedField { fieldPlaces.add(layer) }; return layer
        }
        view.traceSwift("draw.piece.\(made.element.kind)")
        let renderer = pieceRenderer(layer)
        made.element.place(frame.size)
        if made.element.kind == .text { _ = view.textSystem.measureText(made.element, maxWidth: frame.width) }
        if made.element.kind == .segments || made.element.kind == .stepSlider { _ = view.textSystem.measureControl(made.element, maxWidth: frame.width) }
        renderer.render(made.element, removed: [], animation: 0, rootFrame: CGRect(origin: .zero, size: frame.size))
        drawn[id] = Drawn(request: bytes, size: frame.size, theme: theme, element: made.element, ancestors: made.ancestors, renderer: renderer, layer: layer)
        return layer
    }

    private func surface(_ id: UInt64, _ rows: [LoomElementRow], _ bytes: [UInt8], _ frame: CGRect, _ theme: Int, group: Bool) -> CALayer? {
        guard let element = Element.detachedGlass(rows, group: group) else { return nil }
        view.traceSwift(group ? "draw.glassGroup" : "draw.glass")
        let old = drawn[id], renderer = old?.renderer ?? pieceRenderer(group ? LoomLayer() : CALayer(), glass: true)
        if renderer.theme.identity != theme { renderer.theme = view.renderer.theme }
        renderer.scale = view.renderer.scale
        element.place(frame.size)
        if let layer = renderer.root as? LoomLayer {
            renderer.applyGlassGroup(layer, element)
        } else {
            renderer.render(element, removed: old.map { [$0.element] } ?? [], animation: 0, rootFrame: CGRect(origin: .zero, size: frame.size))
        }
        drawn[id] = Drawn(request: bytes, size: frame.size, theme: theme, element: element, ancestors: [], renderer: renderer, layer: renderer.root)
        return renderer.root
    }

    private func wallpaper() -> Value {
        let current = view.renderer.theme.currentWallpaper
        guard let mode = current.mode else { return .null }
        let parts: (kind: Int, colors: [LoomColor], intensity: CGFloat, rotation: CGFloat, size: CGSize)
        switch mode {
        case let .color(color): parts = (0, [color], 50, 0, .zero)
        case let .gradient(colors, rotation): parts = (1, colors, 50, rotation, .zero)
        case let .pattern(_, size, colors, intensity, rotation): parts = (2, colors, intensity, rotation, size)
        }
        let colors = parts.colors.map { Value.list((LoomTheme.srgbComponents($0) ?? [0, 0, 0, 1]).map { .double(min(1, max(0, $0))) }) }
        return .list([.int(parts.kind), .int(current.phase), .double(Double(parts.rotation)), .double(Double(parts.intensity)),
                                .double(Double(parts.size.width)), .double(Double(parts.size.height)), .list(colors)])
    }

    private func hostRowWindows() -> Value? {
        let runtime = view.runtime
        guard runtime.hasLazyRowResources else { return nil }
        return .list(runtime.lazyForEaches.compactMap { list in
            guard runtime.hasLazyRowResources(for: list) else { return nil }
            let node = Value.int(Int(list.node))
            if list.stickyRows == nil, !list.isLazyGrid, let (scroll, top) = list.verticalListPlace,
               let rows = list.lazyRows, !rows.isEmpty, list.rowOffsets.count == rows.count {
                let visible = LoomRowWindow(top: scroll.scrollOffset.y - top, viewport: scroll.frame.height, padding: view.lazyViewportPadding)
                let start = list.row(before: visible.lower), end = max(start, list.rowOffsets.prefixEnd { $0 <= visible.upper })
                if rows[start..<end].allSatisfy({ $0 != nil }) { return .list([node, .int(start), .int(end)]) }
            }
            return .list([node, .list(list.children.compactMap { $0.locals.last })])
        })
    }

    private func currentSurface() -> Surface {
        Surface(size: view.bounds.size, scale: view.renderer.scale, flags: (view.renderer.theme.isDark ? 1 : 0) | (view.isRightToLeftLayout ? 2 : 0) | 16,
                resources: resources, top: view.scrollInsets?.top ?? 0, bottom: (view.scrollInsets?.bottom ?? 0) + view.footerInset, hasInsets: view.scrollInsets != nil || view.footerInset > 0)
    }

    var clock: (() -> TimeInterval)?
    private var frameTime: TimeInterval { clock?() ?? Date().timeIntervalSince1970 }
    private func surfaceValues(_ s: Surface) -> [Value] {
        var base: [Value] = [.double(Double(s.size.width)), .double(Double(s.size.height)), .double(frameTime), .double(1), .double(Double(s.scale)), .int(s.flags), .null, .int(s.resources)]
        if s.hasInsets { base += [.double(Double(s.top)), .double(Double(s.bottom))] }
        if let rows = hostRowWindows() { if !s.hasInsets { base += [.null, .null] }; base.append(rows) }
        return base
    }

    private func open() -> Bool {
        if page != nil { pageAudio?.endPageAudio() }
        displaySession = nil; page = nil
        let scene = view.plugins.first { $0 is LoomPage3D } as? LoomPage3D
        display.sceneModel = scene?.usesPageScene == true ? scene?.sceneModel : nil
        display.sceneChanged = { [weak self] in self?.resources += 1; self?.sync(.update) }
        let runtime = view.runtime, theme = view.renderer.theme
        simpleTaps = runtime.document.nodes.allSatisfy(Self.supportsTap)
        simpleText = runtime.document.nodes.allSatisfy(Self.supportsText)
        spokenItems.removeAll()
        spokenScroll = nil
        scrollBranches = LoomRustPage.scrollBranches(runtime.document.nodes)
        var colors: [String: Value] = [:]
        for (name, color) in theme.colors { colors[name] = LoomTheme.srgbComponents(color).map { .list($0.map { .double(min(1, max(0, $0))) }) } }
        let current = currentSurface(); surface = current
        if let session = runtime.pageSession as? LoomRustSession {
            session.owner = self
            page = session.handle
            return session.theme(.record(colors), wallpaper()) && session.render(surfaceValues(current), [])
        }
        view.traceSwift("vm.displayOnly")
        runtime.setRustSync(true)
        displaySession = LoomRustSession(runtime, owner: self, settings: .list(surfaceValues(current)), colors: .record(colors), backdrop: wallpaper())
        page = displaySession?.handle
        return page != nil
    }

    static func change(_ slot: Int, from old: Value, to new: Value) -> [Value] {
        if let change = listChange(slot, .null, old, new) { return [change] }
        if case let .record(before) = old, case let .record(after) = new, before.keys == after.keys {
            let changed = before.values.indices.filter { before.values[$0] != after.values[$0] }
            let changes = changed.compactMap { listChange(slot, .string(after.keys[$0]), before.values[$0], after.values[$0]) }
            if changes.count == changed.count { return changes }
        }
        return [.list([.int(0), .int(slot), new])]
    }

    private static func listChange(_ slot: Int, _ field: Value, _ old: Value, _ new: Value) -> Value? {
        guard case let .list(before) = old, case let .list(after) = new else { return nil }
        return .list([.int(7), .int(slot), field, .null, .list(splices(before, after))])
    }

    private static func splices(_ old: [Value], _ new: [Value]) -> [Value] {
        func splice(_ at: Int, _ count: Int, _ rows: ArraySlice<Value>) -> Value { .list([.int(5), .int(at), .int(count), .list(Array(rows))]) }
        guard old.count != new.count else { return new.indices.filter { old[$0] != new[$0] }.map { splice($0, 1, new[$0 ... $0]) } }
        let shared = min(old.count, new.count)
        let start = (0 ..< shared).first { old[$0] != new[$0] } ?? shared
        var end = 0
        while end < shared - start, old[old.count - 1 - end] == new[new.count - 1 - end] { end += 1 }
        return [splice(start, old.count - start - end, new[start ..< new.count - end])]
    }

    private func step(_ events: [Value], _ scrolls: [Value]) -> Bool {
        guard let page, let surface else { return false }
        if let session = view.runtime.pageSession as? LoomRustSession { return session.render(surfaceValues(surface), scrolls) }
        let packet = LoomRustPacket(.list([.list(surfaceValues(surface)), .list([]), .list(events), .list(scrolls)]), compact: true)
        return LoomRustAdvance(page.id, packet.bytes, packet.bytes.count).state == 0
    }

    private func readMotion() -> [Scroll]? {
        guard let page, let bytes = LoomRustHandle.bytes(LoomRustMotion(page.id)) else { return nil }
        var reader = LoomRustReader(bytes)
        guard let moving = reader.byte(), let due = reader.double() else { return nil }
        (isMoving, hasBusy, deadline) = (moving & 1 != 0, moving & 2 != 0, due)
        var scrolls: [Scroll] = []
        while !reader.isAtEnd {
            guard let instance = reader.count(), let node = reader.integer(4) else { return nil }
            if instance == UInt32.max {
                guard !scrolls.isEmpty, let index = reader.count(), let place = reader.double() else { return nil }
                scrolls[scrolls.count - 1].row = Row(node: Int32(truncatingIfNeeded: node), index: index, place: place)
                continue
            }
            guard let x = reader.double(), let y = reader.double(), let cw = reader.double(), let ch = reader.double(), let fw = reader.double(), let fh = reader.double() else { return nil }
            scrolls.append(Scroll(instance: instance, node: Int32(truncatingIfNeeded: node), offset: CGPoint(x: x, y: y), content: CGSize(width: cw, height: ch), size: CGSize(width: fw, height: fh)))
        }
        return scrolls
    }

    private func scrollElements() -> [Int32: [Element]] {
        var elements: [Int32: [Element]] = [:]
        func visit(_ element: Element) {
            if element.kind.isScroll { elements[element.node, default: []].append(element) }
            let node = Int(element.node)
            guard !scrollBranches.indices.contains(node) || scrollBranches[node] else { return }
            element.children.forEach(visit)
        }
        visit(view.runtime.root)
        return elements
    }

    static func scrollBranches(_ nodes: [Node]) -> [Bool] {
        var known = [Bool?](repeating: nil, count: nodes.count)
        func holds(_ index: Int32) -> Bool {
            guard nodes.indices.contains(Int(index)) else { return true }
            let node = nodes[Int(index)]
            if let known = known[Int(index)] { return known }
            let found = node.children.reduce(false) { holds($1) || nodes.indices.contains(Int($1)) && nodes[Int($1)].kind.isScroll || $0 }
            known[Int(index)] = found
            return found
        }
        return nodes.indices.map { holds(Int32($0)) }
    }

    private func elements(_ isWanted: (Element) -> Bool) -> [Int32: [Element]] {
        var elements: [Int32: [Element]] = [:]
        if isWanted(view.runtime.root) { elements[view.runtime.root.node] = [view.runtime.root] }
        view.runtime.root.forEachDescendant { if isWanted($0) { elements[$0.node, default: []].append($0) } }
        return elements
    }

    private func remeasureMedia() {
        medias = nil
        guard !measured.isEmpty else { return }
        measured = measured.filter { $0.value.element != nil }
        guard measured.values.contains(where: { $0.element?.frame.width == $0.size.width && $0.element?.frame.height != $0.size.height }) else { return }
        measured.removeAll(); resources += 1
    }

    private func distances(_ elements: inout [Int32: [Element]]?, adoptOffset: Bool = false) -> [Value]? {
        guard let scrolls = readMotion() else { return nil }
        if adoptOffset, lostScroll(from: places, to: scrolls) {
            view.wakeSwiftLayout()
            elements = nil
        }
        places = []
        guard !scrolls.isEmpty else { return [] }
        var known = elements ?? scrollElements()
        if adoptOffset {
            var counts: [Int32: Int] = [:]
            if scrolls.contains(where: { let i = counts[$0.node, default: 0]; counts[$0.node] = i + 1; return i >= (known[$0.node]?.count ?? 0) }) {
                view.wakeSwiftLayout()
                known = scrollElements()
            }
        }
        elements = known
        var seen: [Int32: Int] = [:], result: [Value] = []
        let deferred = view.rustDeferredLayout
        for scroll in scrolls {
            let index = seen[scroll.node, default: 0]
            seen[scroll.node] = index + 1
            guard let same = known[scroll.node], index < same.count else { continue }
            let element = same[index]
            if adoptOffset {
                element.adoptRustScroll(content: scroll.content, size: scroll.size, offset: scroll.offset)
                places.append(Place(element: element, rows: nil, instance: scroll.instance, offset: scroll.offset, row: scroll.row, count: 0))
            } else {
                let lists = deferred ? [] : (scroll.row.map { row in view.runtime.lazyForEaches.filter { $0.node == row.node && $0.verticalListPlace?.scroll === element } } ?? [])
                let place = Place(element: element, rows: lists.count == 1 ? lists[0] : nil, instance: scroll.instance, offset: scroll.offset, row: scroll.row, count: lists.first?.rowCount ?? 0)
                places.append(place)
                if let request = place.request(deferred: deferred) { result.append(request) }
            }
        }
        return result
    }

    private func lostScroll(from places: [Place], to scrolls: [Scroll]) -> Bool {
        var left: [Int32: Int] = [:]
        for place in places { if let element = place.element, element.rendered { left[element.node, default: 0] += 1 } }
        for scroll in scrolls { left[scroll.node]? -= 1 }
        guard left.contains(where: { $0.value > 0 }) else { return false }
        return places.contains { place in
            guard let element = place.element, left[element.node, default: 0] > 0 else { return false }
            return element.kind == .scroll || element === view.paging.pager
        }
    }

    func alignSwiftScrolls() -> Bool {
        guard isLive else { return false }
        var moved = false
        for var place in places {
            guard let element = place.element, element.rendered else { continue }
            place.rows = place.row.flatMap { row in view.runtime.lazyForEaches.first { $0.node == row.node && $0.verticalListPlace?.scroll === element } }
            for _ in 0 ..< 4 {
                guard let distance = place.distance(deferred: false) else { break }
                let target = element.clampedScrollOffset(element.scrollPosition - distance + (slid == place.instance ? shown : 0))
                if abs(element.scrollPosition - target) <= 0.01 { break }
                element.settleScroll(at: target)
                element.touchToRoot()
                moved = true
                view.settleLazyRowsForRustWake()
            }
        }
        return moved
    }

    func adopt(_ overlay: CALayer, frame: CGRect) {
        let glass = drawn.values.lazy.filter { $0.renderer.glassFactory != nil }.compactMap { $0.layer.superlayer }.first { shown in
            let placed = shown.convert(shown.bounds, to: root)
            return abs(placed.minX - frame.minX) < 1 && abs(placed.minY - frame.minY) < 1 && abs(placed.width - frame.width) < 1 && abs(placed.height - frame.height) < 1
        }
        let parent = glass?.superlayer ?? root
        if let glass { parent.insertSublayer(overlay, above: glass) } else { parent.insertSublayer(overlay, at: 0) }
        overlay.frame = parent.convert(frame, from: root)
        adopted = overlay
    }

    func fill(_ element: Element, with color: CGColor?, duration: Double) {
        guard isLive, color != nil || fills[ObjectIdentifier(element)] != nil else { return }
        let fill = fills[ObjectIdentifier(element)] ?? Fill(element: element), layer = fill.layer
        if color == nil { fills[ObjectIdentifier(element)] = nil } else { fills[ObjectIdentifier(element)] = fill }
        let fade = CABasicAnimation(keyPath: "backgroundColor"), none = (color ?? layer.backgroundColor)?.copy(alpha: 0)
        (fade.fromValue, fade.duration) = (layer.presentation()?.backgroundColor ?? none, max(duration, 0.001))
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        if color == nil { CATransaction.setCompletionBlock { layer.removeFromSuperlayer() } } else if layer.superlayer == nil { place(fill) }
        layer.backgroundColor = color ?? none
        layer.add(fade, forKey: "loom.fill")
    }

    func rippleHost(of element: Element) -> CALayer? {
        guard isLive else { return nil }
        let host = Fill(element: element)
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        dropFadedRipples()
        place(host)
        guard host.layer.superlayer != nil else { return nil }
        ripples.append(host)
        return host.layer
    }

    private func dropFadedRipples() {
        ripples.removeAll { host in
            guard host.element == nil || host.layer.sublayers?.isEmpty != false else { return false }
            host.layer.removeFromSuperlayer()
            return true
        }
    }

    private func place(_ fill: Fill) {
        if let element = fill.element, let color = fills[ObjectIdentifier(element)]?.layer, color !== fill.layer, let space = color.superlayer {
            space.insertSublayer(fill.layer, above: color)
            fill.layer.frame = color.frame
            fill.layer.cornerRadius = color.cornerRadius
            if #available(macOS 10.15, *) { fill.layer.cornerCurve = color.cornerCurve }
            fill.anchor = (color, .zero)
            return
        }
        guard let element = fill.element, let shown = layers(of: [element])[ObjectIdentifier(element)], let first = shown.first, let space = first.superlayer else { return }
        let layer = fill.layer, frame = view.rect(of: element), inner = first.convert(frame, from: view.content), holds = shown.count == 1 && first.sublayers?.isEmpty == false && first.bounds.insetBy(dx: -1, dy: -1).contains(inner)
        if holds { first.insertSublayer(layer, at: 0) } else if (view.renderer.theme.colorOrNil(element.style.background)?.alpha ?? 0) > 0 { space.insertSublayer(layer, above: first) } else { space.insertSublayer(layer, below: first) }
        layer.frame = holds ? inner : space.convert(frame, from: view.content)
        layer.cornerRadius = min(element.style.cornerRadius, layer.bounds.height / 2)
        if #available(macOS 10.15, *) { layer.cornerCurve = .continuous }
        fill.anchor = holds ? nil : (first, CGPoint(x: layer.position.x - first.position.x, y: layer.position.y - first.position.y))
        if selectionMark.superlayer === space { selectionMark.removeFromSuperlayer(); showSelection() }
    }

    private func placeFills() {
        guard !fills.isEmpty || !ripples.isEmpty else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        for (key, fill) in fills where fill.element == nil { fill.layer.removeFromSuperlayer(); fills[key] = nil }
        dropFadedRipples()
        for fill in Array(fills.values) + ripples {
            guard let space = fill.layer.superlayer, let (anchor, offset) = fill.anchor, anchor.superlayer === space else { place(fill); continue }
            fill.layer.position = CGPoint(x: anchor.position.x + offset.x, y: anchor.position.y + offset.y)
        }
    }

    func place(of field: Element) -> CALayer? {
        if let place = placedFields.object(forKey: field), isShown(place) { return place }
        guard isLive else { return nil }
        looseFields.add(field)
        return nil
    }

    private func isShown(_ layer: CALayer) -> Bool {
        var top = layer, own: CALayer = root
        while let next = top.superlayer { top = next }
        while let next = own.superlayer { own = next }
        return top === own
    }

    private func placeFields(_ fields: [Element]? = nil, inRust: Bool) {
        let places = inRust ? fieldPlaces.allObjects.filter { (fields == nil || $0.sublayers?.isEmpty != false) && isShown($0) } : []
        looseFields.removeAllObjects()
        guard !inRust || !places.isEmpty else { return }
        for element in fields ?? Array(elements({ $0.kind.isInkedField || $0.kind == .scene3D }).values.joined()) {
            guard let own = element.renderObject as? CALayer else { continue }
            let control = view.natives[ObjectIdentifier(element)], inked = own as? LoomInkedField
            guard control != nil || inked != nil || element.kind == .scene3D else { continue }
            let frame = own.convert(own.bounds, to: view.content), last = placedFields.object(forKey: element)
            let found = places.filter { place in
                let shown = place.convert(place.bounds, to: root)
                return abs(shown.minX - frame.minX) < 1 && abs(shown.minY - frame.minY) < 1 && abs(shown.width - frame.width) < 1 && abs(shown.height - frame.height) < 1
            }
            guard let place = !inRust ? own : found.first(where: { $0 === last }) ?? found.first else { continue }
            if inRust { placedFields.setObject(place, forKey: element) } else { placedFields.removeObject(forKey: element) }
            inked?.inkPlace = inRust ? place : nil
            let host = control?.view.superview ?? view
            (control as? LoomSearchFieldControl)?.search.attach(to: place, in: host)
            (control as? LoomTokenFieldControl)?.field.attach(to: place, in: host)
            if element.kind == .scene3D { view.plugins.forEach { $0.didPlace(element) } }
        }
    }

    private func attach() {
        guard let layer = view.content.superlayer else { return }
        if let raised = view.raisedView, let plane = raised.content.superlayer {
            if display.upperRoot.superlayer !== plane { plane.insertSublayer(display.upperRoot, above: raised.content) }
        } else if display.upperRoot.superlayer !== layer { layer.addSublayer(display.upperRoot) }
        guard root.superlayer !== layer else { return }
        layer.insertSublayer(root, above: view.content)
        display.lowerRoot.actions = root.actions
        display.upperRoot.actions = root.actions
        display.upperRoot.masksToBounds = true
        display.lowerRoot.masksToBounds = true
        display.lowerRoot.zPosition = LoomView.belowPlaneZ
        layer.insertSublayer(display.lowerRoot, at: 0)
    }

    private func sendRoutes(_ page: UInt64) {
        routesChanged = false
        let routes = view.presentationRoutes.values.compactMap { route in route.element.flatMap { element in route.host.map { (element, $0) } } }
        guard !routes.isEmpty || !hosted.isEmpty else { return }
        var found: [(element: Element, host: LoomPresentationHost)] = []
        if !routes.isEmpty {
            forEachName(where: { element in routes.contains { $0.0 === element } }) { element, name in
                display.route(page: page, index: UInt(found.count), node: UInt32(bitPattern: element.node), ordinal: name)
                found.append(contentsOf: routes.filter { $0.0 === element })
            }
        }
        display.route(page: page, index: UInt(found.count), node: .max, ordinal: 0)
        for index in found.count ..< max(found.count, hosted.count) { detachRoute(index) }
        hosted = found.map { Hosted(host: $0.host, origin: $0.element.layoutFrameInRoot.origin) }
    }

    func pinnedLayer(of element: Element) -> CALayer? { pinnedLayers[ObjectIdentifier(element)] }

    func layers(of rows: [Element]) -> [ObjectIdentifier: [CALayer]] {
        guard isLive, let page, !rows.isEmpty else { return [:] }
        flushPendingSync()
        let wanted = Set(rows.map(ObjectIdentifier.init))
        var layers: [ObjectIdentifier: [CALayer]] = [:]
        forEachName(where: { wanted.contains(ObjectIdentifier($0)) }) { element, name in
            layers[ObjectIdentifier(element)] = display.layers(page: page.id, node: UInt32(bitPattern: element.node), ordinal: name)
        }
        return layers
    }

    private func flyScrolls() {
        if !flying.isEmpty {
            flying.removeAll { flight in
                guard flight.content.animation(forKey: flight.key) == nil else { return false }
                flight.layers.forEach { $0.removeAnimation(forKey: flight.key) }
                return true
            }
        }
        guard isLive, let page else { return }
        for place in places {
            guard let scroll = place.element?.renderObject as? ScrollLayer, scroll.activeNavigation != nil else { continue }
            let layers = display.layers(page: page.id, node: .max, ordinal: UInt32(place.instance))
            for key in scroll.content.animationKeys() ?? [] where key.hasPrefix(ScrollLayer.residualPrefix) {
                guard let flight = scroll.content.animation(forKey: key) as? CABasicAnimation else { continue }
                for layer in layers where layer.animation(forKey: key) == nil { layer.add(flight, forKey: key) }
                flying.removeAll { $0.key == key && $0.content === scroll.content }
                flying.append((key, scroll.content, layers))
            }
        }
    }

    private func forEachName(where isWanted: (Element) -> Bool, _ body: (Element, UInt32) -> Void) {
        let wanted = Set(elements(isWanted).keys)
        guard !wanted.isEmpty else { return }
        var seen: [UInt64: UInt32] = [:]
        func visit(_ element: Element, _ outer: UInt32) {
            let row = outer != 0 ? outer : element.parent?.kind == .forEach ? UInt32(truncatingIfNeeded: (element.locals.last?.asInt ?? -1) + 1) : 0
            if wanted.contains(element.node) {
                let name = row << 12, key = UInt64(UInt32(bitPattern: element.node)) << 32 | UInt64(name)
                let place = seen[key, default: 0]
                seen[key] = place + 1
                if isWanted(element) { body(element, name | place & 4095) }
            }
            element.children.forEach { visit($0, row) }
        }
        visit(view.runtime.root, 0)
    }

    private func showPinned() {
        pinnedLayers = [:]
        guard let pins = view.plugin(LoomRowPins.self) else { return }
        forEachName(where: { $0.style.rowPin != .null }) { element, name in
            let layer = display.pinnedLayer(node: UInt32(bitPattern: element.node), ordinal: name)
            pinnedLayers[ObjectIdentifier(element)] = layer
            layer?.transform = pins.transform(for: element) ?? CATransform3DIdentity
        }
    }

    func spokenRows() -> [(Element, Int, LoomAccessibilityInfo)]? {
        guard isLive, let page, let data = try? loom_access_tree(page.id, view.readsSensitive).bytes() else { return nil }
        var reader = LoomRustReader(data), elements: [UInt64: Element] = [:], rows: [(Element, Int, LoomAccessibilityInfo)] = []
        guard let count = reader.count() else { return nil }
        forEachName(where: { _ in true }) { element, name in
            elements[UInt64(UInt32(bitPattern: element.node)) << 32 | UInt64(name)] = element
        }
        for _ in 0..<count {
            guard let node = reader.integer(4), let ordinal = reader.integer(4), let element = elements[node << 32 | ordinal],
                  let parent = reader.count(), let role = reader.byte().flatMap(LoomAccessibilityRole.init(rawValue:)),
                  let enabled = reader.byte(), let help = reader.text(), let label = reader.text(), let type = reader.byte() else { return nil }
            let value: LoomAccessibilityValue?
            switch type {
            case 0: value = nil
            case 1: value = reader.text().map(LoomAccessibilityValue.text)
            case 2: value = reader.double().map(LoomAccessibilityValue.number)
            case 3, 4: value = .state(type == 4)
            default: return nil
            }
            rows.append((element, parent, .init(role: role, label: label, value: value, help: help.isEmpty ? nil : help, enabled: enabled != 0)))
        }
        return reader.isAtEnd ? rows : nil
    }

    func displayedText() -> [ObjectIdentifier: CALayer]? {
        guard isLive, let page else { return nil }
        flushPendingSync()
        var layers: [ObjectIdentifier: CALayer] = [:]
        forEachName(where: { $0.kind == .text }) { element, name in
            layers[ObjectIdentifier(element)] = display.letters(page: page.id, node: UInt32(bitPattern: element.node), ordinal: name)
        }
        return layers
    }

    func showSelection() {
        var found: CALayer?
        if isLive, let page, let element = view.activeTextSelection?.element {
            forEachName(where: { $0 === element }) { element, name in
                found = display.letters(page: page.id, node: UInt32(bitPattern: element.node), ordinal: name)
            }
        }
        guard let letters = found, let parent = letters.superlayer, let (element, range) = view.activeTextSelection, let box = view.textBox(element), let path = box.selectionPath(range) else {
            selectionMark.removeFromSuperlayer()
            return
        }
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: letters.bounds.size), inset: Insets(), align: element.style.textAlign)
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        let content = letters.sublayers?.last { $0 !== selectionMark }, plane = content == nil ? parent : letters
        selectionMark.position = content == nil ? CGPoint(x: letters.position.x + origin.x, y: letters.position.y + origin.y) : origin
        selectionMark.contentsScale = view.renderer.scale
        selectionMark.path = path
        selectionMark.fillColor = view.selectionColor(for: element)
        if selectionMark.superlayer !== plane { plane.insertSublayer(selectionMark, below: content ?? letters) }
        let moves = (content == nil ? letters.animationKeys() ?? [] : []).filter { (letters.animation(forKey: $0) as? CAPropertyAnimation)?.isAdditive == true }
        for key in selectionMark.animationKeys() ?? [] where !moves.contains(key) { selectionMark.removeAnimation(forKey: key) }
        for key in moves where selectionMark.animation(forKey: key) == nil { letters.animation(forKey: key).map { selectionMark.add($0, forKey: key) } }
    }

    private func detachRoute(_ index: Int) {
        for isForeground in [false, true] { display.root(route: UInt(index), isForeground: isForeground).removeFromSuperlayer() }
        hosted[index].host?.shownBySwift.forEach { $0.opacity = $0.opacityInSwift }
    }

    private func showRoutes() {
        for (index, route) in hosted.enumerated() {
            guard let host = route.host, let layer = host.layer else { continue }
            let shown = host.shownBySwift
            for isForeground in [false, true] {
                let root = display.root(route: UInt(index), isForeground: isForeground)
                if root.superlayer !== layer {
                    if let last = shown.last(where: { $0 !== host.loadedForeground }) { layer.insertSublayer(root, above: last) } else { layer.insertSublayer(root, at: 0) }
                }
                root.position = CGPoint(x: -route.origin.x, y: -route.origin.y)
                root.zPosition = isForeground ? 1 : 0
            }
            shown.forEach { $0.opacity = 0 }
        }
    }

    private func fail(_ stage: String, _ detail: String?) {
        LoomRustFallbacks.note(view.runtime.document.rustSignature, stage: stage, reason: detail ?? "unknown")
        hasFailed = true; stop(); view.restRows(false)
    }

    func stop() {
        placeFields(inRust: false)
        pageAudio?.endPageAudio()
        displaySession = nil; page = nil; isLive = false; view.runtime.setRustSync(false); hosted.indices.forEach(detachRoute); hosted = []
        root.removeFromSuperlayer(); display.lowerRoot.removeFromSuperlayer(); display.upperRoot.removeFromSuperlayer()
        paintSwift(opacity: 1)
        if observing, let commitObserver { observing = false; CFRunLoopRemoveObserver(CFRunLoopGetMain(), commitObserver, .commonModes) }
        stopFrames?(); stopFrames = nil
        drawn.values.forEach(clear); drawn.removeAll()
        returnHostedLayers()
        showSelection()
        view.placeFocusRing()
    }

    private func returnHostedLayers() {
        guard view.renderer.hostedLayers != nil else { return }
        for element in elements({ $0.kind == .media }).values.joined() {
            guard let own = element.renderObject as? LoomLayer, let hosted = own.hosted?.layer, hosted.superlayer !== own else { continue }
            own.insertSublayer(hosted, at: 0)
        }
    }

    private func clear(_ old: Drawn) {
        if let group = (old.layer as? LoomLayer)?.surface?.glassGroup { old.renderer.recycleGlassGroup(group); return }
        guard old.renderer.glassFactory != nil, let empty = Element.detachedGlass([LoomElementRow(kind: .zstack, properties: [])]) else { return }
        old.renderer.render(empty, removed: [old.element], animation: 0, rootFrame: .zero)
    }

    private func forgetRemoved() {
        guard !drawn.isEmpty else { return }
        for (id, old) in drawn {
            if old.layer.superlayer == nil { clear(old); drawn[id] = nil; continue }
            guard let layer = old.layer as? LoomLayer, let group = layer.surface?.glassGroup else { continue }
            let members = layer.sublayers?.last?.sublayers?.compactMap { $0.rustGlassLayer?.surface?.hostedGlass } ?? []
            old.renderer.reconcileGlassMembers(group, members)
            group.membershipDirty = false
            old.renderer.mountBlendingGlassTier(layer)
            old.renderer.placeGlassGroups()
        }
    }

    func flushPendingSync() { if let waiting { show(waiting.reason, swift: waiting.swift) } }

    func sync(_ reason: LoomRustTimes.Reason, swift: Double = 0) {
        guard !isWorking, Thread.isMainThread else { return }
        if isLive, reason != .open, reason != .theme, root.superlayer != nil, view.window != nil {
            if waiting == nil { showAfterCommit() }
            waiting = (reason, swift + (waiting?.swift ?? 0))
            root.setNeedsLayout()
        } else if isLive, reason == .update || reason == .motion, view.window == nil {
            waiting = (reason, swift + (waiting?.swift ?? 0))
        } else {
            show(reason, swift: swift)
        }
    }

    func showRoutesAgain() {
        guard isLive else { return }
        routesChanged = true
        let kept = Set(view.presentationRoutes.values.compactMap { $0.host.map(ObjectIdentifier.init) })
        let hasLanded = hosted.contains { route in route.host.map { !kept.contains(ObjectIdentifier($0)) } ?? true }
        if hasLanded, !isWorking, Thread.isMainThread, view.window != nil { show(.update, swift: 0) } else { sync(.update) }
    }

    func enterWindow() {
        guard let waiting else { return }
        self.waiting = nil
        sync(waiting.reason, swift: waiting.swift)
    }

    private func showAfterCommit() {
        let observer = commitObserver ?? CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity([.beforeWaiting, .exit]).rawValue, true, 2_000_001) { [weak self] _, _ in self?.flushPendingSync() }
        commitObserver = observer
        if let observer, !observing { observing = true; CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes) }
    }

    #if DEBUG
    private static let logsRows = ProcessInfo.processInfo.environment["TG_RUST_UI_LOG"] != nil
    private var emptyRows = Set<UInt64>()
    #endif
    private func show(_ reason: LoomRustTimes.Reason, swift: Double) {
        guard !isWorking, !view.bounds.isEmpty else { return }
        waiting = nil
        if observing, let commitObserver { observing = false; CFRunLoopRemoveObserver(CFRunLoopGetMain(), commitObserver, .commonModes) }
        isWorking = true
        defer {
            isWorking = false
            if let page, let physics = view.plugins.first(where: { $0 is LoomPage2D }) as? LoomPage2D, physics.usesPageScene,
               !physics.pagePhysicsEvents.isEmpty, case let .list(notes) = sceneCall("p2d.events", physics.pagePhysicsEvents, false) {
                for note in notes where self.page === page {
                    guard case let .list(args) = note, case let .string(name)? = args.first else { continue }
                    _ = view.handle(name, Array(args.dropFirst()))
                }
            }
            if sceneTick > 0 { let dt = sceneTick; sceneTick = 0; view.handleTick(dt) }
        }
        let opened = page != nil, start = CACurrentMediaTime()
        LoomMacDisplay.performFrame { TextRasterizer.shared.beginSync(); self.present(); self.flyScrolls(); self.placeFills(); self.showSelection(); self.view.placeFocusRing(); TextRasterizer.shared.endSync() }
        if !pendingTextRasters.isEmpty { pendingTextRasters.forEach { $0() }; pendingTextRasters.removeAll() }
        let spent = (CACurrentMediaTime() - start) * 1000
        LoomRustTimes.spent += spent
        if isLive, view.rustDeferredLayout, view.runtime.hasBusy { view.syncBusyAnnouncement() }
        if isLive { LoomRustTimes.note(view.runtime.document, opened ? reason : .open, swift: swift, rust: spent) }
        #if DEBUG
        let runtime = view.runtime
        guard Self.logsRows, isLive, runtime.hasLazyRowResources, !isMoving, deadline > frameTime + 1.0 / 30, let page, let host = view.layer else { return }
        var gaps = Set<UInt64>()
        for list in runtime.lazyForEaches where !list.isLazyGrid && runtime.hasLazyRowResources(for: list) {
            guard let (scroll, top) = list.verticalListPlace, let rows = list.lazyRows, !rows.isEmpty, list.rowOffsets.count == rows.count else { continue }
            let area = view.rect(of: scroll), offset = scroll.scrollPosition - scroll.overscroll - top
            let first = list.row(before: offset), node = UInt32(bitPattern: list.node)
            for i in first ..< max(first, list.rowOffsets.prefixEnd { $0 < offset + area.height }) where list.rowHeightList.indices.contains(i) {
                let box = CGRect(x: area.minX, y: area.minY + list.rowOffsets[i] - offset, width: area.width, height: list.rowHeightList[i])
                guard !box.isEmpty, area.contains(box), view.bounds.contains(box) else { continue }
                func paints(_ layer: CALayer) -> Bool {
                    guard !layer.isHidden, layer.opacity > 0.01 else { return false }
                    if layer.contents != nil || (layer.backgroundColor?.alpha ?? 0) > 0 || layer is CAShapeLayer || layer is CAGradientLayer,
                       box.intersects(layer.convert(layer.bounds, to: host)) { return true }
                    return layer.sublayers?.contains(where: paints) == true
                }
                let ordinal = UInt32(truncatingIfNeeded: i + 1) << 12, layers = display.layers(page: page.id, node: node, ordinal: ordinal)
                let visible = layers.filter { sequence(first: $0, next: \.superlayer).allSatisfy { !$0.isHidden && $0.opacity > 0.01 } && isShown($0) }
                guard !visible.contains(where: paints) else { continue }
                let id = UInt64(node) << 32 | UInt64(ordinal)
                gaps.insert(id)
                guard !emptyRows.contains(id) else { continue }
                let kind: String
                switch rows[i].flatMap(runtime.rowKey(of:)) { case .int?: kind = "int"; case .string?: kind = "string"; case nil: kind = "none"; default: kind = "other" }
                let why = rows[i] == nil ? "unrealized" : layers.isEmpty ? "no layers" : visible.isEmpty ? "hidden" : "no paint in bounds"
                LoomRustFallbacks.write("empty-row", runtime.document.rustSignature, "key=\(kind) node=\(node) row=\(i)", why)
            }
        }
        emptyRows = gaps
        #endif
    }

    private func onlyScrolls(_ nextSurface: Surface) -> Bool {
        guard isLive, !routesChanged, !view.runtime.document.hasScrollPaths, nextSurface == surface else { return false }
        var moved: (instance: Int, distance: CGFloat)?
        let deferred = view.rustDeferredLayout
        for place in places {
            if !deferred, place.row != nil, place.rows == nil { return false }
            guard let distance = place.distance(deferred: deferred) else { return false }
            guard abs(distance) > 0.01 else { continue }
            guard moved == nil, place.element?.kind == .scroll else { return false }
            moved = (place.instance, place.bounce == 0 ? distance : rounded(distance))
        }
        let distance = moved?.distance ?? 0, instance = moved?.instance ?? slid
        if let instance, distance != shown {
            guard slide(instance, by: distance) else { return false }
            (slid, shown) = (instance, distance)
        }
        guard isMoving || (deadline.isFinite && deadline <= frameTime) else { return true }
        self.surface = nextSurface
        guard step([], []), let page, readMotion() != nil else { return false }
        switch display.present(page: page.id, scale: view.renderer.scale) {
        case .fallback: return false
        case .changed:
            if let instance, distance != 0, !slide(instance, by: distance) { return false }
            forgetRemoved()
        default: break
        }
        schedule(); return true
    }

    private func rounded(_ distance: CGFloat) -> CGFloat { (distance * view.renderer.scale).rounded() / view.renderer.scale }

    private func showBounce() {
        guard let place = places.first(where: { abs($0.bounce) > 0.01 }), slide(place.instance, by: rounded(place.bounce)) else { return }
        (slid, shown) = (place.instance, rounded(place.bounce))
    }

    private func slide(_ instance: Int, by distance: CGFloat) -> Bool { page.map { display.slide(page: $0.id, scroll: UInt32(instance), distance: Double(distance), scale: view.renderer.scale) } ?? false }
    private func answer(_ request: [Value], geometry: Bool = false) -> LoomRustReader? {
        guard isLive, !isWorking, Self.isOn, view.rustDeferredLayout, !view.runtime.hasPendingChanges else { return nil }
        flushPendingSync()
        guard isLive, let page, !geometry || shown == 0 else { return nil }
        let bytes = LoomRustPacket(.list(request)).bytes
        guard let result = try? loom_page_observe(page.id, bytes, bytes.count).bytes() else { return nil }
        return LoomRustReader(result)
    }

    struct Tap {
        let identity: UInt64, element: Element, point: CGPoint, local: CGPoint
    }

    private var simpleTaps = false, simpleText = false

    private static func supportsTap(_ node: Node) -> Bool {
        switch node.kind {
        case .scroll, .list, .forEach, .vstack, .hstack, .zstack, .text, .rect, .spacer, .image: break
        default: return false
        }
        return node.props.allSatisfy { property in
            if case .action = property.value { return property.key == .onTap }
            switch property.key {
            case .selectable, .onLink, .spans, .ripple, .pressColor, .hoverColor, .pressOpacity, .pressScale, .backdrop, .tapOnPress, .reveal, .busy: return false
            default: return true
            }
        }
    }

    func tap(at point: CGPoint) -> Tap? {
        let projected = view.projectedPoint(fromView: point)
        guard simpleTaps, var reader = answer([.string("tap"), .double(projected.x), .double(projected.y)], geometry: true),
              let identity = reader.integer(8), let index = reader.count(), view.runtime.document.nodes.indices.contains(index),
              let lx = reader.double(), let ly = reader.double(), let frame = reader.rect(), let locals = reader.values(), let row = reader.rows()?.first,
              case let .action(action) = view.runtime.document.nodes[index].props.last(where: { $0.key == .onTap })?.value else { return nil }
        let element = Element.tapTarget(row, node: Int32(index), locals: locals, action: action, frame: frame)
        return Tap(identity: identity, element: element, point: point, local: CGPoint(x: lx, y: ly))
    }

    func hasControl(at point: CGPoint) -> Bool? {
        guard var reader = answer([.string("control"), .double(point.x), .double(point.y)], geometry: true) else { return nil }
        return reader.byte().map { $0 != 0 }
    }

    private var spokenItems: [UInt64: LoomRustSpokenItem] = [:]
    private var spokenScroll: LoomAccessibilityElement?

    func spokenList() -> LoomAccessibilityElement? {
        guard isLive, view.rustDeferredLayout, simpleTaps, view.runtime.root.kind == .scroll, view.runtime.root.style.accessibilityRole.isEmpty,
              view.runtime.lazyForEaches.count == 1, places.count == 1, view.accessibilityRowProxyPolicy == nil,
              let rows = visibleRows(in: view.runtime.root), !rows.range.isEmpty,
              var reader = answer([.string("read")], geometry: true) else { return nil }
        let scroll = spokenScroll ?? LoomAccessibilityElement()
        var items: [LoomRustSpokenItem] = [], kept: [UInt64: LoomRustSpokenItem] = [:]
        items.reserveCapacity(rows.range.count)
        while !reader.isAtEnd {
            guard let identity = reader.integer(8), let role = reader.byte(), let enabled = reader.byte(),
                  let label = reader.text(), let help = reader.text(), let frame = reader.rect() else { return nil }
            guard frame.intersects(view.bounds) else { continue }
            let item = spokenItems[identity] ?? LoomRustSpokenItem()
            item.view = view
            item.identity = identity
            item.frame = frame
            item.setAccessibilityParent(scroll)
            item.setAccessibilityRole(role == 1 ? .button : .staticText)
            item.setAccessibilityLabel(label)
            item.setAccessibilityHelp(help.isEmpty ? nil : help)
            item.setAccessibilityEnabled(enabled != 0)
            kept[identity] = item
            items.append(item)
        }
        guard !items.isEmpty else { return nil }
        for (id, old) in spokenItems where kept[id] == nil { old.view = nil }
        spokenItems = kept
        spokenScroll = scroll
        scroll.scrollArea = true
        scroll.groupChildren = items
        return scroll.adopted(by: view, view.runtime.root, parent: view)
    }

    private static func supportsText(_ node: Node) -> Bool {
        switch node.kind {
        case .text, .vstack, .hstack, .zstack, .spacer, .rect: break
        default: return false
        }
        return !node.props.contains { [.secretField, .spans, .mask, .clip, .rotation, .scale, .scaleX, .scaleY, .shader, .transform, .keyframes, .roll, .contentTransition].contains($0.key) }
    }

    func text(at point: CGPoint) -> (element: Element, local: CGPoint)? {
        guard simpleText, !view.runtime.hasDeferredRust, !view.runtime.hasPendingChanges,
              var reader = answer([.string("text"), .double(point.x), .double(point.y)], geometry: true),
              let node = reader.count(), let x = reader.double(), let y = reader.double() else { return nil }
        func find(_ e: Element) -> Element? {
            if e.node == node, e.kind == .text { return e }
            for child in e.children { if let text = find(child) { return text } }
            return nil
        }
        return find(view.runtime.root).map { ($0, CGPoint(x: x, y: y)) }
    }

    func findLayers() -> [ObjectIdentifier: CALayer]? {
        guard Self.isOn, isLive, view.rustDeferredLayout, simpleText, !view.runtime.hasDeferredRust, !view.runtime.hasPendingChanges, !isWorking else { return nil }
        flushPendingSync()
        guard isLive, let page else { return nil }
        var layers: [ObjectIdentifier: CALayer] = [:]
        forEachName(where: { $0.kind == .text }) { element, name in
            layers[ObjectIdentifier(element)] = display.letters(page: page.id, node: UInt32(bitPattern: element.node), ordinal: name)
        }
        return layers.isEmpty ? nil : layers
    }

    func frame(of id: String) -> CGRect? {
        guard !id.isEmpty, var reader = answer([.string("frame"), .string(id)], geometry: true) else { return nil }
        return reader.rect()
    }

    func style(of id: String) -> ElementStyle? {
        guard !id.isEmpty, var reader = answer([.string("style"), .string(id)]), let rows = reader.rows() else { return nil }
        return Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: false)?.element.style
    }

    func keyframes(of id: String) -> LoomKeyframes? {
        guard !id.isEmpty, var reader = answer([.string("keyframes"), .string(id)]), let value = reader.value() else { return nil }
        return LoomKeyframes.parse(value)
    }

    func visibleRows(in scroll: Element) -> (node: Int32, range: Range<Int>)? {
        flushPendingSync()
        guard let place = places.first(where: { $0.element === scroll }),
              var reader = answer([.string("rows"), .int(place.instance), .double(slid == place.instance ? shown : 0)]),
              let node = reader.count().flatMap(Int32.init(exactly:)), let start = reader.count(), let end = reader.count(), start <= end else { return nil }
        return (node, start ..< end)
    }

    func firstVisibleRow() -> (node: Int32, index: Int, place: CGFloat)? { places.first?.row.map { ($0.node, $0.index, $0.place - (slid == places.first?.instance ? shown : 0)) } }

    private func settleScrolls(_ elements: inout [Int32: [Element]]?) -> Bool {
        for _ in 0 ..< 10 {
            guard let scrolls = distances(&elements) else { return false }
            if scrolls.isEmpty { return true }
            guard step([], scrolls) else { return false }
        }
        return true
    }

    private func present() {
        let runtime = view.runtime, theme = view.renderer.theme, deferred = view.rustDeferredLayout, current = theme.currentWallpaper
        let next = Opening(document: ObjectIdentifier(runtime), theme: theme.identity, isDark: theme.isDark, locale: runtime.environment?.localized("Language.Name") ?? "", wallpaper: current.mode, wallpaperPhase: current.phase)
        reason = nil; remeasureMedia()
        var elements: [Int32: [Element]]?
        if next != opening {
            let sameDocument = opening?.document == next.document
            opening = next
            guard open() else { return fail("open", reason) }
            if !sameDocument { places = [] }
            if deferred, !sameDocument { guard distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) } }
            else { guard settleScrolls(&elements), !deferred || distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) } }
        } else {
            guard page != nil else { return }
            let nextSurface = currentSurface(), events = runtime.takeRustEvents()
            if events.isEmpty, (runtime.pageSession as? LoomRustSession)?.dirty != true, onlyScrolls(nextSurface) {
                if looseFields.count > 0 { placeFields(looseFields.allObjects, inRust: true) }
                return
            }
            (slid, shown) = (nil, 0)
            self.surface = nextSurface
            if deferred {
                guard step(events, places.compactMap { $0.request(deferred: true) }) else { return fail("step", reason) }
                guard distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) }
            } else {
                guard let moved = events.isEmpty ? distances(&elements) : places.filter(\.isSameList).compactMap({ $0.request(deferred: false) }), step(events, moved) else { return fail("step", reason) }
                guard settleScrolls(&elements) else { return fail("scroll", reason) }
            }
        }
        guard let page else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        attach()
        root.frame = view.content.frame; display.lowerRoot.frame = view.content.frame; display.upperRoot.frame = view.content.frame
        sendRoutes(page.id)
        switch display.present(page: page.id, scale: view.renderer.scale) {
        case .fallback: return fail("draw", display.fallbackReason)
        case .changed: forgetRemoved()
        default: break
        }
        showBounce(); view.plugin(LoomTabGroupPlugin.self)?.show(in: self); showRoutes(); showPinned(); placeFields(inRust: true)
        paintSwift(opacity: 0); paintBackground(shown: true)
        if !isLive { LoomRustFallbacks.noteLive(runtime.document.rustSignature) }
        (isLive, hasFailed) = (true, false); view.restRows(true); schedule(); compareLater()
    }

    private func paintSwift(opacity: Float) {
        ([view.content, view.belowView?.content, view.raisedView?.content] + view.scrollRaisedViews.values.map(\.content)).forEach { $0?.opacity = opacity }
    }

    func paintBackground(shown: Bool = false) { if shown || isLive { display.backgroundColor = view.content.backgroundColor } }

    private func compareLater() {
        guard LoomRustCompare.folder != nil, !isTicking || comparison == nil else { return }
        comparison?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.comparison = nil; self?.compare() }
        comparison = work; DispatchQueue.main.asyncAfter(deadline: .now() + 0.8, execute: work)
    }

    private func compare() {
        guard isLive, view.window != nil else { return }
        let name = view.runtime.document.rustSignature, shared = adopted?.isHidden == false ? adopted : nil
        shared?.isHidden = true; placeFields(inRust: false); view.restRows(false)
        defer { shared?.isHidden = false; view.restRows(true) }
        var swift = [view.belowView?.content, view.content, view.raisedView?.content].compactMap { $0 }.map { LoomRustCompare.Piece(layer: $0) }
        var rust = [display.lowerRoot, root, display.upperRoot].map { LoomRustCompare.Piece(layer: $0) }
        for (index, route) in hosted.enumerated() {
            for layer in route.host?.shownBySwift ?? [] {
                swift.append(LoomRustCompare.Piece(layer: layer, origin: CGPoint(x: route.origin.x + layer.frame.minX, y: route.origin.y + layer.frame.minY), opacity: layer.opacityInSwift))
            }
            for isForeground in [false, true] { rust.append(LoomRustCompare.Piece(layer: display.root(route: UInt(index), isForeground: isForeground))) }
        }
        if let difference = LoomRustCompare.difference(swift, rust, scale: view.renderer.scale, page: name, between: { self.placeFields(inRust: true) }) { LoomRustFallbacks.noteCompared(name, difference) }
    }

    func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value {
        guard let page else { return .null }
        let packet = LoomRustPacket(.list([.string(name), .list(args), .bool(action)]), compact: true)
        guard let bytes = LoomRustHandle.bytes(LoomRustSceneCall(page.id, packet.bytes, packet.bytes.count)) else { return .null }
        var reader = LoomRustReader(bytes)
        if name.hasPrefix("audio."), let audio = pageAudio { audio.receiveEffects(&reader); return .bool(true) }
        if action { resources += 1; if !isTicking { sync(.update) } }
        return reader.value() ?? .null
    }

    func scenePointer(_ phase: UInt32, _ point: CGPoint) -> [Value]? {
        guard let page, let bytes = LoomRustHandle.bytes(LoomRustScenePointer(page.id, phase, point.x, point.y)) else { return nil }
        var reader = LoomRustReader(bytes)
        guard let name = reader.text() else { return nil }
        if phase >= 4 {
            guard let args = reader.values() else { return nil }
            if !name.isEmpty { _ = view.handle(name, args) }
            resources += 1
            sync(.update)
            return args
        }
        guard let x = reader.double(), let y = reader.double(), let z = reader.double() else { return nil }
        return [.string(name), .double(x), .double(y), .double(z)]
    }

    private var fixedScene = false
    var sceneTime: Double { page.map { LoomRustSceneClock($0.id, false) } ?? 0 }
    private var sceneTick = 0.0
    private var pageAudio: LoomPageAudio? { view.plugins.first(where: { $0 is LoomPageAudio }) as? LoomPageAudio }
    private var pendingImages: Set<String> = []
    static func refreshSceneImages(_ names: Set<String>) {
        for page in LoomRustSession.pages where !page.pendingImages.isDisjoint(with: names) {
            page.pendingImages.subtract(names)
            page.display.sceneChanged?()
        }
    }

    private func schedule() {
        if view.runtime.document.uses(.scene3d, .physics), let page {
            let active = view.plugins.contains(where: { ($0 as? LoomPage3D)?.usesPageScene == true || ($0 as? LoomPage2D)?.usesPageScene == true })
            if active, view.runtime.hasHandler("tick") { sceneTick = LoomRustSceneClock(page.id, true) }
            fixedScene = active && view.runtime.hasHandler("fixedTick")
            if fixedScene { _ = LoomRustSceneFixed(page.id, 0) }
            _ = readMotion()
        }
        if let page, let audio = pageAudio, audio.usesPageScene,
           let bytes = LoomRustHandle.bytes(LoomRustAudio(page.id, 2)), !bytes.isEmpty,
           let packet = bytes.first == 255 ? LoomRustHandle.bytes(LoomRustAudio(page.id, audio.pageAudioAllowed ? 1 : 0)) : bytes, !packet.isEmpty {
            var reader = LoomRustReader(packet)
            audio.receiveAudio(&reader)
        }
        if isMoving || deadline.isFinite, stopFrames == nil { stopFrames = view.loomFrames(maxFps: 60) { [weak self] _ in self?.tick() } }
        else if !(isMoving || deadline.isFinite), let stop = stopFrames { stopFrames = nil; stop() }
    }

    private func tick() {
        let now = frameTime
        guard isMoving || deadline <= now else { return }
        isTicking = true; defer { isTicking = false }
        if fixedScene, let page {
            while self.page === page {
                let dt = LoomRustSceneFixed(page.id, now)
                guard dt > 0 else { break }
                _ = view.handle("fixedTick", [.double(dt)])
            }
        }
        sync(.motion)
    }
}

private struct Hosted { weak var host: LoomPresentationHost?; let origin: CGPoint }
extension LoomPresentationHost { fileprivate var shownBySwift: [CALayer] { (layer?.sublayers ?? []).filter { $0 === loadedForeground || ($0 as? LoomLayer)?.owner != nil } } }
extension CALayer { fileprivate var opacityInSwift: Float { Float((self as? LoomLayer)?.owner?.style.opacity ?? 1) } }
extension NodeKind { var isInkedField: Bool { [.textField, .searchField, .tokenField, .codeField, .timePicker].contains(self) } }

enum LoomRustTimes {
    enum Reason: String { case open, update, theme, scroll, motion }
    static var spent = 0.0
    private static let path = ProcessInfo.processInfo.environment["TG_RUST_UI_TIMES"], writer = DispatchQueue(label: "loom.rust.times", qos: .utility)
    private static var lines: [(Document, Reason, Double, Double)] = []
    static func note(_ document: Document, _ reason: Reason, swift: Double, rust: Double) {
        guard let path else { return }
        lines.append((document, reason, swift, rust)); guard lines.count == 1 else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            let noted = lines; lines = []
            writer.async {
                guard let file = FileHandle(forWritingAtPath: path) else { return }
                file.seekToEndOfFile(); file.write(Data(noted.map { "\($0.0.rustSignature)\t\($0.1.rawValue)\t\($0.2)\t\($0.3)\n" }.joined().utf8)); file.closeFile()
            }
        }
    }
}

enum LoomRustFallbacks {
    private static var hasNames = false, live = Set<String>(), refused: [String: Int] = [:]
    private static func writeNames(beside path: String) {
        guard !hasNames, let resources = Bundle.main.resourceURL else { return }; hasNames = true
        DispatchQueue.global(qos: .utility).async {
            let files = FileManager.default; var lines = ""
            for bundle in (try? files.contentsOfDirectory(at: resources, includingPropertiesForKeys: nil)) ?? [] where bundle.pathExtension == "bundle" {
                for file in (try? files.contentsOfDirectory(at: bundle.appendingPathComponent("Contents/Resources/Loom"), includingPropertiesForKeys: nil)) ?? [] where file.pathExtension == "loomb" {
                    if let data = try? Data(contentsOf: file), let document = try? Document(data: data) { lines += document.rustSignature + "\t" + file.deletingPathExtension().lastPathComponent + "\n" }
                }
            }
            try? Data(lines.utf8).write(to: URL(fileURLWithPath: path + ".names"))
        }
    }
    #if DEBUG
    static func noteWake(_ document: Document, _ caller: StaticString) {
        if LoomSwiftTrial.enabled { write("wake", document.pageID, String(describing: caller), "layout.deferred") }
        else if getenv("TG_RUST_UI_LOG") != nil { write("wake", document.rustSignature, String(describing: caller), "") }
    }
    #endif
    static func noteLive(_ name: String) { if live.insert(name).inserted { write("live", name, "", "") } }
    static func note(_ name: String, stage: String, reason: String) { let key = [name, stage, reason].joined(separator: "\t"); refused[key, default: 0] += 1; if refused[key] == 1 { write("fallback", name, stage, reason) } }
    static func noteCompared(_ name: String, _ difference: String) { write(difference.isEmpty ? "same" : "differs", name, "pixels", difference) }
    fileprivate static func write(_ state: String, _ name: String, _ stage: String, _ reason: String) {
        if let path = LoomSwiftTrial.write(state, name, stage, reason) { writeNames(beside: path) }
    }
}
