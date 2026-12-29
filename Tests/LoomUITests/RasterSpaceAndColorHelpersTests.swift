import AppKit
import XCTest
import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class RasterSpaceAndColorHelpersTests: XCTestCase {
    private func rgba(_ color: CGColor) -> [CGFloat] {
        guard let converted = color.converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil),
              let components = converted.components else { return [] }
        return components
    }

    private func mountedSwitchTrack(tint: String) throws -> [CGFloat] {
        let view = try loomView("VStack { Toggle(value: true).tint(\"\(tint)\") }", width: 200, height: 100, encoded: true)
        let window = makeWindow(view)
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        view.updateNow()
        var found: Element?
        view.runtime.root.forEachDescendant { if found == nil, $0.kind == .toggle { found = $0 } }
        let track = try XCTUnwrap(MountedSwitch(view: view, toggle: XCTUnwrap(found)).track)
        return rgba(try XCTUnwrap(track.backgroundColor)).map { ($0 * 255).rounded() }
    }

    func testRasterSpaceContextAndChromaticDetection() throws {
        XCTAssertEqual(LoomRasterSpace.sRGB.name, CGColorSpace.sRGB)
        XCTAssertTrue(LoomRasterSpace.canonical(nil) === LoomRasterSpace.sRGB)
        XCTAssertTrue(LoomRasterSpace.canonical(CGColorSpaceCreateDeviceGray()) === LoomRasterSpace.sRGB)
        XCTAssertTrue(LoomRasterSpace.canonical(LoomRasterSpace.sRGB) === LoomRasterSpace.sRGB)

        XCTAssertNil(LoomRasterSpace.context(width: 0, height: 10, space: LoomRasterSpace.sRGB))
        let ctx = try XCTUnwrap(LoomRasterSpace.context(width: 12, height: 8, space: LoomRasterSpace.sRGB))
        XCTAssertEqual(ctx.width, 12)
        XCTAssertEqual(ctx.height, 8)
        XCTAssertEqual(ctx.bitsPerComponent, 8)
        XCTAssertEqual(ctx.bytesPerRow, LoomBitmap.rowBytes(12))
        XCTAssertEqual(ctx.bitmapInfo.rawValue, LoomBitmap.bgra)
        XCTAssertEqual(ctx.colorSpace?.name, CGColorSpace.sRGB)

        XCTAssertFalse(LoomRasterSpace.isChromatic(LoomTheme.rgb(0x808080)))
        XCTAssertTrue(LoomRasterSpace.isChromatic(LoomTheme.rgb(0xFF1010)))

        ctx.setFillColor(LoomTheme.rgb(0x808080))
        ctx.fill(CGRect(x: 0, y: 0, width: 12, height: 8))
        let grayImage = try XCTUnwrap(ctx.makeImage())
        XCTAssertFalse(LoomRasterSpace.isChromatic(grayImage))

        ctx.setFillColor(LoomTheme.rgb(0xFF1010))
        ctx.fill(CGRect(x: 0, y: 0, width: 12, height: 8))
        let redImage = try XCTUnwrap(ctx.makeImage())
        XCTAssertTrue(LoomRasterSpace.isChromatic(redImage))
    }

    func testChangingScaleAndColourSpaceTogetherRerastersText() throws {
        TextLayer.drawsIntoStores = false
        defer { TextLayer.drawsIntoStores = true }
        let view = try loomView("VStack { Text(\"Grey text\").color(.secondary).id(\"text\") }", width: 200, height: 100)
        let window = makeWindow(frame: view.frame, deferred: true)
        defer { window.close() }
        window.colorSpace = .sRGB
        window.contentView = view
        view.updateNow()
        let text = try XCTUnwrap(view.element(id: "text"))
        view.setDeveloperRasterScale(window.backingScaleFactor + 1)
        XCTAssertTrue((text.renderObject as? TextLayer)?.rasterSpace === LoomRasterSpace.sRGB)

        window.colorSpace = .displayP3
        view.viewDidChangeBackingProperties()
        let layer = try XCTUnwrap(text.renderObject as? TextLayer)
        XCTAssertEqual(layer.contentsScale, window.backingScaleFactor)
        XCTAssertEqual(layer.rasterSpace.name, CGColorSpace.displayP3)
        XCTAssertEqual(layer.contents.map { ($0 as! CGImage).colorSpace?.name } ?? nil, CGColorSpace.displayP3)
    }

    func testThemeRGBMaskGradientsAndColorHelpers() throws {
        let baseBlack = LoomTheme.rgb(0)
        let copied35 = try XCTUnwrap(baseBlack.copy(alpha: 0.35))
        let direct35 = LoomTheme.rgb(0, 0.35)
        XCTAssertEqual(rgba(direct35), rgba(copied35))

        func colors(_ value: Value) throws -> [CGColor] {
            let mask = try XCTUnwrap(LoomMovingMask(value, width: 100, at: 0))
            return [mask.center - mask.reach, mask.center, mask.center + mask.reach].map { LoomTheme.rgb(0, mask.alpha(at: $0)) }
        }
        let shimmerColors = try colors(.string("shimmer"))
        XCTAssertEqual(shimmerColors.count, 3)
        XCTAssertEqual(rgba(shimmerColors[0])[3], 0.35, accuracy: 0.0001)
        XCTAssertEqual(rgba(shimmerColors[1])[3], 1.0, accuracy: 0.0001)
        XCTAssertEqual(rgba(shimmerColors[2])[3], 0.35, accuracy: 0.0001)

        let initialPending = try colors(.string("pending"))
        XCTAssertEqual(initialPending.count, 3)
        XCTAssertEqual(rgba(initialPending[0])[3], 1.0, accuracy: 0.0001)
        XCTAssertEqual(rgba(initialPending[1])[3], 0.3, accuracy: 0.0001)
        XCTAssertEqual(rgba(initialPending[2])[3], 1.0, accuracy: 0.0001)

        let updatedPending = try colors(.record(["value": .string("pending"), "band": .int(40), "alpha": .double(0.65), "period": .double(1.2)]))
        XCTAssertEqual(rgba(updatedPending[1])[3], 0.65, accuracy: 0.0001)

        XCTAssertTrue(TextLayer.sameInk(LoomTheme.rgb(0x112233), LoomTheme.rgb(0x112233)))
        XCTAssertFalse(TextLayer.sameInk(LoomTheme.rgb(0x112233), LoomTheme.rgb(0x112244)))

        XCTAssertEqual(try mountedSwitchTrack(tint: "#FFFFFF"), rgba(LoomTheme.rgb(0x8a8a8a)).map { ($0 * 255).rounded() })
        XCTAssertEqual(try mountedSwitchTrack(tint: "#3390EC"), rgba(LoomTheme.rgb(0x3390EC)).map { ($0 * 255).rounded() })

        XCTAssertEqual(LoomGlassSpecPolicy.lightness(LoomTheme.rgb(0x000000)), 0, accuracy: 0.001)
        XCTAssertEqual(LoomGlassSpecPolicy.lightness(LoomTheme.rgb(0xFFFFFF)), 1, accuracy: 0.001)

        let glassKey = LoomBakedGlassKey(dark: false, fill: [1, 1, 1, 0.97], radius: 10, scale: 2, shadow: false, border: true)
        let glassImg = try XCTUnwrap(LoomBakedGlass.image(glassKey))
        XCTAssertEqual(glassImg.width, glassImg.height)
        XCTAssertGreaterThan(glassImg.width, 0)
    }

    func testTintedImageShaderPackAndTextRasterHelpers() throws {
        let srcCtx = try XCTUnwrap(LoomRasterSpace.context(width: 8, height: 8, space: LoomRasterSpace.sRGB))
        srcCtx.setFillColor(LoomTheme.rgb(0xFFFFFF))
        srcCtx.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        let srcImage = try XCTUnwrap(srcCtx.makeImage())
        let tinted = try XCTUnwrap(ImageLayer.tinted(srcImage, LoomTheme.rgb(0x00AAFF)))
        XCTAssertEqual(tinted.width, 8)
        XCTAssertEqual(tinted.height, 8)

        let shaderCtx = try XCTUnwrap(LoomShaderState.context(16, 16))
        XCTAssertEqual(shaderCtx.width, 16)
        XCTAssertEqual(shaderCtx.colorSpace?.name, CGColorSpace.sRGB)
        let packed = LoomShaderState.pack([.string("#ff8000"), .double(2.5)], theme: .light)
        XCTAssertEqual(packed.count, 32)
        XCTAssertEqual(packed[0], 1.0, accuracy: 0.01)
        XCTAssertEqual(packed[1], 128.0 / 255.0, accuracy: 0.01)
        XCTAssertEqual(packed[2], 0.0, accuracy: 0.01)
        XCTAssertEqual(packed[4], 2.5, accuracy: 0.001)

        let line = LoomTokenizedView.lineImage("Token", font: .systemFont(ofSize: 13), color: .white, maxWidth: 120, scale: 2)
        XCTAssertNotNil(line.image)
        XCTAssertGreaterThan(line.size.width, 0)

        let wallRGB = LoomWallpaperGradient.rgb(LoomTheme.rgb(0x336699))
        XCTAssertEqual(wallRGB.count, 3)
        XCTAssertEqual(wallRGB[0], 0x33 / 255.0, accuracy: 0.01)
        XCTAssertEqual(wallRGB[1], 0x66 / 255.0, accuracy: 0.01)
        XCTAssertEqual(wallRGB[2], 0x99 / 255.0, accuracy: 0.01)
    }
}
