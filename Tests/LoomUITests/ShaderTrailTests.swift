import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShaderTrailTests: XCTestCase {
    private static let source = #"""
    state quads = []
    state trails = []

    func pack(c) = round(c[0] * 255) * 65536 + round(c[1] * 255) * 256 + round(c[2] * 255)

    func blurred(s, x, alpha, cap, frame) {
        let pitch = cap * 0.8
        let vertical = min(abs(s.ty), pitch * 1.4)
        let travel = max(vertical, abs(s.tx))
        let haze = max(s.spread, s.spread - s.spt)
        let moving = travel > 0.01
        let span = max(travel, haze, moving ? s.soft : 0)
        let density = min(1, (1 / 90) / max(frame, 1 / 120))
        let n = span > 1 ? max(3, floor(min(2 + floor(span), 18) * density)) : 1
        let weights = map(range(n), i => 1 - 0.55 * (n > 1 ? i / (n - 1) * 2 - 1 : 0) * (n > 1 ? i / (n - 1) * 2 - 1 : 0))
        let total = sum(weights)
        let stretch = moving ? max(min(span, pitch * 1.4) / travel, 1) : 1
        let zoom = moving ? 0 : span / max(s.w, 1)
        return map(filter(range(n), i => alpha * weights[i] / total > 0.008),
            i => quad(s.t, x + s.tx * ((n > 1 ? i / (n - 1) : 1) - 1) * stretch + ((n > 1 ? i / (n - 1) : 1) - 0.5) * (s.spread + ((n > 1 ? i / (n - 1) : 1) - 1) * s.spt),
                s.y + s.ty * ((n > 1 ? i / (n - 1) : 1) - 1) * stretch, s.scale + ((n > 1 ? i / (n - 1) : 1) - 1) * s.st + ((n > 1 ? i / (n - 1) : 1) - 0.5) * zoom,
                alpha * weights[i] / total * s.color[3], pack(s.color), cap))
    }

    func quad(t, x, y, s, opacity, packed, cap) = ["glyph": t, "x": 32 + x, "y": 32 + y - cap * 0.45,
        "width": cap * 1.7 * max(s, 0.5) + 12, "height": cap * 1.8 * max(s, 0.5) + 12, "opacity": opacity, "args": [x, y, s, packed]]

    func largest(s) = max(s.scale, s.scale - s.st) + max(0.01, s.spread, s.spread - s.spt) / max(s.w, 1) / 2

    func trailed(s, x, alpha, cap, frame) = ["glyph": s.t, "x": 32 + x, "y": 32 + s.y - cap * 0.45,
        "width": cap * 1.7 * max(largest(s), 0.5) + 12, "height": cap * 1.8 * max(largest(s), 0.5) + 12, "opacity": alpha * s.color[3],
        "args": [x, s.y, s.scale, pack(s.color)],
        "trail": ["move": [s.tx, s.ty], "grow": s.st, "spread": [s.spread, s.spt], "soft": s.soft, "limit": cap * 0.8 * 1.4, "frame": frame, "width": s.w]]

    on run(sprites, cap, frame) {
        quads = map(sprites, s => blurred(s, s.x, s.alpha, cap, frame))
        trails = map(sprites, s => trailed(s, s.x, s.alpha, cap, frame))
    }

    Text("")
    """#

    private struct Generator {
        var state: UInt64
        mutating func next() -> Double {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Double(state >> 11) / Double(1 << 53)
        }
        mutating func between(_ low: Double, _ high: Double) -> Double { low + (high - low) * next() }
        mutating func zeroOr(_ low: Double, _ high: Double) -> Value { next() < 0.3 ? .int(0) : .double(between(low, high)) }
    }

    private func sprite(_ g: inout Generator) -> Value {
        .record([
            "t": .string(["1", "2", "8", ".", "T"][Int(g.next() * 5)]),
            "x": .double(g.between(-20, 300)), "y": .double(g.between(-40, 80)), "w": .double(g.between(0.5, 24)),
            "alpha": .double(g.next() < 0.2 ? 1 : g.between(0, 1)), "scale": .double(g.between(0.4, 1.5)),
            "tx": g.zeroOr(-30, 30), "ty": g.zeroOr(-60, 60), "st": g.zeroOr(-0.3, 0.3),
            "spread": g.zeroOr(0, 20), "spt": g.zeroOr(-6, 6), "soft": g.zeroOr(0, 12),
            "color": .list([.double(g.next()), .double(g.next()), .double(g.next()), .double(1)]),
        ])
    }

    func testATrailExpandsIntoTheCopiesTheDocumentWouldDraw() throws {
        let document = try LoomCompiler.compile(Self.source, trust: .app)
        var generator = Generator(state: 0x5EED)
        var copies = 0
        var blurred = 0
        for round in 0..<120 {
            let sprites = (0..<8).map { _ in sprite(&generator) }
            let cap = generator.between(10, 30)
            let frame = [1.0 / 120, 1.0 / 60, 1.0 / 30, 1.0 / 240, 0.013][round % 5]
            let runtime = LoomRule(document: document, trust: .untrusted)
            XCTAssertTrue(runtime.handle("run", [.list(sprites), .double(cap), .double(frame)]))
            let quads = try XCTUnwrap(runtime.value(of: "quads")?.asList)
            let trails = try XCTUnwrap(runtime.value(of: "trails")?.asList)
            XCTAssertEqual(quads.count, sprites.count, "round \(round)")
            for (index, trail) in trails.enumerated() {
                let expected = try XCTUnwrap(LoomShaderInstance.list(quads[index], limit: 64))
                let expanded = try XCTUnwrap(LoomShaderInstance.list(.list([trail]), limit: 64))
                XCTAssertEqual(expanded.count, expected.count, "sprite \(index) of round \(round)")
                guard expanded.count == expected.count else { continue }
                copies += expanded.count
                if expanded.count > 1 { blurred += 1 }
                for (old, new) in zip(expected, expanded) {
                    XCTAssertEqual(old.glyph, new.glyph)
                    XCTAssertEqual(old.cell, new.cell)
                    XCTAssertEqual(Array(old.values[4...10]).map(\.bitPattern), Array(new.values[4...10]).map(\.bitPattern), "sprite \(index) of round \(round)")
                    let oldBox = (old.values[0] - old.values[2] / 2, old.values[1] - old.values[3] / 2, old.values[0] + old.values[2] / 2, old.values[1] + old.values[3] / 2)
                    let newBox = (new.values[0] - new.values[2] / 2, new.values[1] - new.values[3] / 2, new.values[0] + new.values[2] / 2, new.values[1] + new.values[3] / 2)
                    XCTAssertLessThanOrEqual(newBox.0, oldBox.0 + 0.001)
                    XCTAssertLessThanOrEqual(newBox.1, oldBox.1 + 0.001)
                    XCTAssertGreaterThanOrEqual(newBox.2, oldBox.2 - 0.001)
                    XCTAssertGreaterThanOrEqual(newBox.3, oldBox.3 - 0.001)
                }
            }
        }
        XCTAssertGreaterThan(blurred, 300)
        XCTAssertGreaterThan(copies, 3000)
    }

    func testTrailsAreBoundedAndValidated() {
        let record = LoomRecord(["args": .list([.int(1), .int(2), .int(1), .int(0)]),
                                "trail": .record(["move": .list([.int(200), .int(0)]), "frame": .double(1.0 / 120)])])
        let one = LoomShaderInstance.list(.list([.record(record)]), limit: 100)
        XCTAssertEqual(one?.count, LoomShaderTrail.maxCopies)
        XCTAssertNil(LoomShaderInstance.list(.list(Array(repeating: .record(record), count: 6)), limit: 100), "copies count against the instance limit")
        XCTAssertNil(LoomShaderInstance.list(.list([.record(["trail": .record([:])])]), limit: 100), "a trail needs args with x, y and scale")
        var bad = record
        bad["trail"] = .record(["move": .list([.double(.nan), .int(0)])])
        XCTAssertNil(LoomShaderInstance.list(.list([.record(bad)]), limit: 100))
        var still = record
        still["trail"] = .record([:])
        XCTAssertEqual(LoomShaderInstance.list(.list([.record(still)]), limit: 100)?.count, 1)
    }
}
