import AppKit
import IOSurface
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ShaderStillTests: XCTestCase {
    func testAdmission() throws {
        XCTAssertNoThrow(try LoomCompiler.compile(##"MetalView("gradient", "#FF0000", "#0000FF", still: true).frame(width: 8, height: 8)"##, trust: .user))
        XCTAssertNoThrow(try LoomCompiler.compile(#"MetalView("gradient", still: true, passes: [["blur": 2]]).frame(width: 8, height: 8)"#, trust: .user))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().frame(width: 8, height: 8).layerEffect("identity", still: true)"#, trust: .app))
    }

    private func pixels(_ image: CGImage) -> [UInt8] {
        let w = image.width, h = image.height
        var out = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &out, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return out
    }

    private func surface(_ state: LoomShaderState) throws -> IOSurface {
        try XCTUnwrap(state.stillLayer.contents.map { $0 as! IOSurface })
    }

    private func pixels(_ surface: IOSurface) throws -> [UInt8] {
        let device = try XCTUnwrap(LoomShaders.shared.device)
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: surface.width, height: surface.height, mipmapped: false)
        d.usage = .shaderRead
        let texture = try XCTUnwrap(device.makeTexture(descriptor: d, iosurface: surface, plane: 0))
        return pixels(try XCTUnwrap(LoomShaders.readBack(texture)))
    }

    private func state(_ view: LoomView, _ id: String) throws -> LoomShaderState {
        try XCTUnwrap(view.mountedLayer(id)?.shader)
    }

    @MainActor func testStillViewsShareOneImageMatchTheShaderAndHoldNoDrawable() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.pipeline("gradient") != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(##"""
        state angle = 0
        state still = true
        VStack(spacing: 0) {
            MetalView("gradient", "#FF0000", "#0000FF", angle, still: still).frame(width: 24, height: 12).id("a")
            MetalView("gradient", "#FF0000", "#0000FF", angle, still: true).frame(width: 24, height: 12).id("b")
            MetalView("gradient", "#FF0000", "#0000FF", angle).frame(width: 24, height: 12).id("c")
        }
        """##, trust: .user)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 24, height: 36), trust: .user)
        let window = makeWindow(view)
        view.updateNow()
        settle()
        let a = try state(view, "a"), b = try state(view, "b"), c = try state(view, "c")
        XCTAssertNil(a.metalLayer)
        XCTAssertFalse(a.stillLayer.isHidden)
        XCTAssertNil(c.stillLayer.superlayer)
        XCTAssertNil(c.metalLayer)
        XCTAssertFalse(c.frameLayer.isHidden)
        XCTAssertNil(a.frameLayer.superlayer)
        let imageA = try surface(a)
        XCTAssertTrue(imageA === (try surface(b)))
        XCTAssertNotNil(imageA.attachment(forKey: kIOSurfaceColorSpace as String))
        let firstKey = try XCTUnwrap(a.stillKey)
        XCTAssertEqual(b.stillKey, firstKey)
        let scale = CGFloat(imageA.width) / 24
        XCTAssertEqual(a.stillLayer.contentsScale, scale)
        let expected = try XCTUnwrap(LoomShaders.renderImage("gradient", content: nil, size: CGSize(width: 24, height: 12), scale: scale, args: [.string("#FF0000"), .string("#0000FF"), .int(0)]))
        XCTAssertEqual(try pixels(imageA), pixels(expected))

        set(view, "angle", .int(45))
        settle()
        let turned = try surface(a)
        XCTAssertFalse(turned === imageA)
        XCTAssertTrue(turned === (try surface(b)))
        XCTAssertNotEqual(a.stillKey, firstKey)
        XCTAssertTrue(LoomStillShaderCache.shared.acquire(firstKey) === imageA)
        LoomStillShaderCache.shared.release(firstKey)

        set(view, "still", .bool(false))
        settle()
        XCTAssertNil(a.stillKey)
        XCTAssertTrue(a.stillLayer.isHidden)
        XCTAssertNil(a.stillLayer.contents)
        XCTAssertNil(a.metalLayer)
        XCTAssertFalse(a.frameLayer.isHidden)
        XCTAssertNotNil(b.stillKey)
        window.close()
    }

    @MainActor func testStillViewRunsItsPasses() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.pipeline("gradient") != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(##"""
        HStack(spacing: 0) {
            MetalView("gradient", "#FF0000", "#0000FF", 90, still: true).frame(width: 32, height: 8).id("sharp")
            MetalView("gradient", "#FF0000", "#0000FF", 90, still: true, passes: [["blur": 6, "edge": "extend"]]).frame(width: 32, height: 8).id("soft")
        }
        """##, trust: .user)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 64, height: 8), trust: .user)
        let window = makeWindow(view)
        view.updateNow()
        settle()
        let sharp = try pixels(try surface(try state(view, "sharp")))
        let soft = try pixels(try surface(try state(view, "soft")))
        XCTAssertEqual(sharp.count, soft.count)
        XCTAssertNotEqual(sharp, soft)
        XCTAssertEqual(soft[3], 255)
        window.close()
    }

    @MainActor func testPicturesHoldRunningShadersAndEffectsThatWaitForTheirCapture() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.pipeline("gradient") != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        func open(_ animated: Bool) throws -> LoomView {
            let document = try LoomCompiler.compile(##"""
            VStack(spacing: 0) {
                MetalView("gradient", "#FF0000", "#0000FF", 0, animated: \##(animated)).frame(width: 32, height: 16).cornerRadius(6)
                Rect().fill("#00FF00").frame(width: 32, height: 16).colorEffect("identity", animated: \##(animated))
                MetalView("quad", "#0000FF", animated: \##(animated), instances: [["key": 0, "x": 8, "y": 8, "width": 8, "height": 8]]).frame(width: 32, height: 16)
                HStack(spacing: 0) { Rect().fill("#FF0000").frame(width: 16, height: 16); Rect().fill("#0000FF").frame(width: 16, height: 16) }
                    .layerEffect("identity", passes: [["blur": 2]], animated: \##(animated))
            }
            """##, trust: .app)
            let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 32, height: 64))
            view.updateNow()
            return view
        }
        let still = try open(false)
        let waiting = pixels(try XCTUnwrap(still.snapshotImage(scale: 1)))
        settle()
        let settled = pixels(try XCTUnwrap(still.snapshotImage(scale: 1)))
        XCTAssertEqual(waiting, settled)
        for (x, y, color) in [(16, 24, [0, 255, 0, 255]), (8, 40, [0, 0, 255, 255])] {
            let shown = settled[(y * 32 + x) * 4 ..< (y * 32 + x + 1) * 4]
            XCTAssertLessThanOrEqual(zip(shown, color).map { abs(Int($0) - $1) }.max() ?? 255, 4, "\(Array(shown)) at \(x), \(y)")
        }

        let running = try open(true)
        let first = pixels(try XCTUnwrap(running.snapshotImage(scale: 1)))
        XCTAssertLessThanOrEqual(zip(first, settled).map { abs(Int($0) - Int($1)) }.max() ?? 255, 2)
        settle()
        XCTAssertLessThanOrEqual(zip(pixels(try XCTUnwrap(running.snapshotImage(scale: 1))), settled).map { abs(Int($0) - Int($1)) }.max() ?? 255, 2)
        func stills(_ layer: CALayer) -> Int { (layer is LoomShaderStillLayer ? 1 : 0) + (layer.sublayers ?? []).reduce(0) { $0 + stills($1) } }
        XCTAssertEqual(stills(running.content), 0)
    }

    func testCacheKeepsImagesInUseAndBoundsIdleOnes() throws {
        let cache = LoomStillShaderCache()
        let image = try XCTUnwrap(IOSurface(properties: [.width: 1024, .height: 1024, .bytesPerElement: 4, .pixelFormat: UInt32(0x4247_5241)]))
        XCTAssertTrue(cache.insert(1, image) === image)
        XCTAssertTrue(cache.acquire(1) === image)
        cache.release(1)
        XCTAssertEqual(cache.idleBytes, 0)
        cache.release(1)
        XCTAssertEqual(cache.idleBytes, LoomStillShaderCache.cost(image))
        for key in 2...4 {
            _ = cache.insert(key, image)
            cache.release(key)
        }
        XCTAssertLessThanOrEqual(cache.idleBytes, LoomStillShaderCache.idleLimit)
        XCTAssertNil(cache.acquire(1))
        _ = cache.insert(5, image)
        cache.drain()
        XCTAssertEqual(cache.count, 1)
        XCTAssertTrue(cache.acquire(5) === image)
    }
}
