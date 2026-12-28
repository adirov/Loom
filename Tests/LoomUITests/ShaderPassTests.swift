import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShaderPassTests: XCTestCase {
    func testAdmissionAndTrust() throws {
        let blur = ##"Rect().fill("#fff").frame(width: 8, height: 8).layerEffect("identity", passes: [["blur": 4, "scale": 0.5]])"##
        for trust in [LoomTrust.untrusted, .user, .app] { XCTAssertNoThrow(try LoomCompiler.compile(blur, trust: trust)) }
        let custom = #"""
        shader soften """
        LOOM_LAYER_EFFECT(soften) { return layer.sample(position) * half(loom_arg(u, 0, 1)); }
        """
        Rect().frame(width: 8, height: 8).layerEffect("identity", passes: [["shader": "soften", "args": [0.5]]])
        """#
        XCTAssertNoThrow(try LoomCompiler.compile(custom, trust: .app))
        let customBuiltin = #"Rect().frame(width: 8, height: 8).layerEffect("identity", passes: [["shader": "grayscale"]])"#
        XCTAssertThrowsError(try LoomCompiler.compile(customBuiltin, trust: .user))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "shader": "x"]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "args": [1]]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["radius": 2]])"#, trust: .app))
        let nine = Array(repeating: #"["blur": 1]"#, count: 9).joined(separator: ", ")
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [\#(nine)])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"""
        shader soften """
        LOOM_LAYER_EFFECT(soften) { return layer.sample(position) * half(loom_arg(u, 0, 1)); }
        """
        Rect().layerEffect("identity", passes: [["shader": "soften", "args": [0.5, 2]]])
        """#, trust: .app))

        let space = LoomRasterSpace.sRGB
        XCTAssertNil(LoomShaderPass.list(.list([.record(["shader": .string("soften")])]), trusted: false, theme: .light, space: space))
        XCTAssertNotNil(LoomShaderPass.list(.list([.record(["shader": .string("soften")])]), trusted: true, theme: .light, space: space))
        XCTAssertNil(LoomShaderPass.list(.list(Array(repeating: .record(["blur": .int(1)]), count: 9)), trusted: true, theme: .light, space: space))
        let clamped = try XCTUnwrap(LoomShaderPass.list(.list([.record(["blur": .double(1e9), "scale": .double(0.01)])]), trusted: false, theme: .light, space: space))
        XCTAssertEqual(clamped[0].radius, LoomShaderPass.maxRadius)
        XCTAssertEqual(clamped[0].scale, LoomShaderPass.minScale)
        XCTAssertNil(LoomShaderPass.list(.list([.record(["blur": .double(.nan)])]), trusted: true, theme: .light, space: space))
        XCTAssertNil(LoomShaderPass.list(.list([.record(["blur": .int(1), "scale": .double(.infinity)])]), trusted: true, theme: .light, space: space))
    }

    func testBlurTapsMatchTheDiscreteGaussian() {
        for sigma: Float in [0.6, 1, 2.5, 7, 40] {
            let taps = LoomShaderPass.blurTaps(sigma: sigma)
            var total = taps[1]
            var i = 2
            while i < taps.count { total += 2 * taps[i + 1]; i += 2 }
            XCTAssertEqual(total, 1, accuracy: 1e-4)
            XCTAssertLessThanOrEqual(taps.count / 2, 64)
        }
        XCTAssertEqual(LoomShaderPass.blurTaps(sigma: 0), [0, 1])
    }

    func testPoolReusesAndStaysBounded() throws {
        guard let device = LoomShaders.shared.device else { throw XCTSkip("Metal device required") }
        let pool = LoomPassTexturePool()
        let a = try XCTUnwrap(pool.acquire(width: 64, height: 32, device: device))
        pool.release([a])
        let b = try XCTUnwrap(pool.acquire(width: 64, height: 32, device: device))
        XCTAssertTrue(a === b)
        XCTAssertEqual(pool.created, 1)
        var held: [MTLTexture] = [b]
        while let t = pool.acquire(width: 1024, height: 1024, device: device) { held.append(t) }
        XCTAssertLessThanOrEqual(pool.bytes, LoomPassTexturePool.byteLimit)
        XCTAssertNil(pool.acquire(width: 1024, height: 1024, device: device))
        pool.release(held)
        XCTAssertLessThanOrEqual(pool.idleCount * 1024 * 1024 * 4, LoomPassTexturePool.idleLimit + 64 * 32 * 4)
        XCTAssertNotNil(pool.acquire(width: 1024, height: 1024, device: device))
        pool.drain()
        XCTAssertEqual(pool.idleCount, 0)
        XCTAssertNil(pool.acquire(width: 0, height: 4, device: device))
    }

    private func upload(_ alpha: (Int, Int) -> UInt8, width: Int, height: Int) throws -> MTLTexture {
        let texture = try XCTUnwrap(LoomShaders.shared.makeTexture(width: width, height: height))
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        for y in 0..<height {
            for x in 0..<width {
                let a = alpha(x, y)
                for c in 0..<4 { bytes[(y * width + x) * 4 + c] = a }
            }
        }
        texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0, withBytes: bytes, bytesPerRow: width * 4)
        return texture
    }

    private func run(_ steps: [LoomShaderChain.Step], content: MTLTexture, width: Int, height: Int, pool: LoomPassTexturePool) throws -> [UInt8] {
        let shaders = LoomShaders.shared
        let queue = try XCTUnwrap(shaders.queue)
        let builtins = try XCTUnwrap(shaders.passBuiltins)
        let identity = try XCTUnwrap(shaders.pipeline("identity"))
        let target = try XCTUnwrap(shaders.makeTexture(width: width, height: height, renderTarget: true))
        let buffer = try XCTUnwrap(LoomShaderChain.encode(queue: queue, pipeline: identity, builtins: builtins, target: target, size: CGSize(width: width, height: height), scale: 1, time: 0, args: Array(repeating: 0, count: 32), texture: content, inputs: [], steps: steps, pool: pool))
        return readback(target, buffer: buffer)
    }

    private func readback(_ target: MTLTexture, buffer: MTLCommandBuffer) -> [UInt8] {
        let width = target.width, height = target.height
        if target.storageMode == .managed, let blit = buffer.makeBlitCommandEncoder() {
            blit.synchronize(resource: target)
            blit.endEncoding()
        }
        buffer.commit()
        buffer.waitUntilCompleted()
        XCTAssertNil(buffer.error)
        var out = [UInt8](repeating: 0, count: width * height * 4)
        target.getBytes(&out, bytesPerRow: width * 4, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
        return out
    }

    func testFailedBlurDoesNotCacheAnUnsubmittedSource() throws {
        let shaders = LoomShaders.shared
        guard LoomShaders.isAvailable, let builtins = shaders.passBuiltins else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let queue = try XCTUnwrap(shaders.queue)
        let identity = try XCTUnwrap(shaders.pipeline("identity"))
        let side = 8
        let size = CGSize(width: side, height: side)
        let pool = LoomPassTexturePool(byteLimit: 2 * LoomTexturePoolModel<MTLTexture>.cost(width: side, height: side))
        let cache = LoomPassSource(pool: pool)
        let target = try XCTUnwrap(shaders.makeTexture(width: side, height: side, renderTarget: true))
        let empty = try upload({ _, _ in 0 }, width: side, height: side)
        let white = try upload({ _, _ in 255 }, width: side, height: side)
        let blur = LoomShaderChain.Step(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 1, args: [], scale: 1, extendsEdges: true))
        let uniforms = LoomShaderChain.uniforms(size: size, scale: 1, time: 0, args: Array(repeating: 0, count: 32), contentScale: 1, sourceScale: 1, target: target)
        func encode(_ content: MTLTexture, key: Int) -> MTLCommandBuffer? {
            LoomShaderChain.encode(queue: queue, builtins: builtins, target: target, size: size, inputs: [], steps: [blur], pool: pool, cachedSource: (cache, key)) { buffer, output in
                LoomShaderChain.draw(buffer, identity, into: output, uniforms: uniforms, content: content, source: content, inputs: [])
            }
        }

        let initial = try XCTUnwrap(encode(empty, key: 1))
        XCTAssertEqual(readback(target, buffer: initial)[3], 0)
        let held = try XCTUnwrap(pool.acquire(width: side, height: side, device: queue.device))
        XCTAssertNil(encode(white, key: 2))
        XCTAssertEqual(cache.draws, 1)
        pool.release([held])

        let retry = try XCTUnwrap(encode(white, key: 2))
        XCTAssertGreaterThanOrEqual(readback(target, buffer: retry)[3], 254)
        XCTAssertEqual(cache.draws, 2)
        XCTAssertEqual(cache.reuses, 0)
        let hit = try XCTUnwrap(encode(white, key: 2))
        XCTAssertGreaterThanOrEqual(readback(target, buffer: hit)[3], 254)
        XCTAssertEqual(cache.draws, 2)
        XCTAssertEqual(cache.reuses, 1)
    }

    func testSeparableBlurMatchesReference() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 48
        let content = try upload({ x, _ in x >= 22 && x < 26 ? 255 : 0 }, width: width, height: height)
        let pool = LoomPassTexturePool()
        let sigma: Float = 3
        let out = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: sigma, args: [], scale: 1))], content: content, width: width, height: height, pool: pool)
        let reach = Int((sigma * 3).rounded(.up))
        var weights = (0...reach).map { Float(exp(-Double($0 * $0) / Double(2 * sigma * sigma))) }
        let total = weights[0] + 2 * weights[1...].reduce(0, +)
        weights = weights.map { $0 / total }
        var worst = 0
        let row = height / 2
        for x in 0..<width {
            var expected: Float = 0
            for k in -reach...reach where x + k >= 22 && x + k < 26 { expected += weights[abs(k)] * 255 }
            let got = Int(out[(row * width + x) * 4 + 3])
            worst = max(worst, abs(got - Int(expected.rounded())))
        }
        XCTAssertLessThanOrEqual(worst, 2)
        XCTAssertLessThan(out[(row * width + 23) * 4 + 3], 250)
        XCTAssertGreaterThan(out[(row * width + 18) * 4 + 3], 10)
        let reduced = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: sigma, args: [], scale: 0.5))], content: content, width: width, height: height, pool: pool)
        var fullSum = 0, reducedSum = 0
        for x in 0..<width {
            fullSum += Int(out[(row * width + x) * 4 + 3])
            reducedSum += Int(reduced[(row * width + x) * 4 + 3])
        }
        XCTAssertEqual(Double(reducedSum), Double(fullSum), accuracy: Double(fullSum) * 0.04)
        XCTAssertTrue(pool.bytes > 0)
        let big = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 60, args: [], scale: 1))], content: content, width: width, height: height, pool: pool)
        XCTAssertGreaterThan(big[(row * width + 2) * 4 + 3], 0)
        XCTAssertLessThan(big[(row * width + 24) * 4 + 3], 40)
    }

    func testBlurAndScaleTakeOneValuePerAxisAndBlurCanExtendEdges() throws {
        XCTAssertNoThrow(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": [4, 0], "edge": "extend", "scale": [1, 0.5]]])"#, trust: .user))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": [1, 2, 3]]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "edge": "wrap"]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["shader": "grayscale", "edge": "extend"]])"#, trust: .app))
        let space = LoomRasterSpace.sRGB
        let pass = try XCTUnwrap(LoomShaderPass.list(.list([.record(["blur": .list([.int(3), .int(0)]), "edge": .string("extend"), "scale": .list([.int(1), .double(0.25)])])]), trusted: false, theme: .light, space: space)?.first)
        XCTAssertEqual(pass.radius, 3)
        XCTAssertEqual(pass.radiusY, 0)
        XCTAssertEqual(pass.scale, 1)
        XCTAssertEqual(pass.scaleY, 0.25)
        XCTAssertTrue(pass.extendsEdges)
        XCTAssertNil(LoomShaderPass.list(.list([.record(["blur": .int(1), "edge": .string("mirror")])]), trusted: true, theme: .light, space: space))
        XCTAssertNil(LoomShaderPass.list(.list([.record(["blur": .list([.int(1)])])]), trusted: true, theme: .light, space: space))

        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 48
        let pool = LoomPassTexturePool()
        let square = try upload({ x, y in x >= 18 && x < 30 && y >= 18 && y < 30 ? 255 : 0 }, width: width, height: height)
        let horizontal = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 3, radiusY: 0, args: [], scale: 1))], content: square, width: width, height: height, pool: pool)
        func alpha(_ p: [UInt8], _ x: Int, _ y: Int) -> Int { Int(p[(y * width + x) * 4 + 3]) }
        XCTAssertGreaterThan(alpha(horizontal, 15, 24), 20)
        XCTAssertEqual(alpha(horizontal, 24, 15), 0)
        XCTAssertGreaterThan(alpha(horizontal, 24, 18), 230)
        XCTAssertEqual(alpha(horizontal, 24, 18), alpha(horizontal, 24, 24), accuracy: 1)

        let white = try upload({ _, _ in 255 }, width: width, height: height)
        let cleared = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 4, args: [], scale: 1))], content: white, width: width, height: height, pool: pool)
        let extended = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 4, args: [], scale: 1, extendsEdges: true))], content: white, width: width, height: height, pool: pool)
        XCTAssertLessThan(alpha(cleared, 0, 0), 200)
        XCTAssertGreaterThanOrEqual(alpha(extended, 0, 0), 254)
        XCTAssertGreaterThanOrEqual(alpha(extended, 47, 30), 254)

        let rows = try upload({ _, y in y % 2 == 0 ? 255 : 0 }, width: width, height: height)
        let columns = try upload({ x, _ in x % 2 == 0 ? 255 : 0 }, width: width, height: height)
        let squeeze = LoomShaderPass(name: nil, radius: 0.3, args: [], scale: 1, scaleY: 0.25)
        let squeezedRows = try run([.init(pipeline: nil, pass: squeeze)], content: rows, width: width, height: height, pool: pool)
        let squeezedColumns = try run([.init(pipeline: nil, pass: squeeze)], content: columns, width: width, height: height, pool: pool)
        var rowRange = (255, 0), columnRange = (255, 0)
        for y in 8..<40 {
            rowRange = (min(rowRange.0, alpha(squeezedRows, 24, y)), max(rowRange.1, alpha(squeezedRows, 24, y)))
        }
        for x in 8..<40 {
            columnRange = (min(columnRange.0, alpha(squeezedColumns, x, 24)), max(columnRange.1, alpha(squeezedColumns, x, 24)))
        }
        XCTAssertLessThan(rowRange.1 - rowRange.0, 60)
        XCTAssertGreaterThan(columnRange.1 - columnRange.0, 120)
    }

    private func softwareSample(_ image: CGImage, _ x: Int, _ y: Int) throws -> [Int] {
        let bitmap = try XCTUnwrap(LoomSoftwarePasses.bitmap(image))
        let i = (y * bitmap.width + x) * 4
        return (0..<4).map { Int((bitmap.pixels[i + $0] * 255).rounded()) }
    }

    func testSoftwareBlurRepeatsTheRectangleEdgesAndMixesInLight() throws {
        let width = 48, height = 40
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 0, 0, 1])!)
        ctx.fill(CGRect(x: 8, y: CGFloat(height - 4 - 16), width: 12, height: 16))
        ctx.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [0, 0, 1, 1])!)
        ctx.fill(CGRect(x: 20, y: CGFloat(height - 4 - 16), width: 12, height: 16))
        let content = try XCTUnwrap(ctx.makeImage())
        let size = CGSize(width: width, height: height)
        let within = LoomShaderPass(name: nil, radius: 3, radiusY: 1, args: [], scale: 1, within: SIMD4(8, 4, 24, 16), linearLight: true)
        let out = try XCTUnwrap(LoomSoftwarePasses.apply([within], to: content, size: size, scale: 1))
        XCTAssertEqual(out.width, width)
        XCTAssertEqual(out.height, height)
        for (x, y) in [(0, 0), (0, 39), (2, 20)] { XCTAssertEqual(try softwareSample(out, x, y), [255, 0, 0, 255], "\(x), \(y)") }
        for (x, y) in [(47, 0), (47, 39), (40, 30)] { XCTAssertEqual(try softwareSample(out, x, y), [0, 0, 255, 255], "\(x), \(y)") }
        let seam = try softwareSample(out, 20, 2)
        XCTAssertEqual(seam[3], 255)
        XCTAssertGreaterThan(seam[0], 100)
        XCTAssertGreaterThan(seam[2], 100)

        let stripes = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        stripes.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 1, 1, 1])!)
        stripes.fill(CGRect(x: 0, y: 0, width: width, height: height))
        stripes.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [0, 0, 0, 1])!)
        for x in stride(from: 1, to: width, by: 2) { stripes.fill(CGRect(x: x, y: 0, width: 1, height: height)) }
        let striped = try XCTUnwrap(stripes.makeImage())
        let gamma = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 4, args: [], scale: 1, extendsEdges: true)], to: striped, size: size, scale: 1))
        let light = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 4, args: [], scale: 1, extendsEdges: true, linearLight: true)], to: striped, size: size, scale: 1))
        XCTAssertEqual(try softwareSample(gamma, 24, 20)[0], 128, accuracy: 8)
        XCTAssertEqual(try softwareSample(light, 24, 20)[0], 188, accuracy: 8)
        XCTAssertEqual(try softwareSample(light, 24, 20)[3], 255, accuracy: 1)
        let clear = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 4, args: [], scale: 1)], to: striped, size: size, scale: 1))
        XCTAssertLessThan(try softwareSample(clear, 0, 20)[3], 230)
        XCTAssertNil(LoomSoftwarePasses.apply([LoomShaderPass(name: "grayscale", radius: 0, args: [], scale: 1)], to: striped, size: size, scale: 1))
        let wide = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 40, args: [], scale: 1, extendsEdges: true)], to: striped, size: size, scale: 1))
        XCTAssertLessThan(wide.width, width)
        XCTAssertEqual(try softwareSample(wide, wide.width / 2, wide.height / 2)[3], 255)
    }

    private final class TwoToneImages: LoomImageSource {
        func handles(_ name: String) -> Bool { name.hasPrefix("tone:") }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
            let ctx = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 32, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            ctx?.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [0, 0, 1, 1])!)
            ctx?.fill(CGRect(x: 0, y: 0, width: 8, height: 4))
            ctx?.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 0, 0, 1])!)
            ctx?.fill(CGRect(x: 0, y: 4, width: 8, height: 4))
            update(ctx?.makeImage(), false)
            return nil
        }
    }

    private func softwareStill(_ state: LoomShaderState, until done: (CGImage) throws -> Bool) throws -> CGImage {
        var image: CGImage?
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            if let contents = state.stillLayer.contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID {
                image = (contents as! CGImage)
                if try done(image!) { break }
            }
        }
        return try XCTUnwrap(image)
    }

    @MainActor func testSoftwareBlurKeepsAnImageUpright() throws {
        LoomShaders.forcesSoftwarePasses = true
        defer { LoomShaders.forcesSoftwarePasses = false }
        let document = try LoomCompiler.compile(#"""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Image("tone:a").contentMode("stretch").frame(width: 24, height: 24).margin(leading: 12, top: 4)
            }.frame(width: 48, height: 36).layerEffect("identity", passes: [["blur": [1, 1], "within": [12, 4, 24, 24], "linear": true]]).id("target")
        }.frame(width: 48, height: 36)
        """#, trust: .app)
        let images = TwoToneImages()
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 48, height: 36), images: images, trust: .app)
        let state = try XCTUnwrap(view.mountedLayer("target")?.shader)
        XCTAssertTrue(state.software)
        let blurred = try softwareStill(state) { try self.softwareSample($0, 0, 0)[3] == 255 }
        let k = blurred.width / 48
        XCTAssertGreaterThan(k, 0)
        for (x, y) in [(0, 0), (47, 0), (24, 2)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [255, 0, 0, 255], "\(x), \(y)") }
        for (x, y) in [(0, 35), (47, 35), (24, 33)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [0, 0, 255, 255], "\(x), \(y)") }
    }

    @MainActor func testBlurPassesFallBackToSoftwareWithoutMetal() throws {
        LoomShaders.forcesSoftwarePasses = true
        defer { LoomShaders.forcesSoftwarePasses = false }
        let document = try LoomCompiler.compile(##"""
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 12, height: 16).margin(leading: 8, top: 4)
            Rect().fill("#0000ff").frame(width: 12, height: 16).margin(leading: 20, top: 4)
        }.frame(width: 48, height: 40).layerEffect("identity", passes: [["blur": [3, 1], "within": [8, 4, 24, 16], "linear": true]]).id("target")
        """##, trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 48, height: 40), trust: .app)
        let owner = try XCTUnwrap(view.element(id: "target")?.renderObject as? LoomLayer)
        let state = try XCTUnwrap(owner.shader)
        XCTAssertTrue(state.software)
        var image: CGImage?
        let deadline = Date().addingTimeInterval(5)
        while image == nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            if let contents = state.stillLayer.contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID { image = (contents as! CGImage) }
        }
        let blurred = try XCTUnwrap(image)
        XCTAssertFalse(state.stillLayer.isHidden)
        XCTAssertTrue(state.stillLayer.superlayer === owner)
        let k = blurred.width / 48
        XCTAssertGreaterThan(k, 0)
        for (x, y) in [(0, 0), (0, 39), (3, 20)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [255, 0, 0, 255], "\(x), \(y)") }
        for (x, y) in [(47, 0), (47, 39), (44, 30)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [0, 0, 255, 255], "\(x), \(y)") }
        let seam = try softwareSample(blurred, 20 * k, 2 * k)
        XCTAssertGreaterThan(seam[0], 100)
        XCTAssertGreaterThan(seam[2], 100)

        let custom = try LoomCompiler.compile(##"Rect().fill("#fff").frame(width: 8, height: 8).layerEffect("grayscale", passes: [["blur": 2]]).id("target")"##, trust: .app)
        let unsupported = LoomView(document: custom, frame: CGRect(x: 0, y: 0, width: 8, height: 8), trust: .app)
        XCTAssertNotEqual(unsupported.mountedLayer("target")?.shader?.software, true)
    }

    func testBlurWithinRepeatsTheRectangleEdgesAndLinearMixesInLight() throws {
        XCTAssertNoThrow(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": [4, 2], "within": [10, 0, 20, 30], "linear": true]])"#, trust: .user))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "within": [1, 2]]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "linear": 1]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["shader": "grayscale", "within": [0, 0, 1, 1]]])"#, trust: .app))
        let space = LoomRasterSpace.sRGB
        let pass = try XCTUnwrap(LoomShaderPass.list(.list([.record(["blur": .int(2), "within": .list([.int(16), .int(16), .int(16), .double(16)]), "linear": .bool(true)])]), trusted: false, theme: .light, space: space)?.first)
        XCTAssertEqual(pass.within, SIMD4(16, 16, 16, 16))
        XCTAssertTrue(pass.extendsEdges)
        XCTAssertTrue(pass.linearLight)
        XCTAssertNil(LoomShaderPass.list(.list([.record(["blur": .int(2), "within": .list([.int(0), .int(0), .int(0), .int(4)])])]), trusted: true, theme: .light, space: space))
        XCTAssertEqual(LoomShaderChainPlan.normalizedWithin(SIMD4(12, 0, 24, 60), size: CGSize(width: 48, height: 48)), SIMD4(0.25, 0, 0.75, 1))

        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 48
        let pool = LoomPassTexturePool()
        let framed = try upload({ x, y in x >= 16 && x < 32 && y >= 16 && y < 32 ? 255 : (x + y) % 2 == 0 ? 255 : 0 }, width: width, height: height)
        let within = LoomShaderPass(name: nil, radius: 2, args: [], scale: 1, within: SIMD4(16, 16, 16, 16))
        let clamped = try run([.init(pipeline: nil, pass: within)], content: framed, width: width, height: height, pool: pool)
        func alpha(_ p: [UInt8], _ x: Int, _ y: Int) -> Int { Int(p[(y * width + x) * 4 + 3]) }
        for (x, y) in [(0, 0), (2, 24), (47, 47), (24, 45), (24, 24)] {
            XCTAssertGreaterThanOrEqual(alpha(clamped, x, y), 254, "\(x), \(y)")
        }

        let texture = try XCTUnwrap(LoomShaders.shared.makeTexture(width: width, height: height))
        var bytes = [UInt8](repeating: 255, count: width * height * 4)
        for y in 0..<height {
            for x in 0..<width where x % 2 == 1 {
                for c in 0..<3 { bytes[(y * width + x) * 4 + c] = 0 }
            }
        }
        texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0, withBytes: bytes, bytesPerRow: width * 4)
        let gamma = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 4, args: [], scale: 1, extendsEdges: true))], content: texture, width: width, height: height, pool: pool)
        let light = try run([.init(pipeline: nil, pass: LoomShaderPass(name: nil, radius: 4, args: [], scale: 1, extendsEdges: true, linearLight: true))], content: texture, width: width, height: height, pool: pool)
        let centre = (24 * width + 24) * 4
        XCTAssertEqual(Int(gamma[centre]), 128, accuracy: 8)
        XCTAssertEqual(Int(light[centre]), 188, accuracy: 8)
        XCTAssertEqual(Int(light[centre + 3]), 255, accuracy: 1)
    }

    @MainActor func testCustomPassReadsPreviousOutputAndSource() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        var document = try LoomCompiler.compile(#"""
        shader keepSharp """
        LOOM_LAYER_EFFECT(keepSharp) {
            half4 blurred = layer.sample(position);
            half4 sharp = inputs.source(position);
            return max(blurred * half(loom_arg(u, 0, 1)), sharp);
        }
        """
        Rect().fill("#fff").frame(width: 4, height: 4).layerEffect("identity", passes: [["blur": 2], ["shader": "keepSharp", "args": [0.5], "scale": 0.5]]).id("target")
        """#, trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "passes.loom")
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 8), trust: .app)
        let state = try XCTUnwrap(view.mountedLayer("target")?.shader)
        XCTAssertEqual(state.passes.count, 2)
        XCTAssertEqual(state.passes[1].scale, 0.5)
        XCTAssertEqual(state.passes[1].args.first, 0.5)
        let steps = try XCTUnwrap(LoomShaderChain.resolve(state.passes, library: state.library))
        XCTAssertNotNil(steps[1].pipeline)
        let width = 32, height = 32
        let content = try upload({ x, _ in x >= 14 && x < 18 ? 255 : 0 }, width: width, height: height)
        let out = try run(steps, content: content, width: width, height: height, pool: LoomPassTexturePool())
        let row = height / 2
        XCTAssertGreaterThanOrEqual(out[(row * width + 15) * 4 + 3], 250)
        let side = Int(out[(row * width + 11) * 4 + 3])
        XCTAssertGreaterThan(side, 4)
        XCTAssertLessThan(side, 90)
        let untrusted = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 8), trust: .user)
        XCTAssertNil(untrusted.mountedLayer("target")?.shader)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testBlurRadiusAnimatesOnTheFrameClock() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(#"""
        state r = 0
        Rect().fill("#fff").frame(width: 16, height: 16).layerEffect("identity", passes: [["blur": r]]).animation(duration: 1, curve: "linear").id("target")
        """#, trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 16, height: 16), trust: .app, rendersInitially: false)
        let window = NSWindow(contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: false)
        view.adoptBacking(of: window)
        window.contentView = view
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        let state = try XCTUnwrap(view.mountedLayer("target")?.shader)
        clock.advance()
        for _ in 0..<3 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        XCTAssertGreaterThan(state.draws, 0)
        view.runtime.set("r", .int(10))
        for _ in 0..<30 { clock.advance() }
        let mid = try XCTUnwrap(state.shownPasses.first?.radius)
        XCTAssertGreaterThan(mid, 3)
        XCTAssertLessThan(mid, 7)
        for _ in 0..<40 { clock.advance() }
        XCTAssertEqual(state.shownPasses.first?.radius, 10)
        view.runtime.set("r", .int(0))
        clock.advance()
        XCTAssertLessThan(try XCTUnwrap(state.shownPasses.first?.radius), 10)
    }
    #endif
}
