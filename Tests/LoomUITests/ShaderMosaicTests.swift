import AppKit
import CoreImage
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShaderMosaicTests: XCTestCase {
    private func pattern(width: Int, height: Int) throws -> CGImage {
        let ctx = try XCTUnwrap(LoomShaderState.context(width, height))
        for y in 0..<height {
            for x in 0..<width {
                ctx.setFillColor(CGColor(srgbRed: CGFloat(x) / CGFloat(width), green: CGFloat(y) / CGFloat(height), blue: CGFloat((x * 7 + y * 3) % 5) / 4, alpha: 1))
                ctx.fill(CGRect(x: x, y: y, width: 1, height: 1))
            }
        }
        return try XCTUnwrap(ctx.makeImage())
    }

    private func pixellated(_ image: CGImage, block: CGFloat) throws -> CGImage {
        let filter = try XCTUnwrap(CIFilter(name: "CIPixellate"))
        filter.setValue(CIImage(cgImage: image), forKey: kCIInputImageKey)
        filter.setValue(block, forKey: kCIInputScaleKey)
        filter.setValue(CIVector(x: block / 2, y: block / 2), forKey: kCIInputCenterKey)
        let output = try XCTUnwrap(filter.outputImage)
        let context = CIContext(options: [.workingColorSpace: NSNull(), .outputColorSpace: CGColorSpace(name: CGColorSpace.sRGB)!])
        return try XCTUnwrap(context.createCGImage(output, from: CGRect(x: 0, y: 0, width: image.width, height: image.height)))
    }

    private func maxDifference(_ a: [UInt8], _ b: [UInt8]) -> Int {
        zip(a, b).map { abs(Int($0) - Int($1)) }.max() ?? 0
    }

    func testValuesTextureSpec() {
        let spec = LoomShaderTextureSpec(.record(["values": .list([.double(0.5), .int(2)]), "width": .int(2), "height": .int(1)]))
        XCTAssertEqual(spec?.source, .values([0.5, 2], 2, 1))
        XCTAssertEqual(spec?.filter, .nearest)
        XCTAssertNil(LoomShaderTextureSpec(.record(["values": .list([.double(0.5)]), "width": .int(2), "height": .int(1)])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["values": .list([.string("a"), .int(1)]), "width": .int(2), "height": .int(1)])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["values": .list([.double(1)]), "width": .int(1), "height": .int(1), "asset": .string("x")])))
        XCTAssertTrue(LoomShaderCode.curated.contains("mosaic"))
        XCTAssertNoThrow(try LoomCompiler.compile(#"Rect().fill("red").layerEffect("mosaic", [4, 4], 0.08)"#, trust: .user))
        XCTAssertNoThrow(try LoomCompiler.compile("""
        let starts = map(range(24), (i) => 0.1 + 0.02 * (i % 6) + 0.05 * floor(i / 6))
        Image("avatar").frame(width: 60, height: 42).cornerRadius(21).clip()
            .layerEffect("mosaic", [6, 4], 0.08, [2, 4], [0.5, 0.5], textures: [["values": starts, "width": 6, "height": 4]], animated: true)
        """, trust: .app))
    }

    func testMosaicStagesMatchCIPixellateOnSquareCells() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let source = try pattern(width: 32, height: 32)
        let size = CGSize(width: 32, height: 32)
        func mosaic(_ time: Double) throws -> [UInt8] {
            bytes(try XCTUnwrap(LoomShaders.renderImage("mosaic", content: source, size: size, scale: 1, args: [.list([.int(4), .int(4)]), .double(0.1), .null, .list([.double(0.5), .double(0.5)])], time: time)))
        }
        XCTAssertLessThanOrEqual(maxDifference(try mosaic(0.05), bytes(try pixellated(source, block: 4))), 3, "first stage is CIPixellate at half the cell")
        XCTAssertLessThanOrEqual(maxDifference(try mosaic(0.15), bytes(try pixellated(source, block: 2))), 3, "second stage is CIPixellate at a quarter of the cell")
        XCTAssertLessThanOrEqual(maxDifference(try mosaic(0.25), bytes(source)), 1, "third stage is the sharp image")
    }

    func testMosaicBlocksStretchWithAnisotropicCells() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let source = try pattern(width: 48, height: 16)
        let out = bytes(try XCTUnwrap(LoomShaders.renderImage("mosaic", content: source, size: CGSize(width: 48, height: 16), scale: 1, args: [.list([.int(4), .int(2)]), .double(0.1)], time: 0)))
        func at(_ x: Int, _ y: Int) -> [UInt8] { Array(out[(y * 48 + x) * 4 ..< (y * 48 + x) * 4 + 4]) }
        XCTAssertEqual(at(0, 0), at(5, 3), "one coarse block spans half a 12 x 8 cell")
        XCTAssertNotEqual(at(5, 3), at(6, 3))
        XCTAssertNotEqual(at(5, 3), at(5, 4))
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testPerCellStartTimesComeFromAValuesTexture() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(#"""
        Rect().fill("#FF0000").frame(width: 8, height: 4)
            .layerEffect("mosaic", [2, 1], 0.1, textures: [["values": [0, 0.15], "width": 2, "height": 1]])
            .id("target")
        """#, trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 4), trust: .app, rendersInitially: false)
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        clock.advance()
        let shader = try XCTUnwrap(view.mountedLayer("target")?.shader)
        XCTAssertNotNil(shader.inputs?.bindings.first ?? nil)
        let queue = try XCTUnwrap(LoomShaders.shared.queue)
        let pipeline = try XCTUnwrap(LoomShaders.shared.pipeline("mosaic"))
        let content = try XCTUnwrap(LoomShaders.shared.makeTexture(width: 8, height: 4))
        let red: [UInt8] = Array(Array(repeating: [UInt8(0), 0, 255, 255], count: 32).joined())
        content.replace(region: MTLRegionMake2D(0, 0, 8, 4), mipmapLevel: 0, withBytes: red, bytesPerRow: 32)
        let target = try XCTUnwrap(LoomShaders.shared.makeTexture(width: 8, height: 4, renderTarget: true))
        func pixels(at time: Float) throws -> [UInt8] {
            let uniforms = LoomShaderState.uniforms(size: CGSize(width: 8, height: 4), scale: 1, time: time, args: shader.args)
            let buffer = try XCTUnwrap(LoomShaderState.encode(queue: queue, pipeline: pipeline, target: target, uniforms: uniforms, texture: content, inputs: shader.inputs?.bindings ?? []))
            if target.storageMode == .managed {
                let blit = try XCTUnwrap(buffer.makeBlitCommandEncoder())
                blit.synchronize(resource: target)
                blit.endEncoding()
            }
            buffer.commit()
            buffer.waitUntilCompleted()
            var result = [UInt8](repeating: 0, count: 128)
            target.getBytes(&result, bytesPerRow: 32, from: MTLRegionMake2D(0, 0, 8, 4), mipmapLevel: 0)
            return result
        }
        let early = try pixels(at: 0.05)
        XCTAssertEqual(Array(early[0..<4]), [0, 0, 255, 255], "the first cell has started")
        XCTAssertEqual(early[(1 * 8 + 6) * 4 + 3], 0, "the second cell waits for its own start time")
        let late = try pixels(at: 0.2)
        XCTAssertEqual(Array(late[((1 * 8 + 6) * 4)..<((1 * 8 + 6) * 4 + 4)]), [0, 0, 255, 255], "the second cell has started")
    }
    #endif
}
