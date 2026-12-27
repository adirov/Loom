import AppKit
import CLoomMacDisplay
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
    private struct PackedKey { let w0: UInt64, w1: UInt64, length: Int32, offset: Int32 }

    private struct ShapeTable {
        var ids: [ObjectIdentifier] = [], keyBase: [Int] = [], totals: [Int] = [], byteBase: [Int] = []
        var keys: [PackedKey] = [], longBytes: [UInt8] = []
        var lastId: ObjectIdentifier?, lastIndex = -1

        mutating func index(for shape: LoomShape) -> (Int, Bool) {
            let id = ObjectIdentifier(shape)
            if id == lastId { return (lastIndex, false) }
            for i in ids.indices where ids[i] == id { lastId = id; lastIndex = i; return (i, false) }
            let base = keys.count, bytesStart = longBytes.count
            var total = 0
            keys.reserveCapacity(base &+ shape.keys.count)
            for key in shape.keys {
                let utf8 = key.utf8, count = utf8.count, length = 4 &+ count, offset = longBytes.count, number = UInt32(count)
                total &+= length
                for shift in stride(from: 0, to: 32, by: 8) { longBytes.append(UInt8(truncatingIfNeeded: number &>> shift)) }
                longBytes.append(contentsOf: utf8)
                var w0: UInt64 = 0, w1: UInt64 = 0
                if length <= 16 {
                    for j in 0 ..< min(length, 8) { w0 |= UInt64(longBytes[offset &+ j]) &<< (UInt64(j) &* 8) }
                    if length > 8 { for j in 8 ..< length { w1 |= UInt64(longBytes[offset &+ j]) &<< (UInt64(j &- 8) &* 8) } }
                }
                keys.append(PackedKey(w0: w0, w1: w1, length: Int32(length), offset: Int32(offset)))
            }
            let index = ids.count
            ids.append(id); keyBase.append(base); totals.append(total); byteBase.append(bytesStart)
            lastId = id; lastIndex = index
            return (index, true)
        }

        @inline(__always)
        func lookup(_ shape: LoomShape, lastId: inout ObjectIdentifier?, lastIndex: inout Int) -> Int {
            let id = ObjectIdentifier(shape)
            if id == lastId { return lastIndex }
            for i in ids.indices where ids[i] == id { lastId = id; lastIndex = i; return i }
            return 0
        }
    }

    private static let hundredths: [UInt64] = (0 ..< 256).map { (Double($0) / 100.0).bitPattern }
    private static let maxHundredthBits: UInt64 = 0x4004_6666_6666_6666

    let bytes: [UInt8]

    init(_ value: Value, compact: Bool = false) {
        #if compiler(>=6.4)
        if #available(macOS 26.0, *) { bytes = Self.encodeFast(value, compact: compact) } else { bytes = Self.encodeFallback(value, compact: compact) }
        #else
        bytes = Self.encodeFallback(value, compact: compact)
        #endif
    }

    static func size(_ size: CGSize) -> [UInt8] {
        let w = Double(size.width).bitPattern, h = Double(size.height).bitPattern
        return [
            0x4c, 0x50, 0x49, 0x31, 6, 2, 0, 0, 0,
            4, UInt8(truncatingIfNeeded: w), UInt8(truncatingIfNeeded: w &>> 8), UInt8(truncatingIfNeeded: w &>> 16), UInt8(truncatingIfNeeded: w &>> 24), UInt8(truncatingIfNeeded: w &>> 32), UInt8(truncatingIfNeeded: w &>> 40), UInt8(truncatingIfNeeded: w &>> 48), UInt8(truncatingIfNeeded: w &>> 56),
            4, UInt8(truncatingIfNeeded: h), UInt8(truncatingIfNeeded: h &>> 8), UInt8(truncatingIfNeeded: h &>> 16), UInt8(truncatingIfNeeded: h &>> 24), UInt8(truncatingIfNeeded: h &>> 32), UInt8(truncatingIfNeeded: h &>> 40), UInt8(truncatingIfNeeded: h &>> 48), UInt8(truncatingIfNeeded: h &>> 56),
        ]
    }

    @inline(__always) private static func intSize(_ int: Int, _ compact: Bool) -> Int {
        guard compact else { return 9 }
        return (int >= 0 && int <= 255) ? 2 : ((int >= Int(Int16.min) && int <= Int(Int16.max)) ? 3 : 9)
    }

    @inline(__always) private static func strSize(_ string: String, _ compact: Bool) -> Int {
        let n = string.utf8.count
        return compact ? (n == 0 ? 1 : (n <= 255 ? 2 &+ n : 5 &+ n)) : 5 &+ n
    }

    @inline(__always) private static func fieldsSize(_ values: [Value], base: Int, _ st: inout PackState) -> Int {
        var total = base
        for item in values {
            switch item {
            case .null, .bool: total &+= 1
            case let .int(int): total &+= intSize(int, st.compact)
            case .double: total &+= 9
            case let .string(string): total &+= strSize(string, st.compact)
            default: total &+= sizeOf(item, &st)
            }
        }
        return total
    }

    private static func sizeOfList(_ items: [Value], from start: Int, count: Int, _ st: inout PackState) -> Int {
        if count == 0 { return st.compact ? 1 : 5 }
        var total = 5, i = start; let end = start &+ count
        if case .double = items[start] {
            if st.compact {
                let h = hundredths; var allH = true
                while i < end {
                    guard case let .double(d) = items[i] else { break }
                    if allH { let bits = d.bitPattern; if bits > maxHundredthBits || h[Int(d * 100.0 + 0.5)] != bits { allH = false } }
                    i &+= 1
                }
                if i == end { st.packModes.append(allH ? 1 : 0); return 5 &+ (allH ? count : count &* 8) }
                st.packModes.append(2); total &+= (i &- start) &* 9
            } else {
                while i < end { if case .double = items[i] { total &+= 9; i &+= 1 } else { break } }
            }
        } else if case let .record(first) = items[start], count > 1 {
            let firstId = ObjectIdentifier(first.shape), (idx, isNew) = st.shapes.index(for: first.shape)
            let firstBase = st.compact && idx < 1024 ? (isNew ? 9 &+ st.shapes.totals[idx] : 5) : 5 &+ st.shapes.totals[idx]
            let nextBase = st.compact && idx < 1024 ? 5 : 5 &+ st.shapes.totals[idx]
            total &+= fieldsSize(first.values, base: firstBase, &st); i = start &+ 1
            while i < end {
                guard case let .record(record) = items[i], ObjectIdentifier(record.shape) == firstId else { break }
                total &+= fieldsSize(record.values, base: nextBase, &st); i &+= 1
            }
        }
        while i < end { total &+= sizeOf(items[i], &st); i &+= 1 }
        return total
    }

    private static func sizeOf(_ value: Value, _ st: inout PackState) -> Int {
        switch value {
        case .null, .bool: return 1
        case let .int(int): return intSize(int, st.compact)
        case .double: return 9
        case let .string(string): return strSize(string, st.compact)
        case let .list(items): return sizeOfList(items, from: 0, count: items.count, &st)
        case let .record(record):
            let (idx, isNew) = st.shapes.index(for: record.shape)
            let base = st.compact && idx < 1024 ? (isNew ? 9 &+ st.shapes.totals[idx] : 5) : 5 &+ st.shapes.totals[idx]
            return fieldsSize(record.values, base: base, &st)
        case let .spans(parsed): let list = parsed.asValueList(); st.spans.append(list); return sizeOf(list, &st)
        }
    }

    private struct PackState {
        var shapes = ShapeTable(), spans: [Value] = [], packModes: [UInt8] = [], defined: [Bool] = []
        var spanIndex = 0, packIndex = 0, lastId: ObjectIdentifier?, lastIndex = -1
        let compact: Bool
    }

    static func encodeChunk(_ items: [Value], range: Range<Int>, into out: inout [UInt8]) -> Int {
        #if compiler(>=6.4)
        if #available(macOS 26.0, *) {
            var st = PackState(compact: true)
            let total = 4 &+ sizeOfList(items, from: range.lowerBound, count: range.count, &st)
            if out.count < total { out = [UInt8](repeating: 0, count: max(total, out.count &* 2)) }
            st.defined = [Bool](repeating: false, count: min(st.shapes.ids.count, 1024))
            let keysArr = st.shapes.keys, longArr = st.shapes.longBytes
            var span = out.mutableSpan
            store4(0x3249_504c, into: &span, at: 0)
            return writeList(items, from: range.lowerBound, count: range.count, into: &span, at: 4, keys: keysArr.span, longSpan: longArr.span, st: &st)
        }
        #endif
        out = encodeFallback(.list(Array(items[range])), compact: true)
        return out.count
    }

    #if compiler(>=6.4)
    @available(macOS 26.0, *)
    private static func encodeFast(_ value: Value, compact: Bool = false) -> [UInt8] {
        var st = PackState(compact: compact), out = [UInt8](repeating: 0, count: 4 &+ sizeOf(value, &st))
        if compact { st.defined = [Bool](repeating: false, count: min(st.shapes.ids.count, 1024)) }
        let keysArr = st.shapes.keys, longArr = st.shapes.longBytes
        do { var span = out.mutableSpan; store4(compact ? 0x3249_504c : 0x3149_504c, into: &span, at: 0); _ = write(value, into: &span, at: 4, keys: keysArr.span, longSpan: longArr.span, st: &st) }
        return out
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

    @available(macOS 26.0, *) @inline(never) private static func writeDoubles(_ list: Span<Value>, into span: inout MutableSpan<UInt8>, at startPos: Int) -> (Int, Int) {
        let count = list.count; var i = 0, p = startPos
        while i < count { guard case let .double(double) = list[i] else { break }; p = putU64(double.bitPattern, tag: 4, into: &span, at: p); i += 1 }
        return (i, p)
    }

    @available(macOS 26.0, *) @inline(__always) private static func writeInt(_ int: Int, into span: inout MutableSpan<UInt8>, at p: Int, compact: Bool) -> Int {
        if compact {
            if int >= 0 && int <= 255 { guard p >= 0, p <= span.count - 2 else { preconditionFailure() }; span[p + 1] = UInt8(truncatingIfNeeded: int); span[p] = 10; return p + 2 }
            if int >= Int(Int16.min) && int <= Int(Int16.max) { guard p >= 0, p <= span.count - 3 else { preconditionFailure() }; let v = UInt16(bitPattern: Int16(int)); span[p + 2] = UInt8(truncatingIfNeeded: v &>> 8); span[p + 1] = UInt8(truncatingIfNeeded: v); span[p] = 11; return p + 3 }
        }
        return putU64(UInt64(bitPattern: Int64(int)), tag: 3, into: &span, at: p)
    }

    @available(macOS 26.0, *) @inline(never) private static func writeString(_ string: String, into span: inout MutableSpan<UInt8>, at p: Int, compact: Bool) -> Int {
        let utf8 = string.utf8Span.span, n = utf8.count
        if compact && n <= 255 { guard p >= 0, p <= span.count - 2 - n else { preconditionFailure() }; span[p + 1] = UInt8(n); span[p] = 12; return copy(utf8, from: 0, count: n, into: &span, at: p + 2) }
        return copy(utf8, from: 0, count: n, into: &span, at: putU32(UInt32(n), tag: 5, into: &span, at: p))
    }

    @available(macOS 26.0, *) @inline(__always) private static func writeShapeDef(_ idx: Int, fields: Int, into span: inout MutableSpan<UInt8>, at pos: Int, longSpan: Span<UInt8>, st: inout PackState) -> Int {
        st.defined[idx] = true; var p = putU32(UInt32(idx), tag: 17, into: &span, at: pos); store4(UInt32(fields), into: &span, at: p); p += 4
        let total = st.shapes.totals[idx]; return total > 0 ? copy(longSpan, from: st.shapes.byteBase[idx], count: total, into: &span, at: p) : p
    }

    @available(macOS 26.0, *) @inline(__always) private static func writeValues(_ values: [Value], into span: inout MutableSpan<UInt8>, at startPos: Int, keys: Span<PackedKey>, longSpan: Span<UInt8>, st: inout PackState) -> Int {
        var p = startPos; let limit = span.count
        for at in 0 ..< values.count {
            switch values[at] {
            case .null: guard p >= 0, p < limit else { preconditionFailure() }; span[p] = 0; p += 1
            case let .bool(flag): guard p >= 0, p < limit else { preconditionFailure() }; span[p] = flag ? 2 : 1; p += 1
            case let .int(int): p = writeInt(int, into: &span, at: p, compact: true)
            case let .double(double): p = putU64(double.bitPattern, tag: 4, into: &span, at: p)
            case let .string(string): if string.isEmpty { guard p >= 0, p < limit else { preconditionFailure() }; span[p] = 8; p += 1 } else { p = writeString(string, into: &span, at: p, compact: true) }
            default: p = write(values[at], into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
            }
        }
        return p
    }

    @available(macOS 26.0, *) @inline(__always) private static func writeFields(_ values: [Value], base: Int, into span: inout MutableSpan<UInt8>, at startPos: Int, keys: Span<PackedKey>, longSpan: Span<UInt8>, st: inout PackState) -> Int {
        let count = values.count, limit = span.count; var p = putU32(UInt32(count), tag: 7, into: &span, at: startPos)
        for at in 0 ..< count {
            let key = keys[base + at], length = Int(key.length)
            if length <= 8 && p >= 0 && p <= limit - 8 { store8(key.w0, into: &span, at: p); p += length }
            else if length <= 16 && p >= 0 && p <= limit - 16 { store16(key.w0, key.w1, into: &span, at: p); p += length }
            else { p = copy(longSpan, from: Int(key.offset), count: length, into: &span, at: p) }
            p = write(values[at], into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
        }
        return p
    }

    @available(macOS 26.0, *) @inline(never) private static func writeRecord(_ record: LoomRecord, into span: inout MutableSpan<UInt8>, at pos: Int, keys: Span<PackedKey>, longSpan: Span<UInt8>, st: inout PackState) -> Int {
        let idx = st.shapes.lookup(record.shape, lastId: &st.lastId, lastIndex: &st.lastIndex)
        if st.compact && idx < 1024 {
            let p = st.defined[idx] ? putU32(UInt32(idx), tag: 18, into: &span, at: pos) : writeShapeDef(idx, fields: record.values.count, into: &span, at: pos, longSpan: longSpan, st: &st)
            return writeValues(record.values, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
        }
        return writeFields(record.values, base: st.shapes.keyBase[idx], into: &span, at: pos, keys: keys, longSpan: longSpan, st: &st)
    }

    @available(macOS 26.0, *) @inline(never) private static func writeRecordList(_ items: [Value], from start: Int, end: Int, into span: inout MutableSpan<UInt8>, at startPos: Int, keys: Span<PackedKey>, longSpan: Span<UInt8>, st: inout PackState) -> (Int, Int) {
        var p = startPos, i = start
        guard case let .record(first) = items[start] else { return (start, p) }
        let firstId = ObjectIdentifier(first.shape), idx = st.shapes.lookup(first.shape, lastId: &st.lastId, lastIndex: &st.lastIndex)
        if st.compact && idx < 1024 {
            if !st.defined[idx] {
                p = writeShapeDef(idx, fields: first.values.count, into: &span, at: p, longSpan: longSpan, st: &st)
                p = writeValues(first.values, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st); i = start + 1
            }
            while i < end {
                guard case let .record(record) = items[i], ObjectIdentifier(record.shape) == firstId else { break }
                p = writeValues(record.values, into: &span, at: putU32(UInt32(idx), tag: 18, into: &span, at: p), keys: keys, longSpan: longSpan, st: &st); i += 1
            }
            return (i, p)
        }
        let base = st.shapes.keyBase[idx]
        while i < end {
            guard case let .record(record) = items[i], ObjectIdentifier(record.shape) == firstId else { break }
            p = writeFields(record.values, base: base, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st); i += 1
        }
        return (i, p)
    }

    @available(macOS 26.0, *) @inline(never) private static func writePackedDoubles(_ list: Span<Value>, mode: UInt8, into span: inout MutableSpan<UInt8>, at startPos: Int) -> Int {
        let count = list.count
        if mode == 1 {
            let p = putU32(UInt32(count), tag: 16, into: &span, at: startPos); guard p >= 0, p <= span.count - count else { preconditionFailure() }
            for j in 0 ..< count { if case let .double(d) = list[j] { span[p + j] = UInt8(d * 100.0 + 0.5) } }; return p + count
        }
        var p = putU32(UInt32(count), tag: 14, into: &span, at: startPos); guard p >= 0, p <= span.count - count * 8 else { preconditionFailure() }
        for j in 0 ..< count { if case let .double(d) = list[j] { store8(d.bitPattern, into: &span, at: p); p += 8 } }; return p
    }

    @available(macOS 26.0, *) private static func writeList(_ items: [Value], from start: Int, count: Int, into span: inout MutableSpan<UInt8>, at startPos: Int, keys: Span<PackedKey>, longSpan: Span<UInt8>, st: inout PackState) -> Int {
        if count == 0 {
            if st.compact { guard startPos >= 0, startPos < span.count else { preconditionFailure() }; span[startPos] = 9; return startPos + 1 }
            return putU32(0, tag: 6, into: &span, at: startPos)
        }
        let end = start + count
        if st.compact, case .double = items[start] {
            let mode = st.packModes[st.packIndex]; st.packIndex &+= 1
            if mode <= 1 { return writePackedDoubles(items[start ..< end].span, mode: mode, into: &span, at: startPos) }
        }
        var p = putU32(UInt32(count), tag: 6, into: &span, at: startPos), i = start
        switch items[start] {
        case .double: let r = writeDoubles(items[start ..< end].span, into: &span, at: p); i = start + r.0; p = r.1
        case .record where count > 1: (i, p) = writeRecordList(items, from: start, end: end, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
        default: break
        }
        while i < end { p = write(items[i], into: &span, at: p, keys: keys, longSpan: longSpan, st: &st); i += 1 }
        return p
    }

    @available(macOS 26.0, *) private static func write(_ value: Value, into span: inout MutableSpan<UInt8>, at p: Int, keys: Span<PackedKey>, longSpan: Span<UInt8>, st: inout PackState) -> Int {
        switch value {
        case .null: guard p >= 0, p < span.count else { preconditionFailure() }; span[p] = 0; return p + 1
        case let .bool(flag): guard p >= 0, p < span.count else { preconditionFailure() }; span[p] = flag ? 2 : 1; return p + 1
        case let .int(int): return writeInt(int, into: &span, at: p, compact: st.compact)
        case let .double(double): return putU64(double.bitPattern, tag: 4, into: &span, at: p)
        case let .string(string):
            if string.isEmpty { if st.compact { guard p >= 0, p < span.count else { preconditionFailure() }; span[p] = 8; return p + 1 }; return putU32(0, tag: 5, into: &span, at: p) }
            return writeString(string, into: &span, at: p, compact: st.compact)
        case let .list(items): return writeList(items, from: 0, count: items.count, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
        case let .record(record): return writeRecord(record, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
        case .spans: let list = st.spans[st.spanIndex]; st.spanIndex &+= 1; return write(list, into: &span, at: p, keys: keys, longSpan: longSpan, st: &st)
        }
    }
    #endif

    static func encodeFallback(_ value: Value, compact: Bool = false) -> [UInt8] {
        var st = PackState(compact: compact), out: [UInt8] = []
        out.reserveCapacity(4 &+ sizeOf(value, &st))
        if compact { st.defined = [Bool](repeating: false, count: min(st.shapes.ids.count, 1024)) }
        out.append(contentsOf: [0x4c, 0x50, 0x49, compact ? 0x32 : 0x31])
        append(value, to: &out, st: &st); return out
    }
    private static func appendNumber(_ value: UInt32, to out: inout [UInt8]) { for shift in stride(from: 0, to: 32, by: 8) { out.append(UInt8(truncatingIfNeeded: value &>> shift)) } }
    private static func appendNumber(_ tag: UInt8, _ value: UInt64, to out: inout [UInt8]) { out.append(tag); for shift in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: value &>> shift)) } }

    private static func append(_ value: Value, to out: inout [UInt8], st: inout PackState) {
        switch value {
        case .null: out.append(0)
        case let .bool(flag): out.append(flag ? 2 : 1)
        case let .int(int):
            if st.compact && int >= 0 && int <= 255 { out.append(10); out.append(UInt8(int)) }
            else if st.compact && int >= Int(Int16.min) && int <= Int(Int16.max) { let v = UInt16(bitPattern: Int16(int)); out.append(contentsOf: [11, UInt8(truncatingIfNeeded: v), UInt8(truncatingIfNeeded: v &>> 8)]) }
            else { appendNumber(3, UInt64(bitPattern: Int64(int)), to: &out) }
        case let .double(double): appendNumber(4, double.bitPattern, to: &out)
        case let .string(string):
            let n = string.utf8.count
            if st.compact && n == 0 { out.append(8) }
            else if st.compact && n <= 255 { out.append(12); out.append(UInt8(n)); out.append(contentsOf: string.utf8) }
            else { out.append(5); appendNumber(UInt32(n), to: &out); out.append(contentsOf: string.utf8) }
        case let .list(items):
            if st.compact && items.isEmpty { out.append(9); return }
            if st.compact && !items.isEmpty, case .double = items[0] {
                let mode = st.packModes[st.packIndex]; st.packIndex &+= 1
                if mode == 1 { out.append(16); appendNumber(UInt32(items.count), to: &out); for item in items { if case let .double(d) = item { out.append(UInt8(d * 100.0 + 0.5)) } }; return }
                if mode == 0 { out.append(14); appendNumber(UInt32(items.count), to: &out); for item in items { if case let .double(d) = item { let b = d.bitPattern; appendNumber(UInt32(truncatingIfNeeded: b), to: &out); appendNumber(UInt32(truncatingIfNeeded: b &>> 32), to: &out) } }; return }
            }
            out.append(6); appendNumber(UInt32(items.count), to: &out)
            for item in items { if case let .double(double) = item { appendNumber(4, double.bitPattern, to: &out) } else { append(item, to: &out, st: &st) } }
        case let .record(record):
            let idx = st.shapes.lookup(record.shape, lastId: &st.lastId, lastIndex: &st.lastIndex)
            if st.compact && idx < 1024 {
                if !st.defined[idx] {
                    st.defined[idx] = true; out.append(17); appendNumber(UInt32(idx), to: &out); appendNumber(UInt32(record.count), to: &out)
                    let base = st.shapes.byteBase[idx]; out.append(contentsOf: st.shapes.longBytes[base ..< base &+ st.shapes.totals[idx]])
                } else { out.append(18); appendNumber(UInt32(idx), to: &out) }
                for item in record.values { append(item, to: &out, st: &st) }
                return
            }
            out.append(7); appendNumber(UInt32(record.count), to: &out)
            let base = st.shapes.keyBase[idx]
            for at in record.values.indices {
                let key = st.shapes.keys[base &+ at], start = Int(key.offset)
                out.append(contentsOf: st.shapes.longBytes[start ..< start &+ Int(key.length)])
                append(record.values[at], to: &out, st: &st)
            }
        case .spans: let list = st.spans[st.spanIndex]; st.spanIndex &+= 1; append(list, to: &out, st: &st)
        }
    }
}

struct LoomRustReader {
    private let bytes: [UInt8]
    private let end: Int
    private var at = 0

    init(_ bytes: [UInt8], start: Int = 0, count: Int? = nil) { self.bytes = bytes; at = start; end = min(count ?? bytes.count, bytes.count) }
    var isAtEnd: Bool { at >= end }
    mutating func slice(_ n: Int) -> LoomRustReader? { guard at + n <= end else { return nil }; defer { at += n }; return LoomRustReader(bytes, start: at, count: at + n) }

    mutating func byte() -> UInt8? {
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
    mutating func double() -> Double? { integer(8).map { Double(bitPattern: $0) } }

    mutating func text() -> String? {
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

    mutating func value() -> Value? {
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

final class LoomRustPage {
    static var isOn = ProcessInfo.processInfo.environment["TG_RUST_UI"] == "1"
    private static var pages: [UInt64: Unowned] = [:], lastHost: UInt64 = 0

    private struct Measured { weak var element: Element?; let size: CGSize }
    private struct Unowned { weak var page: LoomRustPage? }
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
            if !deferred, let rows, let row, rows.offsetsLaidOut, let place = rows.verticalListPlace, place.scroll === element, rows.rowOffsets.indices.contains(row.index) {
                return row.place - (rows.rowOffsets[row.index] + place.top - element.scrollPosition)
            }
            return element.kind == .hscroll ? element.scrollOffset.x - offset.x : element.scrollPosition - offset.y
        }

        func request(deferred: Bool) -> Value? {
            guard let distance = distance(deferred: deferred).map({ $0 - bounce }), abs(distance) > 0.01 else { return nil }
            return .list([.int(instance), .double(Double(distance))])
        }
    }

    private unowned let view: LoomView
    private let host: UInt64, root = Root(), display: LoomMacDisplay
    private var page: LoomRustHandle?, opening: Opening?, surface: Surface?, resources = 1
    private var reason: String?, deadline = Double.infinity, isMoving = false, stopFrames: (() -> Void)?, commitObserver: CFRunLoopObserver?, observing = false
    private var drawn: [UInt64: Drawn] = [:], elementBytes = [UInt8](repeating: 0, count: 4096), chunkBytes: [UInt8] = [], isWorking = false, waiting: (reason: LoomRustTimes.Reason, swift: Double)?
    private var scrollBranches: [Bool] = [], places: [Place] = [], slid: Int?, shown: CGFloat = 0
    private(set) var isLive = false, hasFailed = false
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
    private var fills: [ObjectIdentifier: Fill] = [:]
    private let fieldPlaces = NSHashTable<CALayer>.weakObjects(), looseFields = NSHashTable<Element>.weakObjects()
    private let placedFields = NSMapTable<Element, CALayer>.weakToWeakObjects()

    init(_ view: LoomView) {
        self.view = view
        LoomRustPage.lastHost += 1
        host = LoomRustPage.lastHost
        root.anchorPoint = .zero
        root.actions = ["bounds": NSNull(), "position": NSNull(), "sublayers": NSNull(), "backgroundColor": NSNull()]
        display = LoomMacDisplay(root: root)
        display.providesSearchFields = view.nativeKinds.contains(.searchField)
        display.providesTextFields = view.nativeKinds.contains(.textField)
        display.maskImage = { [weak view] name, use in if let image = view?.renderer.theme.images?(name) { use(image) } }
        display.wallpaperImage = { [weak view] _, use in if case let .pattern(image, _, _, _, _)? = view?.renderer.theme.currentWallpaper.mode { use(image) } }
        display.shaderSource = { ($0.sublayers?.first as? LoomLayer)?.shader?.source }
        display.resourceContent = { [weak self] kind, identity, instance, frame in self?.resource(kind, identity, instance, frame) }
        display.bindDeferredPaint = { TextRasterizer.shared.bindDeferred($0, to: $1) }
        LoomRustPage.pages[host] = Unowned(page: self)
        root.show = { [weak self] in self?.flushPendingSync() }
    }

    deinit { if let commitObserver { CFRunLoopObserverInvalidate(commitObserver) }; stopFrames?(); LoomRustPage.pages[host] = nil }

    private static let ask: LoomRustAsk = { host, kind, request, length in
        var bytes = [UInt8](repeating: 0, count: length)
        guard LoomRustRead(request, &bytes, length), let page = pages[host]?.page else { return }
        if kind == 4 { page.reason = String(decoding: bytes, as: UTF8.self) }
        else if kind == 7 { page.replyChunk(request, LoomRustReader(bytes)) }
        else if let answer = page.answer(kind, LoomRustReader(bytes)) { _ = LoomRustReply(request, answer, answer.count) }
    }

    private func replyChunk(_ request: UInt64, _ reader: LoomRustReader) {
        var r = reader
        guard let slot = r.count(), let start = r.count(), let count = r.count(), slot < view.runtime.slots.count, case let .list(items) = view.runtime.slots[slot], start <= items.count else { return }
        let n = LoomRustPacket.encodeChunk(items, range: start ..< min(start + count, items.count), into: &chunkBytes)
        _ = LoomRustReply(request, chunkBytes, n)
    }

    private func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? {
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
        case 2: guard let name = request.text(), let args = request.values(), let value = view.runtime.answer(function: name, args) ?? (name == "time.media" ? .double(LoomTraceClock.uptime()) : nil) else { return nil }; return LoomRustPacket(value).bytes
        case 3: guard let code = request.byte(), let args = request.values(), let value = view.runtime.answer(builtin: code, args) else { return nil }; return LoomRustPacket(value).bytes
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
            var keys: [TextKey?] = [], widthsList: [[CGFloat]] = [], needsIdeal: [Bool] = [], jobs: [(key: TextKey, widths: [CGFloat])] = [], exact: Set<Int> = []
            keys.reserveCapacity(count); widthsList.reserveCapacity(count); needsIdeal.reserveCapacity(count)
            for _ in 0 ..< count {
                guard let wc = request.byte().map(Int.init), let ideal = request.byte() else { return nil }
                var ws: [CGFloat] = []; ws.reserveCapacity(wc)
                for _ in 0 ..< wc { guard let w = request.double() else { return nil }; ws.append(w.isFinite ? max(0, CGFloat(w).rounded(.down)) : .greatestFiniteMagnitude) }
                guard let len = request.count(), var sub = request.slice(len) else { return nil }
                var style = Style(), key: TextKey? = nil
                if let leaf = sub.readLeaf(into: &style), !style.hasCounter {
                    let k = ts.key(style, font: leaf.font, foreground: leaf.foreground)
                    if !mainOnly || (k.host == nil && LoomHostText.id(k.spans) == nil) { if ideal == 0 && !ws.isEmpty { exact.insert(jobs.count) }; jobs.append((k, ws)); key = k }
                }
                keys.append(key); widthsList.append(ws); needsIdeal.append(ideal != 0)
            }
            if !jobs.isEmpty { ts.prepare(jobs, exact: exact) }
            var out: [UInt8] = []; out.reserveCapacity(count * 34)
            func put(_ box: TextBox?) {
                let w = Double(box?.size.width ?? -1).bitPattern, h = Double(box?.size.height ?? -1).bitPattern
                for s in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: w &>> s)) }
                for s in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: h &>> s)) }
                let b = box.flatMap { ts.textBrokeLines($0) }; out.append(b == true ? 2 : b == false ? 1 : 0)
            }
            for i in 0 ..< count {
                if needsIdeal[i] { put(keys[i].flatMap { ts.cachedBox($0, width: .greatestFiniteMagnitude) }) }
                for w in widthsList[i] { put(keys[i].flatMap { ts.cachedBox($0, width: w) }) }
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
            let box = view.textSystem.box(s, font: font, foreground: foreground, maxWidth: size.width), color = theme.color(foreground, default: "text")
            guard box.spoilers.isEmpty, box.emojis.isEmpty, TextRasterizer.tallBitmap(size: size, scale: scale, outset: box.outset) == nil else { return nil }
            guard size.width > 0, size.height > 0, !(s.pushesContent && box.string.length == 0) else {
                return LoomMacPaintImage(nil, scale, .center, false, ImageLayer.fullCenter, true)
            }
            let plan = TextRasterizer.plan(box, color: color, size: size, scale: scale, inset: Insets(), align: s.textAlign, space: LoomRasterSpace.sRGB)
            let gravity = TextRasterizer.Plan.gravity(plan.mode)
            if let cached = TextRasterizer.shared.hit(plan.key, box: box) { return LoomMacPaintImage(cached, scale, gravity, false, ImageLayer.fullCenter, true) }
            let store = !TextLayer.storable(box)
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
        if glass { renderer.glassFactory = view.renderer.glassFactory; renderer.hostView = view.renderer.hostView }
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
        if kind == .glass { return surface(id, rows, bytes, frame, theme) }
        guard let made = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: true) else { return nil }
        let layer = CALayer()
        if [.codeField, .timePicker, .scene3D].contains(made.element.kind) { fieldPlaces.add(layer); return layer }
        if view.nativeKinds.contains(made.element.kind), view.renderer.hostedLayers?(made.element) == nil {
            if made.element.kind.isInkedField { fieldPlaces.add(layer) }; return layer
        }
        let renderer = pieceRenderer(layer)
        made.element.place(frame.size)
        if made.element.kind == .text { _ = view.textSystem.measureText(made.element, maxWidth: frame.width) }
        if made.element.kind == .segments || made.element.kind == .stepSlider { _ = view.textSystem.measureControl(made.element, maxWidth: frame.width) }
        renderer.render(made.element, removed: [], animation: 0, rootFrame: CGRect(origin: .zero, size: frame.size))
        drawn[id] = Drawn(request: bytes, size: frame.size, theme: theme, element: made.element, ancestors: made.ancestors, renderer: renderer, layer: layer)
        return layer
    }

    private func surface(_ id: UInt64, _ rows: [LoomElementRow], _ bytes: [UInt8], _ frame: CGRect, _ theme: Int) -> CALayer? {
        guard let element = Element.detachedGlass(rows) else { return nil }
        let old = drawn[id], renderer = old?.renderer ?? pieceRenderer(CALayer(), glass: true)
        if renderer.theme.identity != theme { renderer.theme = view.renderer.theme }
        renderer.scale = view.renderer.scale
        element.place(frame.size)
        renderer.render(element, removed: old.map { [$0.element] } ?? [], animation: 0, rootFrame: CGRect(origin: .zero, size: frame.size))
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

    private func currentSurface() -> Surface {
        Surface(size: view.bounds.size, scale: view.renderer.scale, flags: (view.renderer.theme.isDark ? 1 : 0) | (view.isRightToLeftLayout ? 2 : 0) | 16,
                resources: resources, top: view.scrollInsets?.top ?? 0, bottom: (view.scrollInsets?.bottom ?? 0) + view.footerInset, hasInsets: view.scrollInsets != nil || view.footerInset > 0)
    }

    private func surfaceValues(_ s: Surface) -> [Value] {
        let base: [Value] = [.double(Double(s.size.width)), .double(Double(s.size.height)), .double(Date().timeIntervalSince1970), .double(1), .double(Double(s.scale)), .int(s.flags), .null, .int(s.resources)]
        return s.hasInsets ? base + [.double(Double(s.top)), .double(Double(s.bottom))] : base
    }

    private static func sameStorage(_ a: [Value], _ b: [Value]) -> Bool {
        if #available(macOS 10.14.4, *) { let lhs = a[...], rhs = b[...]; if lhs.span.isIdentical(to: rhs.span) { return true } }
        return a.isEmpty && b.isEmpty
    }

    private static func same(_ a: Value, _ b: Value) -> Bool {
        if case let (.list(x), .list(y)) = (a, b) { return sameStorage(x, y) || (x.count == y.count && x.indices.allSatisfy { same(x[$0], y[$0]) }) }
        if case let (.record(x), .record(y)) = (a, b) { return x.sameStorage(as: y) || x == y }
        return a == b
    }

    private func open() -> Bool {
        page = nil
        let runtime = view.runtime, theme = view.renderer.theme
        scrollBranches = LoomRustPage.scrollBranches(runtime.document.nodes)
        let document = [UInt8](runtime.document.withoutBehaviour().encoded())
        var bindings: [Value] = [], colors: [String: Value] = [:]
        for name in runtime.document.functions {
            for function in runtime.functions(named: name) where view.trust.allows(function.access) {
                bindings.append(.list([.string(name), .int(Int(function.kind.rawValue)), .int(Int(function.access.rawValue)), .int(function.arity.lowerBound), .int(function.arity.upperBound)]))
            }
        }
        for (name, color) in theme.colors { colors[name] = LoomTheme.srgbComponents(color).map { .list($0.map { .double(min(1, max(0, $0))) }) } }
        let current = currentSurface(); surface = current; runtime.setRustSync(true)
        let slots = Value.list(runtime.slots.enumerated().map {
            if case let .list(items) = $0.element, items.count >= 256 { return .list([.int($0.offset), .null, .int(items.count)]) }
            return .list([.int($0.offset), $0.element])
        })
        let packet = LoomRustPacket(.list([.list(surfaceValues(current)), .list(bindings), slots, .record(colors), wallpaper()]), compact: true)
        defer { chunkBytes = [] }
        page = LoomRustHandle(LoomRustOpenPage(document, document.count, UInt32(view.trust.rawValue), packet.bytes, packet.bytes.count, host, LoomRustPage.ask))
        return page != nil
    }

    static func change(_ slot: Int, from old: Value, to new: Value) -> [Value] {
        if let change = listChange(slot, .null, old, new) { return [change] }
        if case let .record(before) = old, case let .record(after) = new, before.keys == after.keys {
            let changed = before.values.indices.filter { !same(before.values[$0], after.values[$0]) }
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
        guard old.count != new.count else { return new.indices.filter { !same(old[$0], new[$0]) }.map { splice($0, 1, new[$0 ... $0]) } }
        let shared = min(old.count, new.count)
        let start = (0 ..< shared).first { !same(old[$0], new[$0]) } ?? shared
        var end = 0
        while end < shared - start, same(old[old.count - 1 - end], new[new.count - 1 - end]) { end += 1 }
        return [splice(start, old.count - start - end, new[start ..< new.count - end])]
    }

    private func step(_ events: [Value], _ scrolls: [Value]) -> Bool {
        guard let page, let surface else { return false }
        let packet = LoomRustPacket(.list([.list(surfaceValues(surface)), .list([]), .list(events), .list(scrolls)]), compact: true)
        return LoomRustAdvance(page.id, packet.bytes, packet.bytes.count).state == 0
    }

    private func readMotion() -> [Scroll]? {
        guard let page, let bytes = LoomRustHandle.bytes(LoomRustMotion(page.id)) else { return nil }
        var reader = LoomRustReader(bytes)
        guard let moving = reader.byte(), let due = reader.double() else { return nil }
        isMoving = moving != 0
        deadline = due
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

    func alignSwiftScrolls() -> Bool {
        guard isLive else { return false }
        var moved = false
        for place in places {
            guard let element = place.element, element.rendered else { continue }
            let delta = slid == place.instance ? shown : 0
            if let row = place.row, let list = view.runtime.lazyForEaches.first(where: { $0.node == row.node && $0.verticalListPlace?.scroll === element }), list.rowCount > row.index {
                for _ in 0 ..< 4 {
                    guard list.offsetsLaidOut, list.rowOffsets.indices.contains(row.index), let vertical = list.verticalListPlace, vertical.scroll === element else { break }
                    let target = element.clampedScrollOffset(list.rowOffsets[row.index] + vertical.top - row.place + delta)
                    if abs(element.scrollOffset.y - target) <= 0.01 { break }
                    element.settleScroll(at: target)
                    element.touchToRoot()
                    moved = true
                    view.settleLazyRowsForRustWake()
                }
            } else {
                let target = element.clampedScrollOffset((element.kind == .hscroll ? place.offset.x : place.offset.y) + delta)
                if abs(element.scrollPosition - target) > 0.01 {
                    element.settleScroll(at: target)
                    element.touchToRoot()
                    moved = true
                }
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

    private func place(_ fill: Fill) {
        guard let element = fill.element, let shown = layers(of: [element])[ObjectIdentifier(element)], let first = shown.first, let space = first.superlayer else { return }
        let layer = fill.layer, frame = view.rect(of: element), inner = first.convert(frame, from: view.content), holds = shown.count == 1 && first.sublayers?.isEmpty == false && first.bounds.insetBy(dx: -1, dy: -1).contains(inner)
        if holds { first.insertSublayer(layer, at: 0) } else if (view.renderer.theme.colorOrNil(element.style.background)?.alpha ?? 0) > 0 { space.insertSublayer(layer, above: first) } else { space.insertSublayer(layer, below: first) }
        layer.frame = holds ? inner : space.convert(frame, from: view.content)
        layer.cornerRadius = min(element.style.cornerRadius, layer.bounds.height / 2)
        if #available(macOS 10.15, *) { layer.cornerCurve = .continuous }
        fill.anchor = holds ? nil : (first, CGPoint(x: layer.position.x - first.position.x, y: layer.position.y - first.position.y))
    }

    private func placeFills() {
        guard !fills.isEmpty else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        for (key, fill) in fills {
            guard fill.element != nil else { fill.layer.removeFromSuperlayer(); fills[key] = nil; continue }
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
            pinnedLayers[ObjectIdentifier(element)] = display.pinnedLayer(node: UInt32(bitPattern: element.node), ordinal: name)
        }
        pins.mirrorAll()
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

    private func stop() {
        placeFields(inRust: false)
        page = nil; isLive = false; view.runtime.setRustSync(false); hosted.indices.forEach(detachRoute); hosted = []
        root.removeFromSuperlayer(); display.lowerRoot.removeFromSuperlayer(); display.upperRoot.removeFromSuperlayer()
        paintSwift(opacity: 1)
        if observing, let commitObserver { observing = false; CFRunLoopRemoveObserver(CFRunLoopGetMain(), commitObserver, .commonModes) }
        stopFrames?(); stopFrames = nil
        drawn.values.forEach(clear); drawn.removeAll()
        returnHostedLayers()
    }

    private func returnHostedLayers() {
        guard view.renderer.hostedLayers != nil else { return }
        for element in elements({ $0.kind == .media }).values.joined() {
            guard let own = element.renderObject as? LoomLayer, let hosted = own.hosted?.layer, hosted.superlayer !== own else { continue }
            own.insertSublayer(hosted, at: 0)
        }
    }

    private func clear(_ old: Drawn) {
        guard old.renderer.glassFactory != nil, let empty = Element.detachedGlass([LoomElementRow(kind: .zstack, properties: [])]) else { return }
        old.renderer.render(empty, removed: [old.element], animation: 0, rootFrame: .zero)
    }

    private func forgetRemoved() {
        guard !drawn.isEmpty else { return }
        for (id, old) in drawn where old.layer.superlayer == nil { clear(old); drawn[id] = nil }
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

    private func show(_ reason: LoomRustTimes.Reason, swift: Double) {
        guard !isWorking, !view.bounds.isEmpty else { return }
        waiting = nil
        if observing, let commitObserver { observing = false; CFRunLoopRemoveObserver(CFRunLoopGetMain(), commitObserver, .commonModes) }
        isWorking = true; defer { isWorking = false }
        let opened = page != nil, start = CACurrentMediaTime()
        LoomMacDisplay.performFrame { TextRasterizer.shared.beginSync(); self.present(); self.flyScrolls(); self.placeFills(); TextRasterizer.shared.endSync() }
        let spent = (CACurrentMediaTime() - start) * 1000
        LoomRustTimes.spent += spent
        if isLive { LoomRustTimes.note(view.runtime.document, opened ? reason : .open, swift: swift, rust: spent) }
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
        guard isMoving || (deadline.isFinite && deadline <= Date().timeIntervalSince1970) else { return true }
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
            if deferred, !sameDocument { guard distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) } }
            else { guard settleScrolls(&elements), !deferred || distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) } }
        } else {
            guard page != nil else { return }
            let nextSurface = currentSurface(), events = runtime.takeRustEvents()
            if events.isEmpty, onlyScrolls(nextSurface) {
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

    func paintBackground(shown: Bool = false) { if shown || isLive { root.backgroundColor = view.content.backgroundColor } }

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

    private func schedule() {
        if isMoving || deadline.isFinite, stopFrames == nil { stopFrames = view.loomFrames(maxFps: 60) { [weak self] _ in self?.tick() } }
        else if !(isMoving || deadline.isFinite), let stop = stopFrames { stopFrames = nil; stop() }
    }

    private func tick() { guard isMoving || deadline <= Date().timeIntervalSince1970 else { return }; isTicking = true; defer { isTicking = false }; sync(.motion) }
}

private struct Hosted { weak var host: LoomPresentationHost?; let origin: CGPoint }
extension LoomPresentationHost { fileprivate var shownBySwift: [CALayer] { (layer?.sublayers ?? []).filter { $0 === loadedForeground || ($0 as? LoomLayer)?.owner != nil } } }
extension CALayer { fileprivate var opacityInSwift: Float { Float((self as? LoomLayer)?.owner?.style.opacity ?? 1) } }
extension NodeKind { fileprivate var isInkedField: Bool { [.textField, .searchField, .tokenField, .codeField, .timePicker].contains(self) } }
extension Document { fileprivate var rustSignature: String { "\(nodes.count).\(exprs.count).\(actions.count).\(state.count).\(handlers.count)." + state.prefix(6).map(\.name).joined(separator: ",") } }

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
    static func noteLive(_ name: String) { if live.insert(name).inserted { write("live", name, "", "") } }
    static func note(_ name: String, stage: String, reason: String) { let key = [name, stage, reason].joined(separator: "\t"); refused[key, default: 0] += 1; if refused[key] == 1 { write("fallback", name, stage, reason) } }
    static func noteCompared(_ name: String, _ difference: String) { write(difference.isEmpty ? "same" : "differs", name, "pixels", difference) }
    private static func write(_ state: String, _ name: String, _ stage: String, _ reason: String) {
        let line = [state, name, stage, reason.replacingOccurrences(of: "\n", with: " ").replacingOccurrences(of: "\t", with: " ")].joined(separator: "\t") + "\n"
        guard let path = ProcessInfo.processInfo.environment["TG_RUST_UI_LOG"] else { return NSLog("[rust-ui] %@", line) }
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        guard let file = FileHandle(forWritingAtPath: path) else { return }
        file.seekToEndOfFile(); file.write(Data(line.utf8)); file.closeFile(); writeNames(beside: path)
    }
}
