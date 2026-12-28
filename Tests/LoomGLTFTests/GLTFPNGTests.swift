import Foundation
import LoomUI
import LoomWireBytes
import XCTest
@testable import LoomGLTF

final class GLTFPNGTests: XCTestCase {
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
