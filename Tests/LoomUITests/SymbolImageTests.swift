import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class SymbolImageTests: XCTestCase {
    private static let symbols = ["key.fill", "eye.slash.fill", "laptopcomputer", "square.stack.3d.up.fill", "phone.down.fill", "exclamationmark.triangle.fill", "lock.fill"]

    @available(macOS 11.0, *)
    private func telegramTintedSymbol(_ name: String, pointSize: CGFloat, side: CGFloat, scale: CGFloat, fit: Bool, color: NSColor) -> CGImage? {
        guard let base = NSImage(systemSymbolName: name, accessibilityDescription: nil) else {
            return nil
        }
        let symbol = base.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: pointSize, weight: .semibold)) ?? base
        let pixels = Int(side * scale)
        guard let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
            return nil
        }
        context.scaleBy(x: scale, y: scale)
        let symbolSize = symbol.size
        let ratio = fit ? min(side / max(symbolSize.width, 1), side / max(symbolSize.height, 1), 1) : 1
        let drawSize = NSSize(width: symbolSize.width * ratio, height: symbolSize.height * ratio)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        symbol.draw(in: NSRect(x: (side - drawSize.width) / 2, y: (side - drawSize.height) / 2, width: drawSize.width, height: drawSize.height))
        NSGraphicsContext.restoreGraphicsState()
        context.setBlendMode(.sourceIn)
        context.setFillColor(color.cgColor)
        context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        return context.makeImage()
    }

    private func assertSame(_ a: CGImage, _ b: CGImage, _ message: String) {
        XCTAssertEqual(a.width, b.width, message)
        XCTAssertEqual(a.height, b.height, message)
        let x = bytes(a), y = bytes(b)
        guard x.count == y.count else { return }
        var alpha = 0, color = 0
        for i in 0..<x.count {
            let d = abs(Int(x[i]) - Int(y[i]))
            if i % 4 == 3 { alpha = max(alpha, d) } else { color = max(color, d) }
        }
        XCTAssertEqual(alpha, 0, "alpha differs: \(message)")
        XCTAssertEqual(color, 0, "colour differs: \(message)")
    }

    private func view(_ source: String, theme: LoomTheme = .light, scale: CGFloat) throws -> LoomView {
        let view = try loomView(source, width: 120, height: 120, theme: theme)
        view.setDeveloperRasterScale(scale)
        view.updateNow()
        return view
    }

    private func contents(_ view: LoomView, _ id: String) throws -> CGImage {
        let layer = try XCTUnwrap(view.element(id: id)?.renderObject as? ImageLayer)
        let contents = try XCTUnwrap(layer.contents)
        return contents as! CGImage
    }

    func testSymbolModifierCompilesToOneRecordProperty() throws {
        let document = try LoomCompiler.compile(#"Image("lock.fill").symbol(size: 18, weight: .semibold, fallback: "icon.optionLock").frame(width: 24, height: 24)"#)
        let props = document.nodes.flatMap(\.props).filter { $0.key == .symbol }
        XCTAssertEqual(props.count, 1)
        XCTAssertEqual(props.first?.value, .constant(.record(["size": .int(18), "weight": .string("semibold"), "fallback": .string("icon.optionLock")])))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Image("lock.fill").symbol(scale: 2)"#))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Image("lock.fill").symbol(size: 2, size: 3)"#))
    }

    func testSymbolAtPointSizeMatchesTelegramTintedSymbol() throws {
        guard #available(macOS 11.0, *) else { throw XCTSkip("SF Symbols need macOS 11") }
        let accent = LoomTheme.light.color(nil, default: "accent")
        let color = try XCTUnwrap(NSColor(cgColor: accent))
        var shrunk = false
        for scale: CGFloat in [1, 2] {
            for name in Self.symbols {
                let reference = try XCTUnwrap(telegramTintedSymbol(name, pointSize: 18, side: 24, scale: scale, fit: true, color: color))
                let natural = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 18, weight: .semibold))?.size ?? .zero
                if natural.width > 24 || natural.height > 24 { shrunk = true }
                let tinted = try view(#"VStack { Image("\#(name)").symbol(size: 18, weight: .semibold).frame(width: 24, height: 24).tint(.accent).id("a") }"#, scale: scale)
                assertSame(try contents(tinted, "a"), reference, "\(name) .tint(.accent) at \(scale)x")
                let tintedElement = try XCTUnwrap(tinted.element(id: "a"))
                assertSame(try XCTUnwrap(ImageLayer.image(for: tintedElement, size: CGSize(width: 24, height: 24), theme: .light, scale: scale)), reference, "\(name) .tint(.accent) in a flattened row at \(scale)x")
                let colored = try view(#"VStack { Image("\#(name)").symbol(size: 18, weight: .semibold).frame(width: 24, height: 24).color(.accent).id("a") }"#, scale: scale)
                assertSame(try contents(colored, "a"), reference, "\(name) .color(.accent) at \(scale)x")
                let element = try XCTUnwrap(colored.element(id: "a"))
                let flattened = try XCTUnwrap(ImageLayer.image(for: element, size: CGSize(width: 24, height: 24), theme: .light, scale: scale))
                assertSame(flattened, reference, "\(name) drawn into a flattened row at \(scale)x")
            }
        }
        XCTAssertTrue(shrunk, "at least one symbol is wider than the frame and shrinks to fit")
    }

    func testSymbolSizeKeepsTheGlyphAtItsNaturalSize() throws {
        guard #available(macOS 11.0, *) else { throw XCTSkip("SF Symbols need macOS 11") }
        func coverage(_ source: String) throws -> Int {
            let v = try view(source, scale: 1)
            return bytes(try contents(v, "a")).enumerated().filter { $0.offset % 4 == 3 && $0.element > 127 }.count
        }
        let natural = try coverage(#"VStack { Image("lock.fill").symbol(size: 10).frame(width: 40, height: 40).id("a") }"#)
        let scaled = try coverage(#"VStack { Image("lock.fill").frame(width: 40, height: 40).id("a") }"#)
        XCTAssertGreaterThan(natural, 0)
        XCTAssertLessThan(natural * 4, scaled, "a 10 pt symbol isn't scaled up to fill a 40 pt frame")
    }

    func testSymbolWithAContentModeIsABitmapOfItsNaturalSizeTheLayerScales() throws {
        guard #available(macOS 11.0, *) else { throw XCTSkip("SF Symbols need macOS 11") }
        let symbol = try XCTUnwrap(NSImage(systemSymbolName: "cube.transparent", accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 44, weight: .regular)))
        for scale: CGFloat in [1, 2] {
            let w = Int(ceil(symbol.size.width * scale)), h = Int(ceil(symbol.size.height * scale))
            let context = try XCTUnwrap(CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            let rect = CGRect(x: 0, y: 0, width: w, height: h)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
            symbol.draw(in: rect)
            NSGraphicsContext.restoreGraphicsState()
            context.setBlendMode(.sourceIn)
            context.setFillColor(CGColor(srgbRed: 0x8E / 255, green: 0x8E / 255, blue: 0x93 / 255, alpha: 0.7))
            context.fill(rect)
            let reference = try XCTUnwrap(context.makeImage())
            let v = try view(##"VStack { Image("cube.transparent").symbol(size: 44, weight: .regular).contentMode("fit").color(color("#8E8E93FF", setAlpha: 0.7)).frame(width: 64, height: 64).id("a") }"##, scale: scale)
            assertSame(try contents(v, "a"), reference, "cube.transparent at \(scale)x")
            XCTAssertEqual(try XCTUnwrap(v.element(id: "a")?.renderObject as? ImageLayer).contentsGravity, .resizeAspect)
            let element = try XCTUnwrap(v.element(id: "a"))
            assertSame(try XCTUnwrap(ImageLayer.image(for: element, size: CGSize(width: 64, height: 64), theme: .light, scale: scale)), reference, "flattened at \(scale)x")
        }
    }

    func testFallbackImageDrawsTintedWhereTheSymbolIsMissing() throws {
        let probe: CGImage = {
            let ctx = CGContext(data: nil, width: 12, height: 12, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.setFillColor(CGColor(red: 0.2, green: 0.9, blue: 0.1, alpha: 1))
            ctx.fill(CGRect(x: 3, y: 3, width: 6, height: 6))
            return ctx.makeImage()!
        }()
        var theme = LoomTheme.light
        theme.images = { $0 == "icon.symbolFallbackProbe" ? probe : nil }
        theme.imageScale = 1
        let v = try view(##"VStack { Image("loom.no.such.symbol").symbol(size: 18, fallback: "icon.symbolFallbackProbe").color("#FF0000").frame(width: 12, height: 12).id("a") }"##, theme: theme, scale: 1)
        let pixels = bytes(try contents(v, "a"))
        let center = (6 * 12 + 6) * 4
        XCTAssertEqual(Array(pixels[center..<center + 4]), [255, 0, 0, 255], "the fallback is filled with the symbol colour")
        XCTAssertEqual(pixels[3], 0, "the fallback keeps its own alpha")
        let tinted = try view(##"VStack { Image("loom.no.such.symbol").symbol(fallback: "icon.symbolFallbackProbe").color("#FF0000").tint("#0000FF").frame(width: 12, height: 12).id("a") }"##, theme: theme, scale: 1)
        let tintedPixels = bytes(try contents(tinted, "a"))
        XCTAssertEqual(Array(tintedPixels[center..<center + 4]), [0, 0, 255, 255], "an own tint wins over the symbol colour")
        let plain = try view(##"VStack { Image("icon.symbolFallbackProbe").color("#FF0000").frame(width: 12, height: 12).id("a") }"##, theme: theme, scale: 1)
        let plainPixels = bytes(try contents(plain, "a"))
        XCTAssertNotEqual(Array(plainPixels[center..<center + 4]), [255, 0, 0, 255], "the same theme image used directly keeps its colours")
        let switching = try view("state name = \"icon.symbolFallbackProbe\"\n" + ##"VStack { Image(name).symbol(fallback: "icon.symbolFallbackProbe").color("#FF0000").frame(width: 12, height: 12).id("a") }"##, theme: theme, scale: 1)
        XCTAssertNotEqual(Array(bytes(try contents(switching, "a"))[center..<center + 4]), [255, 0, 0, 255], "the theme image named directly keeps its colours")
        switching.runtime.set("name", .string("loom.no.such.symbol"))
        switching.updateNow()
        XCTAssertEqual(Array(bytes(try contents(switching, "a"))[center..<center + 4]), [255, 0, 0, 255], "switching to a missing symbol redraws the same image as its tinted fallback")
        if #available(macOS 11.0, *) {
            let available = try view(##"VStack { Image("lock.fill").symbol(size: 10, fallback: "icon.symbolFallbackProbe").color("#FF0000").frame(width: 12, height: 12).id("a") }"##, theme: theme, scale: 1)
            XCTAssertNotEqual(bytes(try contents(available, "a")), pixels, "an available symbol draws itself, not the fallback")
        }
    }

    func testMissingSymbolWithoutFallbackDrawsNothing() throws {
        let v = try view(##"VStack { Image("loom.no.such.symbol").symbol(size: 10).color("#FF0000").frame(width: 12, height: 12).id("a"); Image("loom.no.such.symbol").symbol(weight: .bold).frame(width: 12, height: 12).id("b"); Image("loom.no.such.symbol").frame(width: 12, height: 12).id("c") }"##, scale: 1)
        for id in ["a", "b"] {
            let layer = try XCTUnwrap(v.element(id: id)?.renderObject as? ImageLayer)
            XCTAssertNil(layer.contents, id)
        }
        XCTAssertNotNil((v.element(id: "c")?.renderObject as? ImageLayer)?.contents, "a plain missing image keeps its placeholder")
    }

    func testMissingSymbolDrawsNothingInFlattenedAndTintedImagesAndKeepsItsFallbackDot() throws {
        let v = try view(##"VStack { Image("loom.no.such.symbol").symbol(size: 10).frame(width: 12, height: 12).id("a"); Image("loom.no.such.symbol").symbol(size: 10).tint("#00FF00").frame(width: 12, height: 12).id("b"); Image("loom.no.such.symbol").frame(width: 12, height: 12).id("c"); Image("loom.no.such.symbol").symbol(size: 10, fallback: "loom.no.such.fallback").frame(width: 12, height: 12).id("d") }"##, scale: 1)
        func flat(_ id: String) throws -> CGImage? { ImageLayer.image(for: try XCTUnwrap(v.element(id: id)), size: CGSize(width: 12, height: 12), theme: .light, scale: 1) }
        XCTAssertNil(try flat("a"))
        XCTAssertNil(try flat("b"))
        XCTAssertNotNil(try flat("c"))
        XCTAssertNotNil(try flat("d"), "a document that names a fallback draws what it drew before")
        XCTAssertNotNil((v.element(id: "d")?.renderObject as? ImageLayer)?.contents)
    }

    func testAnUnframedSizedSymbolHasItsNaturalSizeAndPixels() throws {
        guard #available(macOS 11.0, *) else { throw XCTSkip("SF Symbols need macOS 11") }
        let accent = NSColor(srgbRed: 0.2, green: 0.5, blue: 0.9, alpha: 1)
        for name in ["lock.shield.fill", "key.fill", "laptopcomputer", "chevron.right"] {
            let symbol = try XCTUnwrap(NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: 15, weight: .semibold)))
            for scale in [1, 2] as [CGFloat] {
                let v = try view("VStack { Image(\"\(name)\").symbol(size: 15, weight: .semibold).tint(\"#3380E6\").id(\"a\") }", scale: scale)
                let element = try XCTUnwrap(v.element(id: "a"))
                XCTAssertEqual(element.frame.size, symbol.size, name)
                let w = Int(symbol.size.width * scale), h = Int(symbol.size.height * scale)
                let ctx = try XCTUnwrap(CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
                ctx.scaleBy(x: scale, y: scale)
                NSGraphicsContext.saveGraphicsState()
                NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: false)
                symbol.draw(in: NSRect(origin: .zero, size: symbol.size))
                NSGraphicsContext.restoreGraphicsState()
                ctx.setBlendMode(.sourceIn)
                ctx.setFillColor(accent.cgColor)
                ctx.fill(CGRect(origin: .zero, size: symbol.size))
                let drawn = try contents(v, "a")
                XCTAssertEqual([drawn.width, drawn.height], [w, h], "\(name) \(scale)")
                let ours = bytes(drawn), theirs = bytes(try XCTUnwrap(ctx.makeImage()))
                XCTAssertEqual(ours.count, theirs.count)
                XCTAssertLessThanOrEqual(zip(ours, theirs).map { abs(Int($0) - Int($1)) }.max() ?? 255, 1, "\(name) \(scale)")
            }
        }
        let v = try view(##"VStack { Image("lock.fill").symbol(weight: .bold).id("a"); Image("lock.fill").id("b"); Image("loom.no.such.symbol").symbol(size: 30).id("c") }"##, scale: 1)
        let plain = try XCTUnwrap(v.element(id: "b")).frame.size
        XCTAssertEqual(try XCTUnwrap(v.element(id: "a")).frame.size, plain, "without a size the box stays as it was")
        XCTAssertEqual(try XCTUnwrap(v.element(id: "c")).frame.size, plain)
    }
}
