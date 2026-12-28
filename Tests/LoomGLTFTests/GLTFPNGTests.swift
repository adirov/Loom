import Foundation
import LoomUI
import LoomWireBytes
import XCTest
@testable import LoomGLTF

final class GLTFPNGTests: XCTestCase {
    private func png(_ width: Int, _ depth: Int, _ kind: UInt8, _ rows: [[UInt8]], _ distance: Int, filter: (Int) -> Int) -> [UInt8] {
        var raw: [UInt8] = []
        for (y, row) in rows.enumerated() {
            raw.append(UInt8(filter(y)))
            for (x, value) in row.enumerated() {
                let left = x < distance ? 0 : Int(row[x - distance])
                let above = y == 0 ? 0 : Int(rows[y - 1][x])
                let corner = x < distance || y == 0 ? 0 : Int(rows[y - 1][x - distance])
                let aim = left + above - corner
                let nearest = [left, above, corner].min { abs(aim - $0) < abs(aim - $1) } ?? 0
                let guesses: [Int] = [0, left, above, (left + above) / 2, nearest, 0]
                raw.append(value &- UInt8(guesses[filter(y)]))
            }
        }
        func number(_ value: Int, _ count: Int) -> [UInt8] { (0..<count).reversed().map { UInt8(truncatingIfNeeded: value >> ($0 * 8)) } }
        func chunk(_ name: String, _ body: [UInt8]) -> [UInt8] {
            let tagged = Array(name.utf8) + body
            return number(body.count, 4) + tagged + number(Int(LoomInflater.crc32(tagged[...])), 4)
        }
        var stored: [UInt8] = [0x78, 0x01, 1]
        for size in [raw.count, ~raw.count] { stored += [UInt8(truncatingIfNeeded: size), UInt8(truncatingIfNeeded: size >> 8)] }
        stored += raw + number(Int(checksum(raw)), 4)
        let header = number(width, 4) + number(rows.count, 4) + [UInt8(depth), kind, 0, 0, 0]
        var bytes: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        for (name, body) in [("IHDR", header), ("IDAT", stored), ("IEND", [])] { bytes += chunk(name, body) }
        return bytes
    }

    private func checksum(_ bytes: [UInt8]) -> UInt32 {
        let sums = bytes.reduce((low: 1, high: 0)) { sums, byte in
            let low = (sums.low + Int(byte)) % 65521
            return (low, (sums.high + low) % 65521)
        }
        return UInt32(sums.high << 16 | sums.low)
    }

    func testAdlerChecksumOfLongInput() {
        for count in [0, 1, 5551, 5552, 5553, 11104, 11105, 200_000] {
            let full = [UInt8](repeating: 255, count: count)
            XCTAssertEqual(LoomInflater.adler32(full), checksum(full), "\(count)")
            let mixed = (0..<count).map { UInt8(truncatingIfNeeded: ($0 &* 2_654_435_761) >> 13) }
            XCTAssertEqual(LoomInflater.adler32(mixed), checksum(mixed), "\(count)")
        }
    }
}
