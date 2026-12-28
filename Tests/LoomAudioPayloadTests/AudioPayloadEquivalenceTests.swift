import Foundation
@testable import LoomAudioPayload
import XCTest

final class AudioPayloadEquivalenceTests: XCTestCase {
    func testAACFiltersCoverHighOrdersAndShortWindows() throws {
        func makePacket(isShort: Bool, order: Int, isReversed: Bool) -> [UInt8] {
            SoundBuilder.packet { bits in
                bits.write(0, 3)
                bits.write(0, 4)
                bits.write(188, 8)
                bits.write(0, 1)
                bits.write(isShort ? 2 : 0, 2)
                bits.write(0, 1)
                if isShort {
                    bits.write(3, 4)
                    bits.write(127, 7)
                    bits.write(1, 4)
                    bits.write(3, 3)
                    bits.write(0, 3)
                } else {
                    bits.write(10, 6)
                    bits.write(0, 1)
                    bits.write(1, 4)
                    bits.write(10, 5)
                    bits.write(0, 10)
                }
                bits.write(0, 1)
                bits.write(1, 1)
                if isShort {
                    for window in 0..<8 {
                        if window == 0 {
                            bits.write(1, 1)
                            bits.write(1, 1)
                            bits.write(2, 4)
                            bits.write(order, 3)
                            bits.write(isReversed ? 1 : 0, 1)
                            bits.write(0, 1)
                            for index in 0..<order { bits.write(index.isMultiple(of: 2) ? 1 : 15, 4) }
                        } else {
                            bits.write(0, 1)
                        }
                    }
                } else {
                    bits.write(1, 2)
                    bits.write(1, 1)
                    bits.write(47, 6)
                    bits.write(order, 5)
                    bits.write(isReversed ? 1 : 0, 1)
                    bits.write(0, 1)
                    for index in 0..<order { bits.write(index.isMultiple(of: 2) ? 1 : 15, 4) }
                }
                bits.write(0, 1)
                let count = isShort ? 24 : 10
                for index in 0..<count {
                    if index == 2 { bits.write(16, 5) } else { bits.write(0, 1) }
                }
            }
        }
        let cookie = SoundBuilder.descriptor(SoundBuilder.setup(channels: 1))
        for isReversed in [false, true] {
            for order in [1, 4, 8, 12] {
                let packet = makePacket(isShort: false, order: order, isReversed: isReversed)
                let data = SoundBuilder.coreAudio("aac ", cookie: cookie, packets: [packet, packet], frames: 2048, channels: 1)
                let payload = try LoomAudioPayload.decodeFile(data, limits: .plugin)
                XCTAssertEqual(payload.frames, 2048)
                XCTAssertNoThrow(try payload.validate(limits: .plugin))
            }
            for order in [1, 4, 7] {
                let packet = makePacket(isShort: true, order: order, isReversed: isReversed)
                let data = SoundBuilder.coreAudio("aac ", cookie: cookie, packets: [packet, packet], frames: 2048, channels: 1)
                let payload = try LoomAudioPayload.decodeFile(data, limits: .plugin)
                XCTAssertEqual(payload.frames, 2048)
                XCTAssertNoThrow(try payload.validate(limits: .plugin))
            }
        }
    }
}
