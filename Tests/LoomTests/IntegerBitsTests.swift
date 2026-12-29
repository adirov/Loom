import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class IntegerBitsTests: XCTestCase {
    private func run(_ expression: String, inputs: [[Int]]) throws -> [Value] {
        let doc = try LoomCompiler.compile("state inputs = []\nstate out = []\non run { out = map(inputs, v => \(expression)) }\nText(\"\")")
        var out: [Value] = []
        for start in stride(from: 0, to: inputs.count, by: 500) {
            let batch = inputs[start ..< min(inputs.count, start + 500)]
            let runtime = LoomTestPage(document: doc, initialState: ["inputs": .list(batch.map { .list($0.map { .int($0) }) })])
            _ = runtime.handle("run")
            out += runtime.value(of: "out")?.asList ?? []
        }
        return out
    }

    private struct Generator {
        var state: UInt64
        mutating func next() -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int(truncatingIfNeeded: state)
        }
    }

    private static func noise(_ a: Int, _ salt: Int) -> Double {
        var x = UInt32(truncatingIfNeeded: a &* 73_856_093 ^ salt &* 19_349_663)
        x ^= x >> 13
        x = x &* 0x5bd1_e995
        x ^= x >> 15
        return Double(x % 10_000) / 10_000.0
    }

    private static let alphabet = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789")

    func testBitOperationsMatchSwiftIntOnRandomInputs() throws {
        var generator = Generator(state: 11)
        var inputs: [[Int]] = []
        for k in 0 ..< 10_000 {
            let a = k % 3 == 0 ? generator.next() % 100_000 : generator.next()
            inputs.append([a, generator.next(), Int(UInt(bitPattern: generator.next()) % 70)])
        }
        let out = try run("[bitAnd(v[0], v[1]), bitOr(v[0], v[1]), bitXor(v[0], v[1]), shiftLeft(v[0], v[2]), shiftRight(v[0], v[2]), wrapMul(v[0], v[1]), hash32(v[0], v[1])]", inputs: inputs)
        XCTAssertEqual(out.count, inputs.count)
        for (input, value) in zip(inputs, out) {
            let (a, b, n) = (input[0], input[1], input[2])
            var x = UInt32(truncatingIfNeeded: a &* 73_856_093 ^ b &* 19_349_663)
            x ^= x >> 13
            x = x &* 0x5bd1_e995
            x ^= x >> 15
            let want: [Value] = [.int(a & b), .int(a | b), .int(a ^ b), .int(a << n), .int(a >> n), .int(a &* b), .int(Int(x))]
            XCTAssertEqual(value, .list(want), "\(input)")
        }
    }

    func testDocumentNoiseAndGlyphIndexMatchTheRecipientIntro() throws {
        var generator = Generator(state: 5)
        var inputs: [[Int]] = []
        for _ in 0 ..< 10_000 {
            inputs.append([abs(generator.next() % 1_000_000), abs(generator.next() % 80_000), abs(generator.next() % 200)])
        }
        let out = try run("[hash32(v[0], v[2]) % 10000 / 10000.0, bitAnd(bitXor(bitXor(wrapMul(v[0], 2654435761), wrapMul(v[1], 40503)), wrapMul(v[2], 97)), 2147483647) % 62]", inputs: inputs)
        XCTAssertEqual(out.count, inputs.count)
        for (input, value) in zip(inputs, out) {
            let (index, tick, salt) = (input[0], input[1], input[2])
            let hash = (index &* 2_654_435_761) ^ (tick &* 40_503) ^ (salt &* 97)
            let glyph = (hash & 0x7fff_ffff) % Self.alphabet.count
            guard case let .list(pair) = value, pair.count == 2 else { return XCTFail("\(value)") }
            XCTAssertEqual(pair[0].asDouble ?? -1, Self.noise(index, salt), accuracy: 1e-12, "\(input)")
            XCTAssertEqual(pair[1], .int(glyph), "\(input)")
        }
    }

    func testNonIntegersGiveNilAndArityIsChecked() throws {
        let out = try run("[bitAnd(1.5, 1), bitXor(\"a\", 1), bitOr(2.0, 1), shiftRight(-8, 1), bitAnd(true, 1), hash32(false, 1)]", inputs: [[0]])
        XCTAssertEqual(out.first, .list([.null, .null, .int(3), .int(-4), .null, .null]))
        XCTAssertThrowsError(try LoomCompiler.compile("Text(str(bitXor(1)))"))
    }
}
