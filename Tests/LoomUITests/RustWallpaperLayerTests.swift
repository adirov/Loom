#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class RustWallpaperLayerTests: RustPageTestCase {
    private let source = "Rect().fillWidth().fillHeight().gradient(type: \"wallpaper\")"
    private let colors = [0x7FA381, 0xFFF5C5, 0x336F55, 0xFBE37D].map { LoomTheme.rgb($0) }

    private struct Parts {
        let tiles: [CALayer], picture: CALayer, image: CGImage
    }

    private func dots(every step: Int) throws -> CGImage {
        let context = try XCTUnwrap(CGContext(data: nil, width: 40, height: 200, bitsPerComponent: 8, bytesPerRow: 160, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(gray: 0, alpha: 1))
        for y in stride(from: 0, to: 200, by: step) { context.fill(CGRect(x: y % 30, y: y, width: step / 2, height: step / 2)) }
        return try XCTUnwrap(context.makeImage())
    }

    private func show(_ mode: LoomWallpaperMode, isDark: Bool = false, in view: LoomView) {
        var theme = LoomTheme.light
        (theme.wallpaper, theme.isDark) = (mode, isDark)
        view.theme = theme
        finish(view)
    }

    private func finish(_ view: LoomView) {
        view.updateNow()
        view.rustPage?.flushPendingSync()
        CATransaction.flush()
    }

    private func parts(_ view: LoomView) throws -> Parts {
        func all(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(all) }
        let swift = Set(all(view.content).map(ObjectIdentifier.init))
        let drawn = all(try XCTUnwrap(view.layer)).filter { $0.contents != nil && !swift.contains(ObjectIdentifier($0)) }
        let pictures = drawn.filter { $0.name != "tile" }, picture = try XCTUnwrap(pictures.first)
        XCTAssertEqual(pictures.count, 1)
        XCTAssertTrue(drawn.allSatisfy { $0.animationKeys()?.isEmpty != false })
        return Parts(tiles: drawn.filter { $0.name == "tile" }, picture: picture, image: picture.contents as! CGImage)
    }

    private func pixels(_ view: LoomView) throws -> Data {
        let image = try coreAnimationImage(of: XCTUnwrap(view.layer))
        return Data(bytes: try XCTUnwrap(image.bitmapData), count: image.bytesPerRow * image.pixelsHigh)
    }

    private func checkAgainstAFreshPage(_ view: LoomView, _ mode: LoomWallpaperMode, isDark: Bool = false, _ step: String) throws {
        let shown = try pixels(view)
        XCTAssertGreaterThan(Set(shown).count, 8, step)
        _ = try playInEngine(isRust: true, source, size: view.bounds.size) { fresh in
            show(mode, isDark: isDark, in: fresh.view)
            XCTAssertEqual(try pixels(fresh.view), shown, step)
        }
    }

    func testAWiderPageKeepsTheLayersOfItsWallpaper() throws {
        let size = CGSize(width: 40, height: 200), mode = LoomWallpaperMode.pattern(try dots(every: 20), size: size, colors: colors, intensity: 50, rotation: 0)
        _ = try playInEngine(isRust: true, source, size: CGSize(width: 236, height: 400)) { hand in
            show(mode, in: hand.view)
            var before = try parts(hand.view), counts: Set<Int> = [], same = 0
            for width in Array(stride(from: 240, through: 316, by: 4)) + [280] {
                hand.view.setFrameSize(CGSize(width: width, height: 400))
                finish(hand.view)
                let now = try parts(hand.view)
                counts.insert(now.tiles.count)
                XCTAssertEqual(zip(before.tiles, now.tiles).filter { $0 !== $1 }.count, 0, "\(width): new tile layers")
                XCTAssertTrue(before.picture === now.picture, "\(width)")
                if (before.image.width, before.image.height) == (now.image.width, now.image.height) {
                    same += 1
                    XCTAssertTrue(before.image === now.image, "\(width): a new picture with the same pixels")
                }
                try checkAgainstAFreshPage(hand.view, mode, "\(width)")
                before = now
            }
            XCTAssertEqual(counts, [3, 4])
            XCTAssertGreaterThan(same, 5)
        }
    }

    func testAChangedWallpaperIsDrawnOnTheKeptLayers() throws {
        let size = CGSize(width: 40, height: 200), images = try (dots(every: 20), dots(every: 50))
        let steps: [(String, LoomWallpaperMode, Bool)] = [
            ("pattern", .pattern(images.1, size: size, colors: colors, intensity: 65, rotation: 0), false),
            ("opacity", .pattern(images.1, size: size, colors: colors, intensity: 80, rotation: 0), false),
            ("colors", .pattern(images.1, size: size, colors: colors.reversed(), intensity: 80, rotation: 0), false),
            ("one tile", .pattern(images.1, size: CGSize(width: 200, height: 200), colors: colors.reversed(), intensity: 80, rotation: 0), false),
            ("dark", .pattern(images.1, size: size, colors: colors.reversed(), intensity: 80, rotation: 0), true),
            ("light", .pattern(images.0, size: size, colors: colors, intensity: 50, rotation: 0), false),
        ]
        _ = try playInEngine(isRust: true, source, size: CGSize(width: 280, height: 400)) { hand in
            show(.pattern(images.0, size: size, colors: colors, intensity: 50, rotation: 0), in: hand.view)
            var seen = [try pixels(hand.view)]
            for (step, mode, isDark) in steps {
                show(mode, isDark: isDark, in: hand.view)
                try checkAgainstAFreshPage(hand.view, mode, isDark: isDark, step)
                seen.append(try pixels(hand.view))
            }
            XCTAssertEqual(Set(seen).count, steps.count)
            XCTAssertEqual(seen.first, seen.last)
        }
    }
}
#endif
