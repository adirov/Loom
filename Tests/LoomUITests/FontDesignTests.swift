import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
@testable import LoomTools

final class FontDesignTests: XCTestCase {
    private func texts(_ source: String) throws -> [Element] {
        let view = try rendered(source, width: 300, height: 300, encoded: true)
        var out: [Element] = []
        view.runtime.root.forEachDescendant { if $0.kind == .text { out.append($0) } }
        return out
    }

    private func legacy(_ base: NSFont, _ design: NSFontDescriptor.SystemDesign) -> NSFont {
        NSFont(descriptor: base.fontDescriptor.withDesign(design)!, size: base.pointSize)!
    }

    private func assertSame(_ a: NSFont, _ b: NSFont, _ text: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(a.fontName, b.fontName, file: file, line: line)
        XCTAssertEqual(a.pointSize, b.pointSize, file: file, line: line)
        func width(_ f: NSFont) -> Double { CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: f])), nil, nil, nil) }
        XCTAssertEqual(width(a), width(b), file: file, line: line)
    }

    func testRoundedFontsMatchTheLegacyFontDesign() throws {
        let t = try texts("""
        VStack {
            Text("500").font(size: 20, weight: .bold, design: .rounded)
            Text("12:59").font(size: 13).fontDesign(.rounded)
            Text("42").font(size: 15, weight: .bold).monospaced().fontDesign(.rounded)
            Text("Serif").font(size: 14).design(.serif)
            Text("plain").font(size: 13)
        }
        """)
        let theme = LoomTheme.light
        assertSame(theme.font(t[0].effectiveFont), legacy(.boldSystemFont(ofSize: 20), .rounded), "500")
        assertSame(theme.font(t[1].effectiveFont), legacy(.systemFont(ofSize: 13), .rounded), "12:59")
        assertSame(theme.font(t[2].effectiveFont), legacy(.monospacedSystemFont(ofSize: 15, weight: .bold), .rounded), "42")
        assertSame(theme.font(t[3].effectiveFont), legacy(.systemFont(ofSize: 14), .serif), "Serif")
        assertSame(theme.font(t[4].effectiveFont), .systemFont(ofSize: 13), "plain")
        XCTAssertNotEqual(theme.font(t[0].effectiveFont).fontName, NSFont.boldSystemFont(ofSize: 20).fontName)
    }

    private func glyphs(_ lines: [CTLine]) -> [CGGlyph] {
        var out: [CGGlyph] = []
        for line in lines {
            for case let run as CTRun in CTLineGetGlyphRuns(line) as NSArray {
                var glyphs = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
                CTRunGetGlyphs(run, CFRange(location: 0, length: glyphs.count), &glyphs)
                out += glyphs
            }
        }
        return out
    }

    private func glyphs(_ text: String, _ font: NSFont) -> [CGGlyph] {
        glyphs([CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font]))])
    }

    func testFontFeaturesTurnOnOpenTypeTagsAndInherit() throws {
        let t = try texts("""
        VStack {
            Text("$5").font(size: 24, weight: .bold, design: .rounded, features: ["cv09"])
            Text("$6").font(size: 24, weight: .bold, design: .rounded)
            Text("$7").font(size: 24).fontFeatures(["bad!", "x"])
            Text("$8").font(size: 24).fontFeatures("cv09,ss01,cv09")
        }.fontFeatures(["ss01"])
        """)
        XCTAssertEqual(t[0].effectiveFont.features, "cv09")
        XCTAssertEqual(t[1].effectiveFont.features, "ss01")
        XCTAssertEqual(t[2].effectiveFont.features, "ss01", "a list without a valid tag inherits")
        XCTAssertEqual(t[3].effectiveFont.features, "cv09,ss01")
        XCTAssertNil(FontSpec().features)
        XCTAssertEqual(FontSpec(features: "cv09").featureSet, t[0].effectiveFont.featureSet)
        let font = LoomTheme.light.font(t[0].effectiveFont)
        let settings = (font as NSFont).fontDescriptor.object(forKey: .featureSettings) as? [[NSFontDescriptor.FeatureKey: Any]]
        XCTAssertEqual(settings?.first?[NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureTag as String)] as? String, "cv09")
        XCTAssertEqual(font.pointSize, 24)
    }

    func testFontFeaturesDrawTheAlternateGlyph() throws {
        let view = try loomView("""
        state alternate = false
        Text("$").font(size: 48, weight: .bold, design: .rounded).fontFeatures(alternate ? ["cv09"] : []).id("t")
        """, width: 80, height: 80)
        let window = makeWindow(view, deferred: true)
        defer { window.contentView = nil }
        view.updateNow()
        let e = try XCTUnwrap(view.element(id: "t"))
        func drawn() throws -> (glyphs: [CGGlyph], pixels: Data) {
            let box = try XCTUnwrap(view.textBox(e))
            let image = try XCTUnwrap(view.snapshotImage(scale: 2))
            return (glyphs(box.lines), try XCTUnwrap(image.dataProvider?.data) as Data)
        }
        let rounded = legacy(.boldSystemFont(ofSize: 48), .rounded)
        let tag = NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureTag as String)
        let value = NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureValue as String)
        let alternateFont = try XCTUnwrap(NSFont(descriptor: rounded.fontDescriptor.addingAttributes([.featureSettings: [[tag: "cv09", value: 1]]]), size: 48))
        XCTAssertNotEqual(glyphs("$", rounded), glyphs("$", alternateFont), "the rounded system font has a cv09 dollar sign")

        let plain = try drawn()
        XCTAssertEqual(plain.glyphs, glyphs("$", rounded))
        view.runtime.set("alternate", .bool(true))
        view.updateNow()
        let alternate = try drawn()
        XCTAssertEqual(alternate.glyphs, glyphs("$", alternateFont))
        XCTAssertNotEqual(alternate.pixels, plain.pixels)
        view.runtime.set("alternate", .bool(false))
        view.updateNow()
        let back = try drawn()
        XCTAssertEqual(back.glyphs, plain.glyphs)
        XCTAssertEqual(back.pixels, plain.pixels)
    }

    func testSpansFromDataTakeAPostScriptFontName() throws {
        let view = try loomView("""
        state spans = [["text": "Typewriter", "name": "AmericanTypewriter"], ["text": " Missing", "name": "NoSuchFace-Bold"], ["text": " plain"]]
        Text(spans: spans).font(size: 15, weight: .semibold).lineLimit(1).id("t")
        """, width: 400, height: 40)
        view.updateNow()
        let box = try XCTUnwrap(view.rustPage?.drawnText("t"))
        var fonts: [String] = []
        for line in box.lines {
            for case let run as CTRun in CTLineGetGlyphRuns(line) as NSArray {
                let attributes = CTRunGetAttributes(run) as NSDictionary
                let font = attributes[kCTFontAttributeName as String] as! CTFont
                XCTAssertEqual(CTFontGetSize(font), 15)
                fonts.append(CTFontCopyPostScriptName(font) as String)
            }
        }
        let named = try XCTUnwrap(NSFont(name: "AmericanTypewriter", size: 15))
        let semibold = NSFont.systemFont(ofSize: 15, weight: .semibold)
        XCTAssertEqual(fonts.first, CTFontCopyPostScriptName(named) as String)
        XCTAssertEqual(fonts.dropFirst().first, CTFontCopyPostScriptName(semibold) as String)
        XCTAssertEqual(Array(glyphs(box.lines).prefix(10)), glyphs("Typewriter", named))
        let source = Value.list([.record(["text": .string("a"), "name": .string("Georgia-Bold")])])
        XCTAssertEqual(LoomParsedSpans(LoomSpans.parse(source)).asValueList(), source)
    }

    func testGlyphAtlasesTakeFontFeatures() throws {
        let plain = try XCTUnwrap(LoomGlyphAtlasSpec(LoomRecord(["glyphs": .string("$1"), "size": .int(24), "design": .string("rounded")])))
        let alternate = try XCTUnwrap(LoomGlyphAtlasSpec(LoomRecord(["glyphs": .string("$1"), "size": .int(24), "design": .string("rounded"), "features": .list([.string("cv09")])])))
        XCTAssertNil(plain.font.features)
        XCTAssertEqual(alternate.font.features, "cv09")
        XCTAssertNotEqual(plain, alternate)
    }

    func testDesignInheritsAndDefaultResets() throws {
        let t = try texts("""
        state round = true
        VStack {
            Text("a").font(size: 13)
            Text("b").font(size: 13).fontDesign(.default)
            Text("c").font(size: 13).monospaced("digits")
        }.fontDesign(round ? "rounded" : "default")
        """)
        let theme = LoomTheme.light
        assertSame(theme.font(t[0].effectiveFont), legacy(.systemFont(ofSize: 13), .rounded), "a")
        assertSame(theme.font(t[1].effectiveFont), .systemFont(ofSize: 13), "b")
        assertSame(theme.font(t[2].effectiveFont), legacy(.monospacedDigitSystemFont(ofSize: 13, weight: .regular), .rounded), "c1")
        XCTAssertEqual(t[0].effectiveFont.designName, "rounded")
        XCTAssertNil(FontSpec().designName)
    }

    func testChangingTheDesignRelaysOutTheText() throws {
        let view = try rendered("""
        state round = false
        Text("1000000").font(size: 20, weight: .bold).fontDesign(round ? "rounded" : "default").id("t")
        """, width: 300, height: 100, encoded: true)
        let e = try XCTUnwrap(view.element(id: "t"))
        let before = try XCTUnwrap(view.textBox(e)).size.width
        view.runtime.set("round", .bool(true))
        view.updateNow()
        XCTAssertEqual(view.element(id: "t")?.effectiveFont.designName, "rounded")
        let after = try XCTUnwrap(view.textBox(e)).size.width
        let rounded = CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: "1000000", attributes: [.font: legacy(.boldSystemFont(ofSize: 20), .rounded)])), nil, nil, nil)
        XCTAssertEqual(after, ceil(rounded), accuracy: 1)
        XCTAssertNotEqual(before, after)
    }
}
