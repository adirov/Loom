#if DEBUG || LOOM_TEST_CLOCK
import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ElementCaptureTests: XCTestCase {
    private let source = #"""
    shader readCut """
    LOOM_FILL(readCut) { return inputs.sample0(position / u.size); }
    """
    state cut = "white"
    state other = 0
    state drawn = false
    ZStack(alignment: .topLeading) {
        ZStack {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 18, height: 12).fill("#ff3040")
                Circle().frame(width: 14, height: 14).fill("#2060ff").offset(x: 12, y: 8)
            }.frame(width: 28, height: 24).alphaMorphology(radius: 3, blur: 0.5, threshold: 0.5, softness: 0.05, color: cut)
                .shadow(color: "black", radius: 2, y: 1, opacity: 0.34, path: false)
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 18, height: 12).fill("#ff3040").cornerRadius(3)
                Circle().frame(width: 14, height: 14).fill("#2060ff").offset(x: 12, y: 8)
            }.frame(width: 28, height: 24)
        }.frame(width: 48, height: 40).id("source")
        MetalView("readCut", textures: [["element": "source", "wrap": "zero", "filter": "FILTER"]]).frame(width: 48, height: 40).offset(x: 60).id("target")
        Text(str(other)).offset(x: 60, y: 45)
    }.frame(width: 120, height: 60)
    """#

    @MainActor private func stage(_ filter: String, scale: CGFloat) throws -> (LoomView, LoomTestAnimationClock) {
        var document = try LoomCompiler.compile(source.replacingOccurrences(of: "FILTER", with: filter), trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "cut.loom")
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 120, height: 60), trust: .app, rendersInitially: false)
        view.backgroundToken = "clear"
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        view.setDeveloperRasterScale(scale)
        return (view, clock)
    }

    private func binding(_ view: LoomView) -> LoomShaderTexture? {
        guard let target = view.attachmentLayer(id: "target") else { return nil }
        let layers = sequence(first: target, next: { $0.sublayers?.first })
        return layers.lazy.compactMap { ($0 as? LoomLayer)?.shader }.first?.inputs?.binding(0)
    }

    private func pixels(_ texture: MTLTexture) throws -> [UInt8] {
        let queue = try XCTUnwrap(LoomShaders.shared.queue), buffer = try XCTUnwrap(queue.makeCommandBuffer()), blit = try XCTUnwrap(buffer.makeBlitCommandEncoder())
        let row = texture.width * 4, length = row * texture.height
        let storage = try XCTUnwrap(LoomShaders.shared.device?.makeBuffer(length: length, options: .storageModeShared))
        blit.copy(from: texture, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(), sourceSize: MTLSize(width: texture.width, height: texture.height, depth: 1),
                  to: storage, destinationOffset: 0, destinationBytesPerRow: row, destinationBytesPerImage: length)
        blit.endEncoding()
        buffer.commit()
        buffer.waitUntilCompleted()
        XCTAssertNil(buffer.error)
        return Array(Data(bytes: storage.contents(), count: length))
    }

    @MainActor func testAFilteredElementIsCapturedAsCoreAnimationDrawsIt() throws {
        guard #available(macOS 10.15, *), LoomShaders.isAvailable else { throw XCTSkip("Metal readback requires macOS 10.15") }
        for scale in [1, 2] {
            for filter in ["trilinear", "linear"] {
                let (view, clock) = try stage(filter, scale: CGFloat(scale))
                clock.advance()
                let texture = try XCTUnwrap(binding(view)).texture
                XCTAssertEqual([texture.width, texture.height], [48 * scale, 40 * scale])
                XCTAssertEqual(texture.mipmapLevelCount > 1, filter == "trilinear")
                let captured = try pixels(texture)
                let probe = try SurfacePixelProbe(size: CGSize(width: 120, height: 60), scale: scale)
                probe.root.addSublayer(try XCTUnwrap(view.layer))
                let screen = try probe.pixels()
                var worst = 0, white = 0
                for y in 0 ..< 40 * scale {
                    for x in 0 ..< 48 * scale {
                        let a = (y * 48 * scale + x) * 4, b = ((60 * scale - 1 - y) * 120 * scale + x) * 4
                        for i in 0 ..< 4 { worst = max(worst, abs(Int(captured[a + i]) - Int(screen[b + i]))) }
                        if captured[a ..< a + 4].allSatisfy({ $0 > 250 }) { white += 1 }
                    }
                }
                XCTAssertLessThanOrEqual(worst, 2, "\(filter) at \(scale)")
                XCTAssertGreaterThan(white, 60 * scale * scale, "the white cut is in the texture")
            }
        }
    }

    func testLayerCopyRestoresMaskAndCropsInTheParentsCoordinates() throws {
        let root = CALayer(), branch = CALayer(), stop = CALayer()
        root.bounds = CGRect(x: 0, y: 0, width: 20, height: 20)
        branch.frame = root.bounds.offsetBy(dx: 500, dy: 0)
        let shape = CAShapeLayer()
        shape.frame = root.bounds.offsetBy(dx: -500, dy: 0)
        shape.lineWidth = 3
        shape.mask = CAGradientLayer()
        let unsupported = CAReplicatorLayer()
        unsupported.frame = shape.frame
        root.addSublayer(branch)
        branch.addSublayer(CALayer())
        branch.addSublayer(unsupported)
        branch.addSublayer(shape)
        branch.addSublayer(stop)
        root.addSublayer(CALayer())
        let limit = LoomLayerCopyLimit(stop: stop, skipped: [], clip: root.bounds)
        let tree = try XCTUnwrap(LoomLayerCopy(root, presentation: false, limit: limit))
        shape.lineWidth = 7
        shape.mask = nil
        let copy = tree.make()
        XCTAssertEqual(limit.copied, 3)
        XCTAssertEqual(copy.sublayers?.count, 1)
        let children = try XCTUnwrap(copy.sublayers?.first?.sublayers)
        XCTAssertEqual(children.count, 1)
        let restored = try XCTUnwrap(children.first as? CAShapeLayer)
        XCTAssertEqual(restored.lineWidth, 3)
        XCTAssertTrue(restored.mask is CAGradientLayer)
    }

    func testCaptureDetachesTheCanvasBeforeMetalReadback() throws {
        guard #available(macOS 10.14, *), let device = LoomShaders.shared.device, let queue = LoomShaders.shared.queue else { throw XCTSkip("Metal capture requires macOS 10.14") }
        let texture = try XCTUnwrap(LoomElementCapture.clearedTexture(width: 64, height: 8, mipmapped: false, device: device, queue: queue))
        let red = try XCTUnwrap(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 0, 0, 1]))
        LoomLayerTransaction.begin(animated: false)
        let canvas = CALayer(), patch = CALayer()
        canvas.anchorPoint = .zero
        canvas.bounds = CGRect(x: 0, y: 0, width: 64, height: 8)
        patch.frame = CGRect(x: 0, y: 0, width: 32, height: 8)
        patch.backgroundColor = red
        canvas.addSublayer(patch)
        let renderer = CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: LoomRasterSpace.sRGB, kCARendererMetalCommandQueue: queue])
        renderer.submitCapture(canvas, flushAfterDetach: false)
        XCTAssertNil(renderer.layer)
        let bytes = try pixels(texture)
        XCTAssertEqual(Array(bytes.prefix(4)), [0, 0, 255, 255])
        XCTAssertEqual(Array(bytes.suffix(4)), [0, 0, 0, 0])
    }

    func testOneRendererServesCapturesOfEverySizeWithoutLeftovers() throws {
        guard LoomShaders.isAvailable, let device = LoomShaders.shared.device, let queue = LoomShaders.shared.queue else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let worker = DispatchQueue(label: "capture.test")
        func capture(_ side: Int, _ color: CGColor, inset: CGFloat) throws -> [UInt8] {
            let root = CALayer(), dot = CALayer()
            root.frame = CGRect(x: 0, y: 0, width: side, height: side)
            dot.frame = root.bounds.insetBy(dx: inset, dy: inset)
            dot.backgroundColor = color
            root.addSublayer(dot)
            LoomLayerTransaction.flush()
            let copy = try XCTUnwrap(LoomLayerCopy(root, presentation: false))
            let texture = worker.sync { LoomElementCapture.texture(copy, width: side, height: side, scale: 1, mipmapped: true, device: device, queue: queue) }
            return try pixels(try XCTUnwrap(texture))
        }
        let space = LoomRasterSpace.sRGB
        let red = try XCTUnwrap(CGColor(colorSpace: space, components: [1, 0, 0, 1])), blue = try XCTUnwrap(CGColor(colorSpace: space, components: [0, 0, 1, 1]))
        let first = try capture(40, red, inset: 0), made = LoomElementCapture.renderersMade
        XCTAssertEqual(Array(first.prefix(4)), [0, 0, 255, 255])
        for side in [64, 24, 40] {
            let bytes = try capture(side, blue, inset: 8)
            for y in 0 ..< side {
                for x in 0 ..< side {
                    let inside = (8 ..< side - 8).contains(x) && (8 ..< side - 8).contains(y)
                    XCTAssertEqual(Array(bytes[(y * side + x) * 4 ..< (y * side + x) * 4 + 4]), inside ? [255, 0, 0, 255] : [0, 0, 0, 0], "\(side) at \(x) \(y)")
                }
            }
        }
        XCTAssertEqual(LoomElementCapture.renderersMade, made)
        LoomElementCapture.releaseRenderer(on: worker, after: 0)
        worker.sync {}
        _ = try capture(40, red, inset: 0)
        XCTAssertEqual(LoomElementCapture.renderersMade, made + 1, "an idle renderer is released")
        LoomElementCapture.releaseRenderer(on: worker, after: 0)
        worker.sync {}
    }

    @MainActor func testBothCaptureRoutesAgreeOnAnAsymmetricElement() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        func capture(_ filter: String) throws -> [UInt8] {
            var document = try LoomCompiler.compile(#"""
            shader readCut """
            LOOM_FILL(readCut) { return inputs.sample0(position / u.size); }
            """
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Rect().frame(width: 8, height: 4).fill("#ff0000")
                    Rect().frame(width: 4, height: 6).fill("#0000ff").offset(x: 10, y: 9)
                }.frame(width: 20, height: 16).id("source")
                MetalView("readCut", textures: [["element": "source", "wrap": "zero", "filter": "FILTER"]]).frame(width: 20, height: 16).offset(x: 30).id("target")
            }.frame(width: 60, height: 20)
            """#.replacingOccurrences(of: "FILTER", with: filter), trust: .app)
            try LoomShaderBuild.embedLibrary(&document, file: "routes.loom")
            let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 60, height: 20), trust: .app, rendersInitially: false)
            let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
            clock.advance()
            return try pixels(try XCTUnwrap(binding(view)).texture)
        }
        let direct = try capture("linear"), composed = try capture("trilinear")
        XCTAssertEqual(Array(direct[0 ..< 4]), [0, 0, 255, 255], "row 0 is the top of the element")
        XCTAssertEqual(composed, direct)
    }

    @MainActor func testTheProductionPathCapturesOnTheWorkerQueue() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        var document = try LoomCompiler.compile(source.replacingOccurrences(of: "FILTER", with: "trilinear"), trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "cut.loom")
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 120, height: 60), trust: .app)
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        let end = Date().addingTimeInterval(5)
        while Date() < end, binding(view) == nil { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        let captured = try pixels(try XCTUnwrap(binding(view)).texture)
        XCTAssertGreaterThan(captured.filter { $0 > 250 }.count, 1000, "the cut is in the texture")
        XCTAssertTrue(captured.contains(0), "and its surroundings are clear")
    }

    @MainActor func testItIsCapturedAgainOnlyWhenItChanges() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let (view, clock) = try stage("trilinear", scale: 2)
        clock.advance()
        let first = try XCTUnwrap(binding(view))
        let captures = LoomShaderTextures.composedCaptures
        for i in 1 ... 5 {
            view.runtime.set("other", .int(i))
            clock.advance()
        }
        XCTAssertEqual(LoomShaderTextures.composedCaptures, captures, "other changes capture nothing")
        XCTAssertTrue(binding(view) === first)
        view.runtime.set("cut", "#00ff00")
        clock.advance()
        XCTAssertEqual(LoomShaderTextures.composedCaptures, captures + 1)
        XCTAssertFalse(binding(view) === first)
    }

    @MainActor func testWithoutFiltersALinearElementKeepsTheDirectCapture() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let captures = LoomShaderTextures.composedCaptures
        var document = try LoomCompiler.compile(source.replacingOccurrences(of: "FILTER", with: "linear").replacingOccurrences(of: ".alphaMorphology(radius: 3, blur: 0.5, threshold: 0.5, softness: 0.05, color: cut)", with: ""), trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "plain.loom")
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 120, height: 60), trust: .app, rendersInitially: false)
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        clock.advance()
        XCTAssertNotNil(binding(view))
        XCTAssertEqual(LoomShaderTextures.composedCaptures, captures)
    }
}
#endif
