import Foundation

public enum LoomWireBytes {
    @inlinable
    public static func text(_ bytes: ArraySlice<UInt8>) -> String? {
        var bits: UInt8 = 0
        for byte in bytes { bits |= byte }
        let text = String(decoding: bytes, as: UTF8.self)
        if bits < 0x80 { return text }
        return text.utf8.elementsEqual(bytes) ? text : nil
    }

    @inlinable
    public static func text(_ data: Data) -> String? {
        let text = String(decoding: data, as: UTF8.self)
        return text.utf8.elementsEqual(data) ? text : nil
    }

    @inlinable
    @inline(__always)
    public static func u64(_ bytes: [UInt8], at start: Int) -> UInt64 {
        precondition(start >= 0 && start < bytes.count - 7)
        return UInt64(bytes[start])
            | UInt64(bytes[start &+ 1]) << 8
            | UInt64(bytes[start &+ 2]) << 16
            | UInt64(bytes[start &+ 3]) << 24
            | UInt64(bytes[start &+ 4]) << 32
            | UInt64(bytes[start &+ 5]) << 40
            | UInt64(bytes[start &+ 6]) << 48
            | UInt64(bytes[start &+ 7]) << 56
    }

    @inlinable
    @inline(__always)
    public static func word<Word: FixedWidthInteger & UnsignedInteger>(_ data: Data, at index: Int, as: Word.Type) -> Word {
        var result: Word = 0
        for byte in 0..<MemoryLayout<Word>.size {
            result |= Word(data[index + byte]) << (byte * 8)
        }
        return result
    }

    @available(macOS 10.14.4, *)
    @inlinable
    @inline(__always)
    public static func u32(_ bytes: Span<UInt8>, at index: Int) -> UInt32 {
        #if compiler(>=6.4) && canImport(Swift, _version: 6.4)
        return UInt32(littleEndian: bytes.bytes.load(fromByteOffset: index, as: UInt32.self))
        #else
        return UInt32(bytes[index])
            | (UInt32(bytes[index + 1]) << 8)
            | (UInt32(bytes[index + 2]) << 16)
            | (UInt32(bytes[index + 3]) << 24)
        #endif
    }

    @available(macOS 10.14.4, *)
    @inlinable
    @inline(__always)
    public static func u16(_ bytes: Span<UInt8>, at index: Int) -> UInt16 {
        #if compiler(>=6.4) && canImport(Swift, _version: 6.4)
        return UInt16(littleEndian: bytes.bytes.load(fromByteOffset: index, as: UInt16.self))
        #else
        return UInt16(bytes[index]) | (UInt16(bytes[index + 1]) << 8)
        #endif
    }

    @inlinable
    @inline(__always)
    static func words<Element, Word: FixedWidthInteger & UnsignedInteger>(
        _ data: Data, in range: Range<Int>, as: Word.Type, convert: (Word) -> Element
    ) -> [Element] {
        let width = MemoryLayout<Word>.size
        precondition(range.lowerBound >= data.startIndex && range.upperBound <= data.endIndex && range.count % width == 0)
        if range.isEmpty { return [] }
        guard #available(macOS 10.14.4, *) else { return fallbackWords(data, in: range, as: Word.self, convert: convert) }
        let bytes = data.span.extracting((range.lowerBound - data.startIndex)..<(range.upperBound - data.startIndex))
        func word(_ source: Span<UInt8>, _ index: Int) -> Element {
            convert(width == 2 ? Word(truncatingIfNeeded: u16(source, at: index)) : Word(truncatingIfNeeded: u32(source, at: index)))
        }
        let count = bytes.count / width
        #if compiler(>=6.4)
        var result = [Element](repeating: convert(0), count: count)
        for index in 0..<count {
            result[index] = word(bytes, index &* width)
        }
        return result
        #else
        var result = ContiguousArray(repeating: convert(0), count: count)
        var target = result.mutableSpan
        var index = 0
        while index + 8 <= target.count {
            let source = bytes.extracting((index &* width)..<((index &+ 8) &* width))
            let (a, b, c, d) = (word(source, 0), word(source, width), word(source, width &* 2), word(source, width &* 3))
            let (e, f, g, h) = (word(source, width &* 4), word(source, width &* 5), word(source, width &* 6), word(source, width &* 7))
            target[index + 7] = h
            target[index + 6] = g
            target[index + 5] = f
            target[index + 4] = e
            target[index + 3] = d
            target[index + 2] = c
            target[index + 1] = b
            target[index] = a
            index += 8
        }
        while index < target.count {
            target[index] = word(bytes, index &* width)
            index += 1
        }
        return Array(result)
        #endif
    }

    @inlinable
    public static func words16(_ data: Data, in range: Range<Int>) -> [UInt16] {
        words(data, in: range, as: UInt16.self) { $0 }
    }

    @inlinable
    public static func words32(_ data: Data, in range: Range<Int>) -> [UInt32] {
        words(data, in: range, as: UInt32.self) { $0 }
    }

    @inlinable
    public static func signedWords32(_ data: Data) -> [Int32] {
        words(data, in: data.startIndex..<data.endIndex, as: UInt32.self) { Int32(bitPattern: $0) }
    }

    @inlinable
    public static func floats(_ data: Data, in range: Range<Int>) -> [Float] {
        words(data, in: range, as: UInt32.self) { Float(bitPattern: $0) }
    }

    @inlinable
    @inline(__always)
    static func fallbackWords<Element, Word: FixedWidthInteger & UnsignedInteger>(
        _ data: Data,
        in range: Range<Int>,
        as: Word.Type,
        convert: (Word) -> Element
    ) -> [Element] {
        let width = MemoryLayout<Word>.size
        var result: [Element] = []
        result.reserveCapacity(range.count / width)
        for index in stride(from: range.lowerBound, to: range.upperBound, by: width) {
            result.append(convert(word(data, at: index, as: Word.self)))
        }
        return result
    }

    @inlinable
    @inline(__always)
    public static func append<Word: FixedWidthInteger & UnsignedInteger>(_ value: Word, to data: inout Data) {
        for byte in 0..<MemoryLayout<Word>.size {
            data.append(UInt8(truncatingIfNeeded: value >> (8 * byte)))
        }
    }

    @inlinable
    public static func append(_ value: UInt32, to data: inout Data) {
        data.append(contentsOf: [
            UInt8(truncatingIfNeeded: value),
            UInt8(truncatingIfNeeded: value >> 8),
            UInt8(truncatingIfNeeded: value >> 16),
            UInt8(truncatingIfNeeded: value >> 24)
        ])
    }

    @inlinable
    public static func appendWords(_ values: [Float], to data: inout Data) {
        appendWords(values, to: &data) { $0.bitPattern }
    }

    @inlinable
    public static func appendWords(_ values: [UInt16], to data: inout Data) {
        appendWords(values, to: &data) { $0 }
    }

    @inlinable
    public static func appendWords(_ values: [UInt32], to data: inout Data) {
        appendWords(values, to: &data) { $0 }
    }

    @inlinable
    static func appendWords<Element, Word: FixedWidthInteger & UnsignedInteger>(
        _ values: [Element], to data: inout Data, convert: (Element) -> Word
    ) {
        guard !values.isEmpty else { return }
        if #available(macOS 10.14.4, *) {
            let width = MemoryLayout<Word>.size
            var offset = data.count
            data.count += values.count * width
            var bytes = data.mutableSpan
            for value in values {
                let word = convert(value)
                precondition(offset >= 0 && offset <= bytes.count - width)
                for byte in 0..<width {
                    bytes[offset + byte] = UInt8(truncatingIfNeeded: word >> (8 * byte))
                }
                offset += width
            }
        } else {
            data.append(contentsOf: fallbackBytes(values, convert: convert))
        }
    }

    @inlinable
    static func fallbackBytes<Element, Word: FixedWidthInteger & UnsignedInteger>(
        _ values: [Element], convert: (Element) -> Word
    ) -> [UInt8] {
        let width = MemoryLayout<Word>.size
        var bytes: [UInt8] = []
        bytes.reserveCapacity(values.count * width)
        for value in values {
            let word = convert(value)
            for byte in 0..<width { bytes.append(UInt8(truncatingIfNeeded: word >> (8 * byte))) }
        }
        return bytes
    }
}
