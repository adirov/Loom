import LoomCompiler
@testable import LoomCore
import XCTest

final class ShaderBridgeTests: XCTestCase {
    func testSamplerMayRunAnotherMachine() throws {
        let program = try LoomShaderLanguage.compile("LOOM_FILL(s) { return inputs.sample0(position); }", name: "s")
        let outer = try LoomShaderMachine(program), inner = try LoomShaderMachine(program)
        inner.sampler = { _, _, _ in SIMD4(1, 2, 3, 4) }
        outer.sampler = { _, _, _ in inner.run() }
        XCTAssertEqual(outer.run(), SIMD4(1, 2, 3, 4))
    }

    func testSamplersStaySeparateBeyondTheFirstTable() throws {
        let program = try LoomShaderLanguage.compile("LOOM_FILL(s) { return inputs.sample0(position); }", name: "s")
        let machines = try (0..<70).map { i in
            let m = try LoomShaderMachine(program)
            m.sampler = { _, _, _ in SIMD4(repeating: Float(i)) }
            return m
        }
        for (i, m) in machines.enumerated() { XCTAssertEqual(m.run(), SIMD4(repeating: Float(i))) }
    }

    func testFrameUsesEveryPixelAndRejectsOverBudgetWork() throws {
        let source = "LOOM_FILL(s) { return half4(position, u.time, u.args[0].x); }"
        let program = try LoomShaderLanguage.compile(source, name: "s")
        let machine = try LoomShaderMachine(program)
        machine.set(.time, SIMD4(7, 0, 0, 0))
        machine.setArgument(0, SIMD4(0.25, 0, 0, 0))
        var pixels = [SIMD4<Float>](repeating: .zero, count: 33)
        let budget = machine.cost * 33
        for limit in [budget.nextDown, .infinity, .nan] {
            XCTAssertFalse(machine.draw(width: 11, height: 3, budget: limit, into: &pixels))
        }
        XCTAssertFalse(machine.draw(width: Int.max, height: 2, budget: budget, into: &pixels))
        XCTAssertTrue(machine.draw(width: 11, height: 3, budget: budget, into: &pixels))
        for i in pixels.indices {
            XCTAssertEqual(pixels[i], SIMD4(Float(i % 11) + 0.5, Float(i / 11) + 0.5, 7, 0.25))
        }
        let other = try LoomShaderMachine(program)
        XCTAssertEqual(other.run(), .zero)
        XCTAssertEqual(machine.run().w, 0.25)
    }

    func testChangingACopyLeavesTheOriginalProgramAndItsWorkersAlone() throws {
        let first = try LoomShaderLanguage.compile("LOOM_FILL(s) { return half4(1); }", name: "s")
        let second = try LoomShaderLanguage.compile("LOOM_FILL(s) { return half4(2); }", name: "s")
        var decoded = try LoomShaderProgram(value: first.value)
        XCTAssertEqual(decoded, first)
        let original = try LoomShaderMachine(decoded)
        decoded.functions = second.functions
        XCTAssertEqual(decoded.metalSource(name: "s"), second.metalSource(name: "s"))
        XCTAssertEqual(try LoomShaderMachine(decoded).run(), SIMD4(repeating: 2))
        XCTAssertEqual(original.run(), SIMD4(repeating: 1))
        XCTAssertTrue(decoded.metalSource(name: "invalid name").isEmpty)
        decoded.functions = []
        XCTAssertThrowsError(try decoded.validate())
        XCTAssertTrue(decoded.wgslSource().isEmpty)
    }

    func testCoverageRestoresTheActualRegisters() throws {
        let source = "LOOM_PLACE(p) { return float4x4(u.args[0], float4(u.time), float4(instance.index), float4(1)); }"
        let m = try LoomShaderMachine(LoomShaderLanguage.compile(source, name: "p"))
        m.setArgument(0, SIMD4(7, 9, 3, 0.1))
        m.set(.time, SIMD4(23, 0, 0, 0))
        m.set(.instanceIndex, SIMD4(33, 0, 0, 0))
        let saved = m.place()
        XCTAssertEqual(saved[4], 23)
        XCTAssertEqual(saved[8], 33)
        var check = try XCTUnwrap(LoomPlacedSpriteCoverage(width: 64, height: 64, size: SIMD2(64, 64)))
        var args = [SIMD4<Float>](repeating: .zero, count: 8)
        args[0] = SIMD4(16, 16, 2, 0)
        XCTAssertTrue(check.add(placer: m, count: 1, time: 2, arguments: args))
        XCTAssertEqual(m.place(), saved)
        args[0] = SIMD4(32, 32, 64, 0)
        XCTAssertFalse(check.add(placer: m, count: 1, time: 3, arguments: args))
        XCTAssertEqual(m.place(), saved)
    }

    func testOverlappingSpritesRemainVisibleWhenMovementStops() throws {
        let f = try LoomShaderMachine(LoomShaderLanguage.compile("LOOM_INSTANCE(s) { return half4(1, 0, 0, 1); }", name: "s"))
        let source = "LOOM_PLACE(p) { return float4x4(float4(u.size * 0.5, u.size.x, 0), float4(0), float4(0), float4(1)); }"
        let p = try LoomShaderMachine(LoomShaderLanguage.compile(source, name: "p"))
        for side in [128, 384] {
            var pixels = [SIMD4<Float>](repeating: .zero, count: side * side)
            XCTAssertTrue(LoomPlacedSprites.draw(fragment: f, placer: p, count: 114, size: SIMD2(384, 384), width: side, height: side,
                                                 time: 0, arguments: [], into: &pixels))
            XCTAssertTrue(pixels.allSatisfy { $0 == SIMD4(1, 0, 0, 1) })
        }
        let layer = try XCTUnwrap(LoomPlacedSpriteLayer(width: 384, height: 384))
        XCTAssertFalse(LoomPlacedSprites.draw(fragment: f, placer: f, count: 1, size: SIMD2(384, 384), width: 384, height: 384,
                                              time: 0, arguments: [], into: layer))
        XCTAssertEqual(layer.allocatedPixels, 0)
    }

    func testAtlasUsesBgraFilteringAndPremultipliedTint() {
        var quad: [Float] = [0.5, 0.5, 1, 1, 1, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]
        let texture: [UInt8] = [0, 0, 255, 255, 255, 0, 0, 255]
        let work = LoomShaderMachine.workload(quad, width: 1, height: 1, size: SIMD2(1, 1))
        XCTAssertEqual(work.count, 1)
        XCTAssertEqual(work.boxes, 1)
        XCTAssertEqual(work.covered, 1)
        func paint(_ linear: Bool, _ ink: [SIMD4<Float>] = []) -> [UInt8] {
            var color = [SIMD4<Float>.zero]
            XCTAssertTrue(LoomShaderMachine.drawRecords(quad, fragment: nil, width: 1, size: SIMD2(1, 1), arguments: ink, time: 0,
                                                        texture: texture, columns: 2, linear: linear, into: &color))
            return LoomShaderMachine.bgra(color)
        }
        XCTAssertEqual(paint(false), [255, 0, 0, 255])
        XCTAssertEqual(paint(true), [128, 0, 128, 255])
        quad[6] = 0.5
        XCTAssertEqual(paint(true, [SIMD4(0, 1, 0, 0.5)]), [0, 64, 0, 64])
        quad[5] = .nan
        XCTAssertEqual(paint(true), [0, 0, 0, 0])
        XCTAssertEqual(LoomShaderMachine.bgra([SIMD4(1, 0, 0, 0.5)], covers: false), [0, 0, 255, 128])
    }

    func testPackedInstancesUseTheirCellAndBlendInOrder() throws {
        let source = "LOOM_INSTANCE(s) { return half4(instance.cellUV, instance.index, 0.5); }"
        let m = try LoomShaderMachine(LoomShaderLanguage.compile(source, name: "s"))
        let quad: [Float] = [1, 0.5, 2, 1, 1, 0, 1, 0, 0.25, 0, 0.5, 1, 0, 0, 0, 0, 0, 0, 0, 0]
        var pixels = [SIMD4<Float>](repeating: .zero, count: 2)
        XCTAssertTrue(m.drawRecords(quad + quad, width: 2, size: SIMD2(2, 1), arguments: [], time: 0, into: &pixels))
        XCTAssertEqual(pixels, [SIMD4(0.5625, 0.75, 1, 0.75), SIMD4(0.9375, 0.75, 1, 0.75)])
    }

    func testPackedInstanceBlendsOverThePictureAndLeavesItsNeighbourAlone() throws {
        let source = "LOOM_INSTANCE(s) { return half4(0.5, 0, 0, 0.5); }"
        let m = try LoomShaderMachine(LoomShaderLanguage.compile(source, name: "s"))
        let quad: [Float] = [0.5, 0.5, 1, 1, 1, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]
        var pixels = [SIMD4<Float>](repeating: SIMD4(0, 0, 1, 1), count: 2)
        XCTAssertTrue(m.drawRecords(quad, width: 2, size: SIMD2(2, 1), arguments: [], time: 0, into: &pixels))
        XCTAssertEqual(pixels, [SIMD4(0.5, 0, 0.5, 1), SIMD4(0, 0, 1, 1)])
    }

    func testThinTurnedInstancePaysForItsAreaAndNotTheWholeBox() throws {
        let source = "LOOM_INSTANCE(s) { float a = 0; for (int i = 0; i < 455; i++) { a += 1; } return half4(a, 0, 0, 1); }"
        let m = try LoomShaderMachine(LoomShaderLanguage.compile(source, name: "s"))
        var quad: [Float] = [256, 256, 724, 0.5, 1, .pi / 4, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]
        var pixels = [SIMD4<Float>](repeating: .zero, count: 512 * 512)
        XCTAssertGreaterThan(m.cost * Double(pixels.count), 600_000_000)
        XCTAssertTrue(m.drawRecords(quad, width: 512, size: SIMD2(512, 512), arguments: [], time: 0, into: &pixels))
        XCTAssertEqual(pixels.filter { $0 == SIMD4(1, 0, 0, 1) }.count, 512)
        let before = pixels
        quad[3] = 724
        XCTAssertFalse(m.drawRecords(quad, width: 512, size: SIMD2(512, 512), arguments: [], time: 0, into: &pixels))
        XCTAssertEqual(pixels, before)
    }
}
