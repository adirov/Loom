@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import Foundation
import XCTest

final class SceneVignetteDriverTests: XCTestCase {
    private final class Stage {
        let runtime: LoomTestPage
        let driver = SceneDriver3D(trust: .app)

        init(asciiAsArgument: Bool = false) throws {
            let asciiArgument = asciiAsArgument ? ", ascii: asciiMode" : ""
            let asciiModifier = asciiAsArgument ? "" : ".ascii(asciiMode)"
            runtime = LoomTestPage(document: try LoomCompiler.compile("""
            state shade = 0.0
            state linearMode = false
            state asciiMode = false
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#ffffff", shadows: false, vignette: shade, linear: linearMode\(asciiArgument)) {
                Mesh(.box).material(.unlit("#e5484d"))
            }.frame(width: 100, height: 100)\(asciiModifier)
            """), trust: .app)
            sync()
        }

        func sync() {
            var container = runtime.root.kind == .scene3D ? runtime.root : nil
            runtime.root.forEachDescendant { if $0.kind == .scene3D { container = $0 } }
            guard let container else { XCTFail("missing real scene"); return }
            container.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
            driver.sync(container)
        }

        func draw(width: Int = 100, height: Int = 100) -> Bool {
            driver.draw(width: width, height: height)
        }

        func asciiValue() -> Value? {
            var container = runtime.root.kind == .scene3D ? runtime.root : nil
            runtime.root.forEachDescendant { if $0.kind == .scene3D { container = $0 } }
            return container?.style.scene3d.asRecord?["ascii"]
        }
    }

    private func expected(_ original: [UInt8], width: Int, height: Int, intensity: Double) -> [UInt8] {
        var result = original
        for y in 0..<height {
            for x in 0..<width {
                let u = (Double(x) + 0.5) / Double(width) - 0.5
                let v = ((Double(y) + 0.5) / Double(height) - 0.5) * 1.12
                let r = hypot(u, v)
                let t = min(1.0, max(0.0, (r - 0.3) / 0.49))
                let multiplier = 1 - intensity * t * t * (3 - 2 * t)
                let at = (y * width + x) * 4
                for c in at..<at + 3 { result[c] = UInt8((Double(original[c]) * multiplier).rounded(.toNearestOrEven)) }
            }
        }
        return result
    }

    private func match(_ actual: [UInt8], _ reference: [UInt8], file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(actual.count, reference.count, file: file, line: line)
        guard actual.count == reference.count else { return }
        let maxDifference = zip(actual, reference).reduce(0) { max($0, abs(Int($1.0) - Int($1.1))) }
        XCTAssertLessThanOrEqual(maxDifference, 1, file: file, line: line)
        for i in stride(from: 3, to: actual.count, by: 4) {
            XCTAssertEqual(actual[i], reference[i], file: file, line: line)
        }
    }

    func testVignetteChangesActualSceneCornersAndPreservesCenterAndAlpha() throws {
        let stage = try Stage()
        XCTAssertTrue(stage.draw())
        let before = stage.driver.pixels
        XCTAssertEqual(before.count, 100 * 100 * 4)
        guard before.count == 100 * 100 * 4 else { return }
        XCTAssertGreaterThan(Set(before).count, 2)
        XCTAssertEqual(Array(before[0..<4]), [255, 255, 255, 255])
        XCTAssertFalse(stage.driver.wantsClock)
        stage.runtime.set("shade", .double(1))
        stage.sync()
        XCTAssertTrue(stage.draw())
        let after = stage.driver.pixels
        XCTAssertTrue(after != before, "PORTABLE_VIGNETTE_REQUIRED actual Scene3D ignored vignette")
        match(after, expected(before, width: 100, height: 100, intensity: 1))
        XCTAssertEqual(after[3], 255)
        XCTAssertLessThanOrEqual(abs(Int(after[0]) - 7), 1)
        let at = (50 * 100 + 50) * 4
        XCTAssertEqual(after[at..<at + 4], before[at..<at + 4])
        XCTAssertFalse(stage.driver.wantsClock)
        stage.sync()
        XCTAssertFalse(stage.draw())
        stage.runtime.set("shade", .double(0.4))
        stage.sync()
        XCTAssertTrue(stage.draw())
        match(stage.driver.pixels, expected(before, width: 100, height: 100, intensity: 0.4))
        stage.runtime.set("shade", .double(0))
        stage.sync()
        XCTAssertTrue(stage.draw())
        XCTAssertEqual(stage.driver.pixels, before)
    }

    func testVignetteConfigurationResizeAndRelease() throws {
        let stage = try Stage()
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        let base = stage.driver.pixels
        XCTAssertEqual(base.count, 31 * 23 * 4)
        stage.runtime.set("shade", .double(2))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        let enabled = stage.driver.pixels
        match(enabled, expected(base, width: 31, height: 23, intensity: 1))
        XCTAssertTrue(enabled != base)
        let bytes = stage.driver.bufferBytes
        stage.runtime.set("linearMode", .bool(true))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        let linear = stage.driver.pixels
        stage.runtime.set("shade", .double(0))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        XCTAssertEqual(stage.driver.pixels, linear)
        stage.runtime.set("shade", .double(2))
        stage.runtime.set("linearMode", .bool(false))
        stage.runtime.set("asciiMode", .bool(true))
        stage.sync()
        XCTAssertEqual(stage.asciiValue()?.asRecord?["enabled"], .bool(true))
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        XCTAssertEqual(stage.driver.pixels, base)
        stage.runtime.set("asciiMode", .bool(false))
        stage.sync()
        XCTAssertEqual(stage.asciiValue()?.asRecord?["enabled"], .bool(false))
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        XCTAssertEqual(stage.driver.pixels, enabled)
        XCTAssertEqual(Double(stage.driver.bufferBytes), Double(bytes), accuracy: 256)
        stage.driver.release()
        XCTAssertLessThan(stage.driver.bufferBytes, 1000)
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        XCTAssertEqual(stage.driver.pixels, enabled)
        XCTAssertTrue(stage.draw(width: 97, height: 129))
        let resized = stage.driver.pixels
        stage.runtime.set("shade", .double(-1))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 97, height: 129))
        match(resized, expected(stage.driver.pixels, width: 97, height: 129, intensity: 1))
        XCTAssertFalse(stage.driver.wantsClock)
    }

    func testOrdinaryVignetteIgnoresEnabledASCIIRecordsButKeepsDisabledRecords() throws {
        let stage = try Stage(asciiAsArgument: true)
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        let base = stage.driver.pixels
        stage.runtime.set("shade", .double(1))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 31, height: 23))
        let enabled = stage.driver.pixels
        XCTAssertTrue(enabled != base)
        let records: [(Value, Bool)] = [
            (.record(["enabled": .bool(false), "cell": .list([.int(6), .int(10)])]), true),
            (.record(["enabled": .bool(true), "cell": .list([.int(6), .int(10)])]), false),
            (.record(["cell": .list([.int(6), .int(10)])]), false),
            (.record([:]), false),
            (.bool(true), false),
            (.bool(false), true),
            (.null, true)
        ]
        for (value, ordinary) in records {
            stage.runtime.set("asciiMode", value)
            stage.sync()
            XCTAssertEqual(stage.asciiValue() ?? .null, value)
            _ = stage.draw(width: 31, height: 23)
            XCTAssertEqual(stage.driver.pixels, ordinary ? enabled : base)
        }
    }

    func testVignetteMultipliesCompositedEmitterSprites() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state shade = 0.0
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#ffffff", shadows: false, vignette: shade, paused: true) {
            Emitter3D(image: "spark", rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6).position([1.5, 1.5, 0])
        }.frame(width: 100, height: 100)
        """), trust: .app)
        let driver = SceneDriver3D(trust: .app)
        let sprite = try XCTUnwrap(SceneSprite3D(width: 1, height: 1, bgra: [0, 0, 255, 255]))
        func redraw(_ shade: Double) throws -> [UInt8] {
            runtime.set("shade", .double(shade))
            let element = try runtime.scene3D(100)
            driver.sync(element)
            XCTAssertTrue(driver.draw(width: 100, height: 100) { $0 == "spark" ? sprite : nil })
            XCTAssertFalse(driver.wantsClock)
            return driver.pixels
        }
        let base = try redraw(0)
        XCTAssertEqual(base.count, 100 * 100 * 4)
        guard base.count == 100 * 100 * 4 else { return }
        let reference = expected(base, width: 100, height: 100, intensity: 1)
        let red = try XCTUnwrap(stride(from: 0, to: base.count, by: 4).first {
            base[$0..<$0 + 4].elementsEqual([255, 0, 0, 255]) && reference[$0] < 250
        }, "Expected a real composited emitter pixel in the vignette region")
        let enabled = try redraw(1)
        XCTAssertEqual(enabled.count, base.count)
        guard enabled.count == base.count else { return }
        XCTAssertLessThan(enabled[red], base[red])
        match(enabled, reference)
        XCTAssertEqual(try redraw(0), base)
    }

    func testOrdinaryVignetteLeavesActualAsciiPassUnchanged() throws {
        let stage = try Stage(asciiAsArgument: true)
        XCTAssertTrue(stage.draw(width: 64, height: 64))
        let plain = stage.driver.pixels
        XCTAssertEqual(plain.count, 64 * 64 * 4)
        guard plain.count == 64 * 64 * 4 else { return }
        var glyphRequests = 0
        stage.driver.glyphMask = { _, w, h, _ in
            glyphRequests += 1
            var mask = [UInt8](repeating: 0, count: w * h)
            if !mask.isEmpty { mask[0] = 255 }
            return mask
        }
        let ascii: Value = .record([
            "enabled": .bool(true), "cell": .list([.int(8), .int(12)]),
            "ramp": .string("#"), "edges": .bool(false), "animate": .bool(false),
            "stars": .double(0), "crisp": .bool(true)
        ])
        stage.runtime.set("asciiMode", ascii)
        stage.sync()
        XCTAssertEqual(stage.asciiValue() ?? .null, ascii)
        XCTAssertTrue(stage.draw(width: 64, height: 64))
        let renderedAscii = stage.driver.pixels
        XCTAssertEqual(renderedAscii.count, plain.count)
        XCTAssertNotEqual(renderedAscii, plain)
        XCTAssertGreaterThan(glyphRequests, 0)
        let requests = glyphRequests
        stage.runtime.set("shade", .double(1))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 64, height: 64))
        XCTAssertEqual(stage.driver.pixels, renderedAscii)
        XCTAssertEqual(glyphRequests, requests)
        XCTAssertFalse(stage.driver.wantsClock)
        stage.runtime.set("asciiMode", .bool(false))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 64, height: 64))
        match(stage.driver.pixels, expected(plain, width: 64, height: 64, intensity: 1))
        stage.runtime.set("shade", .double(0))
        stage.sync()
        XCTAssertTrue(stage.draw(width: 64, height: 64))
        XCTAssertEqual(stage.driver.pixels, plain)
    }

}
