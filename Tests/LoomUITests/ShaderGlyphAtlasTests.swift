import AppKit
import CoreText
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomDesktop) @testable import LoomUI

final class ShaderGlyphAtlasTests: XCTestCase {
    func testAdmission() {
        XCTAssertNotNil(LoomShaderTextureSpec(.record(["glyphs": .string("0123456789.,"), "size": .int(32), "weight": .string("semibold")])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["glyphs": .string("")])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["glyphs": .string("12"), "size": .int(900)])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["glyphs": .string("12"), "asset": .string("x")])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["glyphs": .string("12"), "grid": .list([.int(2), .int(1)])])))
        XCTAssertNil(LoomShaderTextureSpec(.record(["glyphs": .string("12"), "colour": .string("red")])))
        let many = String((0..<300).compactMap { UnicodeScalar(0x4E00 + $0).map(Character.init) })
        XCTAssertNil(LoomShaderTextureSpec(.record(["glyphs": .string(many)])))
        guard case let .glyphs(spec)? = LoomShaderTextureSpec(.record(["glyphs": .string("1121")]))?.source else { return XCTFail() }
        XCTAssertEqual(spec.glyphs, ["1", "2"])
    }

    func testLayoutCellsHoldEveryGlyphAtItsOrigin() throws {
        let font = NSFont.systemFont(ofSize: 30, weight: .bold)
        let layout = try XCTUnwrap(LoomGlyphAtlasLayout(glyphs: ["0", "1", "7", "g", "W", ","], font: font, scale: 2))
        XCTAssertEqual(layout.pixelWidth, layout.columns * layout.cellPixels.width)
        let cells = layout.cells()
        XCTAssertEqual(cells.ordered.count, 6)
        let g = try XCTUnwrap(cells.byGlyph["g"])
        XCTAssertEqual(g.size.0 * 2, Float(layout.cellPixels.width), accuracy: 0.001)
        let image = try XCTUnwrap(layout.render())
        XCTAssertEqual(image.width, layout.pixelWidth)
        let bytes = Array(try XCTUnwrap(image.dataProvider?.data) as Data)
        for (i, _) in layout.glyphs.enumerated() {
            let c = i % layout.columns, r = i / layout.columns
            var ink = 0
            var edge = 0
            for y in 0..<layout.cellPixels.height {
                for x in 0..<layout.cellPixels.width {
                    let px = c * layout.cellPixels.width + x, py = r * layout.cellPixels.height + y
                    let a = bytes[py * image.bytesPerRow + px * 4 + 3]
                    if a > 0 { ink += 1 }
                    if a > 0 && (x == 0 || y == 0 || x == layout.cellPixels.width - 1 || y == layout.cellPixels.height - 1) { edge += 1 }
                }
            }
            XCTAssertGreaterThan(ink, 10, layout.glyphs[i])
            XCTAssertEqual(edge, 0, layout.glyphs[i])
        }
    }

    func testOutlineCellsAreTightAroundTheInkAndCentredOnTheAdvance() throws {
        let font = NSFont.systemFont(ofSize: 34, weight: .bold)
        XCTAssertNotNil(LoomShaderTextureSpec(.record(["glyphs": .string("12"), "outline": .bool(true)])))
        let layout = try XCTUnwrap(LoomGlyphAtlasLayout(outlines: ["1", "8", "."], font: font, scale: 2))
        let cells = layout.cells()
        for glyph in ["1", "8", "."] {
            let cell = try XCTUnwrap(cells.byGlyph[glyph])
            let outline = try XCTUnwrap(LoomGlyphAtlasLayout(outlines: [glyph], font: font, scale: 2)?.outlines.first)
            XCTAssertEqual(Double(cell.size.0), Double(outline.rect.width), accuracy: 0.001, glyph)
            XCTAssertEqual(Double(cell.size.1), Double(outline.rect.height), accuracy: 0.001, glyph)
            XCTAssertEqual(Double(cell.offset.0), Double(outline.rect.midX), accuracy: 0.001, glyph)
            let advance = (glyph as NSString).size(withAttributes: [.font: font]).width
            let ink = outline.path.boundingBoxOfPath
            XCTAssertTrue(outline.rect.contains(ink), glyph)
            XCTAssertLessThan(abs(ink.midX), advance / 2, glyph)
            XCTAssertLessThan(ink.maxY, 1, "the outline's origin is the baseline")
        }
        let image = try XCTUnwrap(layout.render())
        XCTAssertGreaterThan(Set(Array(try XCTUnwrap(image.dataProvider?.data) as Data)).count, 8)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testInstancedGlyphsMatchCoreText() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.instancePipeline("atlas") != nil else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(#"""
        state digits = [["glyph": "7", "x": 4, "y": 30], ["glyph": "2", "x": 30, "y": 30]]
        MetalView("atlas", instances: digits, textures: [["glyphs": "0123456789", "size": 28, "weight": "bold", "filter": "nearest"]]).frame(width: 60, height: 40).id("target")
        """#, trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 60, height: 40), trust: .app, rendersInitially: false)
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        clock.advance()
        let state = try XCTUnwrap(view.mountedLayer("target")?.shader)
        let atlas = try XCTUnwrap(state.inputs?.bindings.first ?? nil)
        XCTAssertEqual(atlas.glyphCells.count, 10)
        let shaders = LoomShaders.shared
        let queue = try XCTUnwrap(shaders.queue)
        let pipeline = try XCTUnwrap(shaders.instancePipeline("atlas"))
        let scale = view.renderer.scale
        let width = Int(60 * scale), height = Int(40 * scale)
        let target = try XCTUnwrap(shaders.makeTexture(width: width, height: height, renderTarget: true))
        let instances = try XCTUnwrap(state.instances)
        let data = LoomShaderInstance.pack(instances, shown: state.shownInstances, atlas: atlas)
        let size = CGSize(width: 60, height: 40)
        let buffer = try XCTUnwrap(LoomShaderChain.encode(queue: queue, builtins: nil, target: target, inputs: [atlas], steps: []) { b, t in
            LoomShaderChain.drawInstances(b, pipeline, into: t, uniforms: LoomShaderChain.uniforms(size: size, scale: scale, time: 0, args: state.args, contentScale: scale, sourceScale: scale, target: t), data: data, count: instances.count, inputs: [atlas])
        })
        if target.storageMode == .managed, let blit = buffer.makeBlitCommandEncoder() {
            blit.synchronize(resource: target)
            blit.endEncoding()
        }
        buffer.commit()
        buffer.waitUntilCompleted()
        var got = [UInt8](repeating: 0, count: width * height * 4)
        target.getBytes(&got, bytesPerRow: width * 4, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)

        let font = LoomTheme.light.font(FontSpec(size: 28, weight: "bold"))
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: LoomBitmap.bgra))
        ctx.setShouldSmoothFonts(false)
        ctx.setAllowsFontSubpixelPositioning(true)
        ctx.setShouldSubpixelPositionFonts(true)
        ctx.textMatrix = .identity
        ctx.scaleBy(x: scale, y: scale)
        for (glyph, x) in [("7", 4.0), ("2", 30.0)] {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: glyph, attributes: [.font: font, .foregroundColor: CGColor(gray: 1, alpha: 1)]))
            ctx.textPosition = CGPoint(x: x, y: 40 - 30)
            CTLineDraw(line, ctx)
        }
        let expected = Array(try XCTUnwrap(ctx.makeImage()?.dataProvider?.data) as Data)
        var worst = 0, ink = 0
        for i in stride(from: 3, to: expected.count, by: 4) {
            worst = max(worst, abs(Int(expected[i]) - Int(got[i])))
            if got[i] > 128 { ink += 1 }
        }
        XCTAssertGreaterThan(ink, 60)
        XCTAssertLessThanOrEqual(worst, 2)
    }
    #endif
}
