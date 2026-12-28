#if os(Linux) || os(Windows)
import Foundation
import LoomCore
import LoomUI
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class FontFamilyTests: DesktopStageTextTestCase {
    func testARegisteredFaceShapesTheTextOfATheme() {
        let query: Value = ["name": "IBMPlexSans-SmBld", "size": 20]
        _ = LoomTextMeasure.font(query)
        let devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        let file = devkit.appendingPathComponent("gpui/fonts/IBMPlexSans-SemiBold.ttf")
        XCTAssertNil(LoomFont.named(file.path, size: 20))
        LoomFont.register(file)
        let family = LoomFontFamily(id: "plex", postScriptName: "IBMPlexSans", styles: [(.medium, "SmBld")])
        let font = family.medium(20)
        XCTAssertEqual(font.fontName, "IBMPlexSans-SmBld")
        XCTAssertEqual(LoomTextMeasure.font(query), font)
        XCTAssertEqual(font.weight, .semibold)
        XCTAssertEqual(font.ascender - font.descender, 26, accuracy: 0.01)
        let clusters = LoomTextShapers.current.clusters(of: "mmmm", style: LoomClusterStyle(font: font))
        XCTAssertEqual(clusters.reduce(0) { $0 + $1.advance }, 71.04, accuracy: 0.1)
    }

    func testAFontThatAHostChoseKeepsItsFamilyOnTheWayToTheFace() throws {
        let palette = try Palette(file: nil, name: "Day")
        XCTAssertEqual(palette.face(FontSpec(LoomFont(face: LoomFontFace(name: "Fira Sans"), size: 17))).family, "Fira Sans")
        XCTAssertEqual(palette.face(FontSpec(.systemFont(ofSize: 17))).family, Palette.system)
        XCTAssertEqual(palette.face(FontSpec(.monospacedSystemFont(ofSize: 17, weight: .regular))).family, Palette.monospaced)
    }

    func testAStyleOfTheAppIsDrawnInItsOwnFont() throws {
        var theme = LoomTheme(colors: [:], isDark: false)
        theme.fontFamily = .serif
        let plain = try Palette(theme), regular = try XCTUnwrap(LoomFont.named("Menlo-Regular", size: 11.5)), bold = try XCTUnwrap(LoomFont.named("CourierNewPS-BoldMT", size: 11.5))
        theme.nativeFonts = ["title": .systemFont(ofSize: 14, weight: .medium), "address": regular, "address.bold": bold]
        let palette = try Palette(theme), type = Typesetter(palette: palette, images: try Images(icons: nil, media: nil)), half = "UQBmZSoDVqNkYIHyXwWOLkgW"
        let faces = [FontSpec(style: "address"), FontSpec(style: "address", weight: "bold"), FontSpec(style: "title"), FontSpec(style: "title", size: 20)].map(palette.face)
        XCTAssertEqual(faces, [Face(family: Palette.monospaced, size: 11.5, weight: 400), Face(family: Palette.monospaced, size: 11.5, weight: 700),
                               Face(family: Palette.system, size: 14, weight: 500), Face(family: Palette.serif, size: 20, weight: 600)])
        let measured = TextQueries(type).again("text.measure", [.string(half), .record(LoomRecord(["name": .string("Menlo-Regular"), "size": .double(11.5)]))])
        XCTAssertEqual(measured.asList?.first, .double(type.oneLine(half, faces[0]).size.width.rounded(.up)))
        XCTAssertFalse(palette.hasFonts(of: plain))
        XCTAssertNotEqual(palette.identity, plain.identity)
    }

    func testARunThatNamesItsFontGetsThatFamily() throws {
        let type = try Typesetter(palette: Palette(file: nil, name: "light"), images: Images(icons: nil, media: nil))
        var named = LoomRun(location: 5, length: 5), code = LoomRun(location: 10, length: 4), rounded = LoomRun(location: 14, length: 3)
        named.fontName = "Fira Sans"
        code.code = true
        code.mono = true
        rounded.fontName = "Fira Sans"
        rounded.rounded = true
        let rich = LoomRichText(string: "plainnamedcoderun", runs: [LoomRun(location: 0, length: 5), named, code, rounded])
        let spans = type.content(rich, FontSpec(), Ink(0, 0, 0), 0, kern: 0, link: nil, shown: 1).spans
        XCTAssertEqual(spans.map(\.face.family), [Palette.system, "Fira Sans", Palette.monospaced, Palette.rounded])
        XCTAssertEqual(spans[2].face.size, spans[0].face.size - 1)
        XCTAssertEqual(spans[1].face.size, spans[0].face.size)
        var host = FontSpec(size: 15)
        host.family = "Fira Sans"
        XCTAssertEqual(type.content(rich, host, Ink(0, 0, 0), 0, kern: 0, link: nil, shown: 1).spans.map(\.face.family),
                       ["Fira Sans", "Fira Sans", Palette.monospaced, Palette.rounded])
    }

    func testAFamilyThatIsNotInstalledStillDrawsAndMeasuresTextWithTheFallbackFont() throws {
        let type = try Typesetter(palette: Palette(file: nil, name: "light"), images: Images(icons: nil, media: nil))
        func placed(_ name: String?) -> (content: Typesetter.Content, block: TextBlock) {
            var run = LoomRun(location: 0, length: 11)
            run.fontName = name
            let content = type.content(LoomRichText(string: "Hello world", runs: [run]), FontSpec(), Ink(0, 0, 0), 0, kern: 0, link: nil, shown: 1)
            return (content, type.block(Typesetter.Key(spans: content.spans, width: .infinity, base: type.palette.face(FontSpec()))))
        }
        let plain = placed(nil), unknown = placed("No Such Family Installed 4f1c")
        XCTAssertEqual(unknown.content.spans.map(\.face.family), ["No Such Family Installed 4f1c"])
        XCTAssertGreaterThan(unknown.block.size.width, 20)
        XCTAssertGreaterThan(unknown.block.size.height, 8)
        XCTAssertEqual(unknown.block.size.width, plain.block.size.width, accuracy: 0.5, "no installed font of that name: the fallback font sets the text")
        XCTAssertEqual(unknown.block.size.height, plain.block.size.height, accuracy: 0.5)
        var spec = FontSpec(size: 15)
        spec.family = "No Such Family Installed 4f1c"
        XCTAssertEqual(try Palette(file: nil, name: "Day").face(spec).family, "No Such Family Installed 4f1c")
        XCTAssertGreaterThan(type.block(Typesetter.Key(spans: type.content(LoomRichText(string: "Hello", runs: [LoomRun(location: 0, length: 5)]), spec, Ink(0, 0, 0), 0, kern: 0, link: nil, shown: 1).spans, width: .infinity)).size.width, 10)
    }
}
#endif
