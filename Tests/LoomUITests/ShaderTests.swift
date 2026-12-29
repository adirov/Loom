import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShaderTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(LoomShaders.isAvailable, "no Metal device")
        LoomShaderState.keepsCaptures = true
    }

    override func tearDown() {
        LoomShaderState.keepsCaptures = false
    }

    func render(_ source: String, size: CGSize = CGSize(width: 200, height: 120)) throws -> (LoomView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, theme: .light, frame: NSRect(origin: .zero, size: size))
        let window = makeWindow(view)
        view.updateNow()
        settle()
        return (view, window)
    }

    func pixels(_ image: CGImage) -> [UInt8] {
        let w = image.width, h = image.height
        var out = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &out, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return out
    }

    func testModifiersCompileToOneLayoutFreeProp() throws {
        let doc = try LoomCompiler.compile("""
        state amp = 4
        VStack {
            Text("a").shader("wave", amp, 40, [1, 2], .accent, animated: true)
            Text("b").colorEffect("grayscale", 1)
            MetalView("aurora", animated: true).frame(width: 40, height: 40)
        }
        """)
        let runtime = LoomTestPage(document: doc)
        var styles: [Style] = []
        runtime.root.forEachDescendant { if $0.style.shader != .null { styles.append($0.style.snapshot) } }
        XCTAssertEqual(styles.count, 3)
        guard case let .record(wave) = styles[0].shader else { return XCTFail() }
        XCTAssertEqual(wave["value"], .string("wave"))
        XCTAssertEqual(wave["animated"], .bool(true))
        XCTAssertEqual(wave["args"]?.asList?.count, 4)
        guard case let .record(fill) = styles[2].shader else { return XCTFail() }
        XCTAssertEqual(fill["fill"], .bool(true))
        XCTAssertFalse(PropKey.shader.affectsLayout)
        XCTAssertTrue(styles[0].hasEffects)
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\").shader()"))
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\").shader(\"x\", speed: 2)"))
    }

    func testPackedArguments() {
        let packed = LoomShaderState.pack([4, [1, 2, 3], "red", true], theme: .light)
        XCTAssertEqual(packed[0], 4)
        XCTAssertEqual(Array(packed[4..<8]), [1, 2, 3, 0])
        XCTAssertEqual(packed[8], 1, accuracy: 0.01)
        XCTAssertEqual(packed[11], 1)
        XCTAssertEqual(packed[12], 1)
        XCTAssertEqual(packed.count, 32)
    }

    func testIdentityShaderReproducesContentExactly() throws {
        let w = 64, h = 32
        let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
        for y in 0..<h {
            for x in 0..<w {
                ctx.setFillColor(CGColor(srgbRed: CGFloat(x) / 63, green: CGFloat(y) / 31, blue: 0.5, alpha: x % 3 == 0 ? 0.5 : 1))
                ctx.fill(CGRect(x: x, y: y, width: 1, height: 1))
            }
        }
        let image = ctx.makeImage()!
        let out = try XCTUnwrap(LoomShaders.renderImage("identity", content: image, size: CGSize(width: 32, height: 16), scale: 2))
        let a = pixels(image), b = pixels(out)
        XCTAssertEqual(a.count, b.count)
        XCTAssertEqual(zip(a, b).map { abs(Int($0) - Int($1)) }.max(), 0)
    }

    func testGrayscaleAndFillRun() throws {
        let ctx = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
        ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        let gray = pixels(try XCTUnwrap(LoomShaders.renderImage("grayscale", content: ctx.makeImage(), size: CGSize(width: 8, height: 8), scale: 1, args: [1])))
        XCTAssertEqual(gray[0], gray[1])
        XCTAssertEqual(gray[1], gray[2])
        let fill = pixels(try XCTUnwrap(LoomShaders.renderImage("aurora", content: nil, size: CGSize(width: 8, height: 8), scale: 1)))
        XCTAssertEqual(fill[3], 255)
        XCTAssertNil(LoomShaders.renderImage("no_such_shader", content: nil, size: CGSize(width: 8, height: 8), scale: 1))
    }

    func testTweenedArgumentsDrawThroughTheMetalLayerUntilTheyLand() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let (view, window) = try render("""
        state k = 0
        MetalView("aurora", k, animatesArgs: true).frame(width: 40, height: 30).animation(duration: 0.5, curve: "linear").id("tweened")
        """)
        let state = try XCTUnwrap(try layer(view, id: "tweened").shader)
        XCTAssertNil(state.metalLayer, "a settled view shows one surface frame")
        view.runtime.set("k", .double(1))
        view.updateNow()
        settle()
        XCTAssertNotEqual(state.args, LoomShaderState.pack([1], theme: view.theme), "the arguments are still on their way")
        let metal = try XCTUnwrap(state.metalLayer, "moving arguments present drawables instead of a new surface on every commit")
        XCTAssertFalse(metal.isHidden)
        XCTAssertTrue(state.frameLayer.isHidden)
        _ = window
    }

    func testShadedViewCapturesItsOwnPaintAndChildrenUpright() throws {
        let (view, window) = try render("""
        ZStack(alignment: .top) {
            Rect().fill("red").frame(width: 100, height: 10)
        }.frame(width: 100, height: 40).background("blue").shader("identity").id("shaded")
        """)
        let l = try layer(view, id: "shaded")
        let state = try XCTUnwrap(l.shader)
        XCTAssertNil(state.metalLayer, "a view that redraws on demand never makes a CAMetalLayer")
        XCTAssertTrue(l.sublayers?.contains { $0 === state.frameLayer } ?? false)
        XCTAssertEqual(l.sublayers?.count, 1)
        XCTAssertNil(l.backgroundColor)
        XCTAssertNil(l.contents)
        XCTAssertNotNil(state.background)
        XCTAssertFalse(state.frameLayer.isHidden)
        XCTAssertTrue(state.frameLayer.contents.map { $0 as AnyObject } === state.frameSurfaces.first)
        XCTAssertEqual(state.draws, 1)
        XCTAssertFalse(state.holdsTexture)
        let image = try XCTUnwrap(state.lastCapture)
        let p = pixels(image)
        let top = (2 * image.width + image.width / 2) * 4
        let bottom = ((image.height - 2) * image.width + image.width / 2) * 4
        XCTAssertGreaterThan(Int(p[top]) - Int(p[top + 2]), 120)
        XCTAssertGreaterThan(Int(p[bottom + 2]) - Int(p[bottom]), 120)
        _ = window
    }

    func testArgumentChangesRedrawWithoutLayoutOrCapture() throws {
        let (view, window) = try render("""
        state amount = 0.2
        Text("Hello").padding(8).background("card").colorEffect("grayscale", amount).id("t")
        """)
        let state = try XCTUnwrap(try layer(view, id: "t").shader)
        let captures = state.captures, draws = state.draws, measures = view.layoutEngine.measureCount
        XCTAssertEqual(captures, 1)
        view.runtime.set("amount", .double(0.8))
        view.updateNow()
        settle()
        XCTAssertEqual(state.captures, captures + 1)
        XCTAssertEqual(state.draws, draws + 1)
        XCTAssertTrue(state.holdsTexture)
        view.runtime.set("amount", .double(0.5))
        view.updateNow()
        settle()
        XCTAssertEqual(state.captures, captures + 1)
        XCTAssertEqual(state.draws, draws + 2)
        XCTAssertEqual(view.layoutEngine.measureCount, measures)
        XCTAssertEqual(state.args[0], 0.5, accuracy: 0.0001)
        view.updateNow()
        settle()
        XCTAssertEqual(state.draws, draws + 2)
        _ = window
    }

    func testContentChangesRecapture() throws {
        let (view, window) = try render("""
        state label = "One"
        VStack { Text(label) }.padding(8).shader("identity").id("v")
        """)
        let state = try XCTUnwrap(try layer(view, id: "v").shader)
        XCTAssertEqual(state.captures, 1)
        view.runtime.set("label", .string("Two"))
        view.updateNow()
        settle()
        XCTAssertEqual(state.captures, 2)
        _ = window
    }

    private final class LayoutProbe: CALayer {
        var onLayout: (() -> Void)?

        override func layoutSublayers() {
            super.layoutSublayers()
            let action = onLayout
            onLayout = nil
            action?()
        }
    }

    func testAViewThatChangesWhileAnotherIsCapturedIsCapturedToo() throws {
        let (view, window) = try render("""
        state label = "One"
        state wide = false
        state amount = 0.2
        VStack {
            VStack { Text(label) }.shader("identity").id("first")
            VStack { Rect().fill("red").frame(width: wide ? 60 : 30, height: 10) }.colorEffect("grayscale", amount).id("second")
        }
        """)
        let first = try XCTUnwrap(try layer(view, id: "first").shader), second = try XCTUnwrap(try layer(view, id: "second").shader)
        view.runtime.set("amount", .double(0.8))
        view.updateNow()
        settle()
        XCTAssertTrue(second.holdsTexture, "a view that redraws keeps its picture")
        let captures = [first.captures, second.captures], width = try XCTUnwrap(second.lastCapture).width
        let root = try XCTUnwrap(view.layer), probe = LayoutProbe()
        root.addSublayer(probe)
        settle()
        view.runtime.set("label", .string("Two"))
        view.updateNow()
        XCTAssertTrue(first.waitsForCapture)
        probe.onLayout = {
            view.runtime.set("wide", .bool(true))
            view.updateNow()
        }
        probe.setNeedsLayout()
        LoomShaders.snapshotFrames(under: [root]).forEach { $0.removeFromSuperlayer() }
        XCTAssertNil(probe.onLayout, "the flush of the capture laid the probe out")
        settle()
        XCTAssertEqual([first.captures, second.captures], captures.map { $0 + 1 })
        XCTAssertEqual(try XCTUnwrap(second.lastCapture).width, width * 2)
        _ = window
    }

    func testRemovingTheShaderRestoresThePlainLayer() throws {
        let (view, window) = try render("""
        state on = true
        VStack { Text("x") }.background("blue").shader(on ? "identity" : "none").id("v")
        """)
        let l = try layer(view, id: "v")
        XCTAssertNotNil(l.shader)
        XCTAssertTrue(NSStringFromClass(object_getClass(l)!).hasPrefix("LoomShaded_"), "a shaded layer carries the setter redirects in its own subclass: \(NSStringFromClass(object_getClass(l)!)) type(of:) \(type(of: l))")
        XCTAssertTrue(LoomLayerRedirects.isClass(l, LoomLayer.self))
        XCTAssertTrue((l.perform(NSSelectorFromString("class"))?.takeUnretainedValue() as? AnyClass) == LoomLayer.self, "-class answers the base, as under KVO")
        view.runtime.set("on", .bool(true))
        view.updateNow()
        XCTAssertTrue(try layer(view, id: "v") === l, "an update keeps the shaded layer instead of rebuilding it")
        view.runtime.set("on", .bool(false))
        view.updateNow()
        settle()
        XCTAssertNil(l.shader)
        XCTAssertTrue(object_getClass(l) == LoomLayer.self, "ending the shader restores the plain class")
        XCTAssertFalse(l.sublayers?.contains { $0 is CAMetalLayer } ?? true)
        XCTAssertTrue(l.sublayers?.contains { $0 is LoomLayer } ?? false)
        XCTAssertNotNil(l.backgroundColor)
        _ = window
    }

    func testUnknownShaderKeepsThePlainLayer() throws {
        let (view, window) = try render("VStack { Text(\"x\") }.background(\"blue\").shader(\"no_such_shader\").id(\"v\")")
        let l = try layer(view, id: "v")
        XCTAssertNil(l.shader)
        XCTAssertNotNil(l.backgroundColor)
        _ = window
    }

    func testAnimatedShadersDrawAtMostTheirFrameRate() throws {
        XCTAssertThrowsError(try LoomCompiler.compile(#"Text("x").shader("shimmer", animated: true, fps: 0)"#))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Text("x").shader("shimmer", animated: true, fps: 500)"#))
        let (view, window) = try render("Text(\"x\").shader(\"shimmer\", animated: true, fps: 60).id(\"v\")")
        let state = try XCTUnwrap(try layer(view, id: "v").shader)
        XCTAssertEqual(state.maxFps, 60)
        LoomShaders.ignoresVisibility = true
        defer { LoomShaders.ignoresVisibility = false }
        let ticker = LoomShaderTicker.shared
        ticker.add(state)
        defer { ticker.remove(state) }
        let base = CACurrentMediaTime() + 1000
        var drawn: [Int] = []
        for frame in 0 ..< 12 {
            let due = state.nextTick
            ticker.step(base + Double(frame) / 120)
            if state.nextTick != due { drawn.append(frame) }
        }
        XCTAssertEqual(drawn, [0, 2, 4, 6, 8, 10], "a 60 fps shader draws every other frame of a 120 Hz display")
        _ = window
    }

    func testAnimatedShadersOnlyTickWhileVisible() throws {
        let (view, window) = try render("Text(\"x\").shader(\"shimmer\", animated: true).id(\"v\")")
        XCTAssertNotNil(try layer(view, id: "v").shader)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
        let (still, window2) = try render("Text(\"x\").shader(\"grayscale\", 1).id(\"v\")")
        XCTAssertNotNil(try layer(still, id: "v").shader)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
        _ = (window, window2)
    }
}
