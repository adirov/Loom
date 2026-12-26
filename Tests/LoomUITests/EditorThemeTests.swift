import AppKit
import XCTest
import LoomUI
@testable import LoomCore
@testable import LoomTools

final class EditorThemeTests: XCTestCase {
    func testPreviewDevicePresetsAndChromeThemeParity() {
        XCTAssertEqual(LoomPreviewDevicePreset.allCases.count, 9)
        XCTAssertNil(LoomPreviewDevicePreset.fit.size)
        XCTAssertEqual(LoomPreviewDevicePreset.fit.frameStyle, .none)
        XCTAssertEqual(LoomPreviewDevicePreset.sheet380.size, CGSize(width: 380, height: 0))
        XCTAssertEqual(LoomPreviewDevicePreset.sheet380.frameStyle, .sheet)
        XCTAssertEqual(LoomPreviewDevicePreset.floatingPanel.size, CGSize(width: 360, height: 480))
        XCTAssertEqual(LoomPreviewDevicePreset.floatingPanel.frameStyle, .floatingPanel)
        XCTAssertEqual(LoomPreviewDevicePreset.sidePanel.frameStyle, .sidePanel)
        XCTAssertEqual(LoomPreviewDevicePreset.widgetLarge.frameStyle, .widget)

        let light = EditorDesign.chromeTheme(dark: false)
        let dark = EditorDesign.chromeTheme(dark: true)
        XCTAssertFalse(light.isDark)
        XCTAssertTrue(dark.isDark)
        XCTAssertEqual(Set(light.colors.keys), Set(dark.colors.keys))
    }

    func testInlineImagesFollowTheSelectedPreviewTheme() throws {
        _ = NSApplication.shared
        LoomCompilation.useInProcessCompiler()
        func image(_ color: UInt32) throws -> CGImage {
            let context = try XCTUnwrap(CGContext(data: nil, width: 16, height: 16, bitsPerComponent: 8, bytesPerRow: 0,
                                                   space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.setFillColor(LoomTheme.rgb(color))
            context.fill(CGRect(x: 0, y: 0, width: 16, height: 16))
            return try XCTUnwrap(context.makeImage())
        }
        let red = try image(0xff0000), blue = try image(0x0000ff), green = try image(0x00ff00)
        var firstTheme = LoomTheme.light
        firstTheme.images = { $0 == "icon.cover" ? red : ($0 == "icon.control" ? green : nil) }
        var secondTheme = firstTheme
        secondTheme.images = { $0 == "icon.cover" ? blue : ($0 == "icon.control" ? green : nil) }
        let source = """
        VStack {
            Image("icon.cover").frame(width: 40, height: 40)
            Image("icon.control").frame(width: 40, height: 40)
        }
        """
        let suite = "InlineImageThemeTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        var config = LoomEditorConfiguration(title: "Inline Images", source: source, context: LoomUIContext(theme: firstTheme, localize: { $0 }),
                                             themes: [("Original", firstTheme), ("Alternate", secondTheme)])
        config.layoutStore = LoomEditorLayoutStore(defaults: defaults)
        let frame = NSRect(x: 0, y: 0, width: 1300, height: 800)
        let window = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .aqua)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let editor = LoomEditorView(config, frame: frame)
        window.contentView = editor
        editor.layoutSubtreeIfNeeded()
        XCTAssertNil(editor.errorText)

        func paintedPixels() throws -> [Int] {
            let code = editor.codeView
            let capture = code.bounds.intersection(NSRect(x: 0, y: 0, width: 500, height: 90))
            let rep = try XCTUnwrap(code.bitmapImageRepForCachingDisplay(in: capture))
            code.cacheDisplay(in: capture, to: rep)
            let image = try XCTUnwrap(rep.cgImage)
            let width = image.width, height = image.height
            let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                                   space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            let rgba = try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
            var counts = [0, 0, 0]
            for pixel in stride(from: 0, to: rgba.count, by: 4) {
                let red = rgba[pixel], green = rgba[pixel + 1], blue = rgba[pixel + 2]
                if red > 230, green < 25, blue < 25 { counts[0] += 1 }
                if green > 230, red < 25, blue < 25 { counts[1] += 1 }
                if blue > 230, red < 25, green < 25 { counts[2] += 1 }
            }
            return counts
        }

        let before = try paintedPixels()
        XCTAssertGreaterThan(before[0], 0)
        XCTAssertGreaterThan(before[1], 0)
        XCTAssertEqual(before[2], 0)
        editor.selectTheme(1)
        let after = try paintedPixels()
        XCTAssertEqual(after, [0, before[1], before[0]])
        editor.selectTheme(0)
        XCTAssertEqual(try paintedPixels(), before)
    }

    func testEditorDesignHexColorParsingFormattingAndSearchStyle() {
        let rgb = EditorDesign.parseHexColor("#2EA6FF")
        XCTAssertNotNil(rgb)
        XCTAssertEqual(EditorDesign.hexString(rgb!.cgColor), "#2EA6FF")

        let rgba = EditorDesign.parseHexColor("#2ea6ff80")
        XCTAssertNotNil(rgba)
        XCTAssertEqual(EditorDesign.hexString(rgba!.cgColor), "#2EA6FF (50%)")

        let nearOpaque = NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 0.996)
        XCTAssertEqual(EditorDesign.hexString(nearOpaque.cgColor), "#FF0000")

        let gray = CGColor(gray: 0.5, alpha: 1)
        XCTAssertFalse(EditorDesign.hexString(gray).isEmpty)

        for invalid in ["", "2EA6FF", "#123", "#1234", "#12345", "#1234567", "#123456789", "#GGGGGG", "#12345Z"] {
            XCTAssertNil(EditorDesign.parseHexColor(invalid), invalid)
        }

        let style = EditorDesign.searchStyle(dark: true)
        XCTAssertEqual(style.searchImage.width, 32)
        XCTAssertEqual(style.searchImage.height, 32)
        XCTAssertEqual(style.clearImage.width, 32)
        XCTAssertEqual(style.clearImage.height, 32)
        XCTAssertEqual(style.placeholder, "Search")
        XCTAssertEqual(style.cornerRadius, 15)
    }
}
