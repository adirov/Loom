import LoomWireBytes

public enum LoomPortablePNG {
    private static let signature: [UInt8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
    private static let maxStoredBlock = 65_535

    public static func crc32(_ bytes: [UInt8], start: Int = 0, count: Int? = nil) -> UInt32 {
        let length = count ?? (bytes.count - start)
        guard start >= 0, length >= 0, start <= bytes.count - length else { return 0 }
        return LoomInflater.crc32(bytes, start ..< start + length)
    }

    public static func adler32(_ bytes: [UInt8]) -> UInt32 {
        LoomInflater.adler32(bytes)
    }

    private static func pixelBufferSize(width: Int, height: Int) -> Int? {
        guard width > 0, height > 0 else { return nil }
        let (rowBytes, rowOverflow) = width.multipliedReportingOverflow(by: 4)
        guard !rowOverflow else { return nil }
        let (total, totalOverflow) = rowBytes.multipliedReportingOverflow(by: height)
        guard !totalOverflow else { return nil }
        return total
    }

    public static func encodeRGBA(width: Int, height: Int, pixels: [UInt8]) -> [UInt8]? {
        guard width > 0, height > 0,
              width <= Int(Int32.max),
              height <= Int(Int32.max),
              let w32 = UInt32(exactly: width),
              let h32 = UInt32(exactly: height),
              let expectedPixels = pixelBufferSize(width: width, height: height),
              pixels.count == expectedPixels else { return nil }
        let rowBytes = width * 4
        let (rawSize, rawOverflow) = (rowBytes + 1).multipliedReportingOverflow(by: height)
        guard !rawOverflow else { return nil }

        var raw = [UInt8]()
        raw.reserveCapacity(rawSize)
        for y in 0 ..< height {
            raw.append(0)
            let start = y * rowBytes
            raw.append(contentsOf: pixels[start ..< start + rowBytes])
        }

        var idat = [UInt8]()
        let blocks = raw.isEmpty ? 1 : (raw.count - 1) / maxStoredBlock + 1
        idat.reserveCapacity(2 + raw.count + blocks * 5 + 4)
        idat.append(0x78)
        idat.append(0x01)
        var offset = 0
        repeat {
            let remaining = raw.count - offset
            let len = min(remaining, maxStoredBlock)
            let isFinal: UInt8 = offset + len == raw.count ? 1 : 0
            idat.append(isFinal)
            let l16 = UInt16(len)
            let nl16 = ~l16
            idat.append(UInt8(l16 & 0xff))
            idat.append(UInt8(l16 >> 8))
            idat.append(UInt8(nl16 & 0xff))
            idat.append(UInt8(nl16 >> 8))
            idat.append(contentsOf: raw[offset ..< offset + len])
            offset += len
        } while offset < raw.count
        appendBE32(&idat, adler32(raw))

        var out = [UInt8]()
        out.reserveCapacity(signature.count + 25 + (idat.count + 12) + 12)
        out.append(contentsOf: signature)
        var ihdr = [UInt8]()
        ihdr.reserveCapacity(13)
        appendBE32(&ihdr, w32)
        appendBE32(&ihdr, h32)
        ihdr.append(contentsOf: [8, 6, 0, 0, 0])
        appendChunk(&out, type: [0x49, 0x48, 0x44, 0x52], data: ihdr)
        appendChunk(&out, type: [0x49, 0x44, 0x41, 0x54], data: idat)
        appendChunk(&out, type: [0x49, 0x45, 0x4e, 0x44], data: [])
        return out
    }

    private static func appendBE32(_ out: inout [UInt8], _ value: UInt32) {
        out.append(UInt8((value >> 24) & 0xff))
        out.append(UInt8((value >> 16) & 0xff))
        out.append(UInt8((value >> 8) & 0xff))
        out.append(UInt8(value & 0xff))
    }

    private static func appendChunk(_ out: inout [UInt8], type: [UInt8], data: [UInt8]) {
        appendBE32(&out, UInt32(data.count))
        let crcStart = out.count
        out.append(contentsOf: type)
        out.append(contentsOf: data)
        let crc = crc32(out, start: crcStart, count: type.count + data.count)
        appendBE32(&out, crc)
    }
}
