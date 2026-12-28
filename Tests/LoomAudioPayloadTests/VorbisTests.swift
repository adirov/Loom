import Foundation
@testable import LoomAudioPayload
import XCTest

final class VorbisTests: XCTestCase {
    private func decode(_ bytes: [UInt8], limits: LoomAudioLimits = .plugin) throws -> LoomAudioPayload { try LoomAudioPayload.decodeFile(Data(bytes), limits: limits) }

    private func reject(_ bytes: [UInt8], _ expected: LoomAudioPayloadError = .badFormat, limits: LoomAudioLimits = .plugin, line: UInt = #line) {
        XCTAssertThrowsError(try decode(bytes, limits: limits), line: line) { XCTAssertEqual($0 as? LoomAudioPayloadError, expected, line: line) }
    }

    private func file(_ setup: [UInt8] = VorbisBuilder.setup(), header: [UInt8] = VorbisBuilder.header()) -> [UInt8] {
        let sounds = VorbisBuilder.sounds(count: 8, seed: 5)
        return OggBuilder.file([header, VorbisBuilder.comment, setup] + sounds, frames: VorbisBuilder.frames(sounds))
    }

    func testEncodedSoundsMatchTheReferenceDecoder() throws {
        for (data, values, rate, channels, frames, step) in [(VorbisSamples.joint, VorbisSamples.jointValues, 44100, 2, 5292, 397), (VorbisSamples.low, VorbisSamples.lowValues, 8000, 1, 900, 78)] {
            let payload = try decode([UInt8](data))
            XCTAssertEqual([payload.sampleRate, payload.channels, payload.frames], [rate, channels, frames])
            for (index, value) in values.enumerated() where index * step + 7 < frames { XCTAssertEqual(payload.samples[index % channels * frames + index * step + 7], value, accuracy: 1e-6) }
        }
    }

    func testAnEncodedToneStartsOnTheSameSample() throws {
        let samples = try decode([UInt8](VorbisSamples.low)).samples
        for index in 40..<860 { XCTAssertEqual(samples[index], 0.4 * sin(Float(index) * 0.3), accuracy: 0.05, "\(index)") }
    }

    func testEveryPartOfTheFormatMatchesTheReferenceDecoder() throws {
        for (index, values) in VorbisSamples.handMade.enumerated() {
            let payload = try decode(VorbisBuilder.file(channels: index + 1, seed: UInt64(index + 1) * 977))
            for (frame, channel, value) in values { XCTAssertEqual(payload.samples[channel * payload.frames + frame], value, accuracy: 1e-4, "\(frame) of \(channel)") }
        }
    }

    func testPacketsMayBeSplitBetweenPages() throws {
        let sounds = VorbisBuilder.sounds(count: 12, seed: 3), frames = VorbisBuilder.frames(sounds), whole = try decode(VorbisBuilder.file(channels: 1, count: 12, seed: 3))
        for perPage in [1, 3, 12] { XCTAssertEqual(try decode(VorbisBuilder.file(channels: 1, count: 12, seed: 3, perPage: perPage)), whole) }
        let packets = [VorbisBuilder.comment, VorbisBuilder.setup()] + sounds
        let sizes = packets.flatMap { [UInt8](repeating: 255, count: $0.count / 255) + [UInt8($0.count % 255)] }, body = packets.flatMap { $0 }
        var ogg = OggBuilder(), other = OggBuilder(), place = 0, isInside = false
        other.serial = 8
        other.page([Array("fishead".utf8)], granule: 0, kind: 2)
        ogg.page([VorbisBuilder.header()], granule: 0, kind: 2)
        ogg.bytes = other.bytes + ogg.bytes
        for (index, size) in sizes.enumerated() {
            let end = place + Int(size), isLast = index == sizes.count - 1
            ogg.page(sizes: [size], Array(body[place..<end]), granule: isLast ? frames[11] : -1, kind: (isInside ? 1 : 0) | (isLast ? 4 : 0))
            (place, isInside) = (end, size == 255)
            other.bytes = []
            other.page([[1, 2, 3]], granule: index)
            ogg.bytes += other.bytes
        }
        XCTAssertEqual(try decode(ogg.bytes), whole)
        XCTAssertEqual(try decode(ogg.bytes + [1, 2, 3]), whole)
        reject(ogg.bytes + VorbisBuilder.file(channels: 1, seed: 3))
        other.bytes = []
        other.page([VorbisBuilder.header()], granule: 0, kind: 2)
        let file = VorbisBuilder.file(channels: 1, count: 12, seed: 3), pages = file.indices.filter { file[$0...].starts(with: "OggS".utf8) }
        func split(_ place: Int) -> [UInt8] { [Array(file[..<place]), other.bytes, Array(file[place...])].flatMap { $0 } }
        XCTAssertEqual(try decode(split(pages[1])), whole)
        for page in pages[2...] { reject(split(page)) }
    }

    func testEmptyPacketsAreSkipped() throws {
        let sounds = VorbisBuilder.sounds(count: 6, seed: 9), frames = VorbisBuilder.frames(sounds), headers = [VorbisBuilder.header(), VorbisBuilder.comment, VorbisBuilder.setup()]
        let whole = try decode(OggBuilder.file(headers + sounds, frames: frames))
        XCTAssertEqual(try decode(OggBuilder.file(headers + [[]] + sounds[..<3] + [[]] + sounds[3...], frames: [0] + frames[..<3] + [frames[2]] + frames[3...])), whole)
    }

    func testPositionsCutTheStartAndTheEnd() throws {
        let whole = try decode(VorbisBuilder.file(channels: 2, seed: 21))
        func part(_ range: Range<Int>) -> [Float] { (0..<2).flatMap { whole.channel($0).dropFirst(range.lowerBound).prefix(range.count) } }
        for (shift, cut) in [(0, 0), (0, 37), (-50, 0), (-50, 37), (9000, 0), (9000, 37)] {
            let payload = try decode(VorbisBuilder.file(channels: 2, seed: 21, shift: shift, cut: cut)), start = max(0, -shift)
            XCTAssertEqual(payload.frames, whole.frames - start - cut)
            XCTAssertEqual(payload.samples, part(start..<(whole.frames - cut)))
        }
        XCTAssertEqual(try decode(VorbisBuilder.file(channels: 2, seed: 21, cut: -500)).frames, whole.frames)
        reject(VorbisBuilder.file(channels: 2, seed: 21, cut: whole.frames))
        reject(VorbisBuilder.file(channels: 2, seed: 21, cut: Int.max))
    }

    func testDamagedAndShortFilesAreRefused() throws {
        let file = file(), pages = file.indices.filter { file[$0...].starts(with: "OggS".utf8) }
        let short = try decode(Array(file[..<pages[3]])), otherStream = (pages[3] + 14)..<(pages[3] + 18)
        for index in file.indices {
            var damaged = file
            damaged[index] ^= 1 << UInt8(index % 8)
            if otherStream.contains(index) {
                XCTAssertEqual(try decode(damaged), short)
            } else {
                XCTAssertThrowsError(try decode(damaged), "byte \(index)")
            }
            if !pages.dropFirst(3).contains(index) { XCTAssertThrowsError(try decode(Array(file[..<index])), "\(index) bytes") }
        }
        XCTAssertLessThan(short.frames, try decode(file).frames)
        reject(Array(file[..<pages[1]]) + file[pages[2]...])
        reject(Array(file[pages[1]...]), .badMagic)
        reject(Array("OggS".utf8), .truncated)
    }

    func testAnyFieldsOfTheHeadersAreReadOrRefused() {
        let setup = VorbisBuilder.setup(channels: 2), header = VorbisBuilder.header(channels: 2)
        var read = 0
        for bit in 0..<(setup.count * 8) {
            var damaged = setup
            damaged[bit / 8] ^= 1 << UInt8(bit % 8)
            guard let payload = try? decode(file(damaged, header: header)) else { continue }
            read += 1
            XCTAssertNoThrow(try payload.validate(limits: .plugin), "bit \(bit)")
        }
        XCTAssertGreaterThan(read, 100)
        for count in 0..<setup.count { XCTAssertThrowsError(try decode(file(Array(setup[..<count]), header: header)), "\(count) bytes") }
    }

    func testImpossibleHeadersAreRefused() {
        XCTAssertNoThrow(try decode(file()))
        reject(file(header: VorbisBuilder.header(version: 1)), .unsupportedVersion)
        for header in [VorbisBuilder.header(channels: 0), VorbisBuilder.header(rate: 0), VorbisBuilder.header(short: 5), VorbisBuilder.header(short: 9), VorbisBuilder.header(long: 14), VorbisBuilder.header(end: 0),
                       VorbisBuilder.header(rate: 4000), VorbisBuilder.header(rate: 96000)] { reject(file(header: header)) }
        reject(file(VorbisBuilder.setup(channels: 3), header: VorbisBuilder.header(channels: 3)))
        XCTAssertNoThrow(try decode(file(VorbisBuilder.setup(channels: 2, couples: 8), header: VorbisBuilder.header(channels: 2))))
        reject(file(VorbisBuilder.setup(channels: 2, couples: 9), header: VorbisBuilder.header(channels: 2)))
        reject(OggBuilder.file([VorbisBuilder.header(), VorbisBuilder.setup(), VorbisBuilder.comment, [0]], frames: [0]))
        reject(OggBuilder.file([VorbisBuilder.header(), VorbisBuilder.comment, VorbisBuilder.setup(), [1]], frames: [0]))
        reject(OggBuilder.file([VorbisBuilder.header(), VorbisBuilder.comment, VorbisBuilder.setup(), [28]], frames: [0]))
        reject(OggBuilder.file([VorbisBuilder.header(), VorbisBuilder.comment, VorbisBuilder.setup(), [0]], frames: [0]))
        reject(OggBuilder.file([Array("OpusHead".utf8), [0], [0], [0]], frames: [0]), .badMagic)
    }

    func testLimitsAreCheckedBeforeTheMemoryIsTaken() throws {
        func setup(_ fields: [(Int, Int)]) -> [UInt8] {
            var bits = VorbisBuilder(kind: 5)
            bits.write([(255, 8), (0x564342, 24)] + fields + [(0, 48), (0, 48)])
            return bits.bytes
        }
        for (dimensions, entries) in [(1, 1 << 24 - 1), (65535, 1 << 20), (65535, 1 << 10), (5, 1 << 20)] {
            let width = VorbisBuilder.width(entries), length = min(width - 1, 31)
            reject(file(setup([(dimensions, 16), (entries, 24), (1, 1), (length - 1, 5), (entries, width), (1, 4)])))
        }
        let long = VorbisBuilder.file(channels: 1, count: 1200, seed: 4), frames = try decode(long).frames
        reject(long, .limitExceeded, limits: .untrusted)
        let damaged = VorbisBuilder.sounds(count: 1200, seed: 4).map { Array($0.prefix(1)) }
        reject(OggBuilder.file([VorbisBuilder.header(), VorbisBuilder.comment, VorbisBuilder.setup()] + damaged, frames: VorbisBuilder.frames(damaged)), .limitExceeded, limits: LoomAudioLimits(maxFileBytes: long.count, maxSeconds: 1, maxPayloadBytes: 1 << 20))
        reject(long, .limitExceeded, limits: LoomAudioLimits(maxFileBytes: long.count, maxSeconds: 60, maxPayloadBytes: frames * 4 + 15))
        XCTAssertNoThrow(try decode(long, limits: LoomAudioLimits(maxFileBytes: long.count, maxSeconds: 60, maxPayloadBytes: frames * 4 + 16)))
    }

    func testASparseBookWithValuesStillGivesItsEntryNumbers() throws {
        let sounds = VorbisBuilder.sounds(count: 12, seed: 977)
        let file = OggBuilder.file([VorbisBuilder.header(channels: 2), VorbisBuilder.comment, VorbisBuilder.setup(channels: 2, isSparse: true)] + sounds, frames: VorbisBuilder.frames(sounds))
        let payload = try decode(file)
        XCTAssertEqual(payload.frames, 1120)
        for (frame, channel, value) in [(949, 0, -0.0127683915), (1106, 0, 0.47505823), (122, 1, 0.0050525796), (175, 1, 0.01593799), (1105, 1, -3.7206933)] as [(Int, Int, Float)] {
            XCTAssertEqual(payload.samples[channel * payload.frames + frame], value, accuracy: 1e-5, "\(frame) of \(channel)")
        }
    }

    func testOggChecksumCoversEveryTailRemainder() throws {
        let headers = [VorbisBuilder.header(), VorbisBuilder.comment, VorbisBuilder.setup()]
        for extra in 0..<4 {
            let sound = VorbisBuilder.sound(mode: 0, isLong: false, [UInt8](repeating: 0x3c, count: 10 + extra))
            let bytes = OggBuilder.file(headers + [sound, sound], frames: VorbisBuilder.frames([sound, sound]), perPage: 1)
            let decoded = try decode(bytes)
            XCTAssertGreaterThan(decoded.frames, 0)
            var bad = bytes
            bad[bytes.count - 1] ^= 1
            reject(bad)
        }
    }
}
