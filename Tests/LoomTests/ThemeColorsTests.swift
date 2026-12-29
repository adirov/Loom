import Dispatch
import LoomGeometry
import XCTest
@testable import LoomCore

final class ThemeColorsTests: XCTestCase {
    func testColorTransformsKeepPrecisionAndLiteralTokens() {
        DispatchQueue.concurrentPerform(iterations: 200) { i in
            let name = ["aK", "aK", "aé", "ae\u{301}"][i % 4]
            XCTAssertEqual(ColorRef(string: name).map { Array($0.string.utf8) }, Array(name.utf8))
            XCTAssertEqual(ColorRef.operand("clear"), .rgba(0))
            XCTAssertNil(ColorRef(string: "clear"))
        }
        XCTAssertEqual(ColorRef(string: "accent@1"), .token("accent"))
        XCTAssertEqual(ColorRef(string: "a+b~0"), .token("a"))
        XCTAssertEqual(ColorRef(string: "a+b~1"), .token("b"))
        XCTAssertEqual(ColorRef(string: "🌿@1"), .token("🌿"))
        XCTAssertEqual(ColorRef.rgba(0x0011220a).string, "#0011220a")
        let fraction = 0.123456789012345
        let base = ColorRef.token("a+b")
        let pair = ColorRef.themed(base, .token("none"))
        XCTAssertEqual(ColorRef.withAlpha(pair, fraction), .themed(.fixed(base, fraction), .fixed(.token("none"), fraction)))
        XCTAssertEqual(ColorRef.mixedGenericRGB(base, .rgba(0), fraction, hsb: true), .mixHSB(base, .rgba(0), fraction))
        XCTAssertEqual(ColorRef.hsl(.nan, .infinity, 50), 0x808080ff)
        XCTAssertEqual(ColorRef.hsl(-120, 100, 50, 0.5), 0x0000ff80)
        XCTAssertEqual(ColorRef.withOpacity(.token("a"), .nan), .token("a"))
        XCTAssertNil(ColorRef.withAlpha(.token("a"), .infinity))
    }

    private func hsb(_ red: Double, _ green: Double, _ blue: Double) -> [Double] {
        let color = LoomHSBColor(red: red, green: green, blue: blue)
        return [color.hue, color.saturation, color.brightness]
    }

    private func rgb(_ hue: Double, _ saturation: Double, _ brightness: Double) -> [Double] {
        let color = LoomHSBColor(hue: hue, saturation: saturation, brightness: brightness).rgb
        return [color.red, color.green, color.blue]
    }

    private func assertClose(_ got: SIMD4<Double>, _ wanted: SIMD4<Double>, line: UInt = #line) {
        for index in 0 ..< 4 { XCTAssertEqual(got[index], wanted[index], accuracy: 1e-12, "\(got)", line: line) }
    }

    private func assertMix(_ from: SIMD4<Double>, _ to: SIMD4<Double>, _ fraction: Double, _ expected: SIMD4<Double>, line: UInt = #line) {
        assertClose(ColorRef.mixedHSBComponents(from, to, fraction), expected, line: line)
    }

    func testHuesStartAtRedAndStayBelowOne() {
        XCTAssertEqual(hsb(1, 0, 0), [0, 1, 1])
        XCTAssertEqual(hsb(1, 1, 0), [1.0 / 6, 1, 1])
        XCTAssertEqual(hsb(0, 1, 0), [2.0 / 6, 1, 1])
        XCTAssertEqual(hsb(0, 1, 1), [0.5, 1, 1])
        XCTAssertEqual(hsb(0, 0, 1), [4.0 / 6, 1, 1])
        XCTAssertEqual(hsb(1, 0, 1), [5.0 / 6, 1, 1])
        XCTAssertEqual(hsb(0.25, 0.5, 0.375), [2.5 / 6, 0.5, 0.5])
    }

    func testGraysHaveNoHueOrSaturation() {
        XCTAssertEqual(hsb(0, 0, 0), [0, 0, 0])
        XCTAssertEqual(hsb(0.4, 0.4, 0.4), [0, 0, 0.4])
        XCTAssertEqual(rgb(0.7, 0, 0.4), [0.4, 0.4, 0.4])
    }

    func testEverySectorOfTheWheelHasItsColour() {
        XCTAssertEqual(rgb(0, 1, 1), [1, 0, 0])
        XCTAssertEqual(rgb(0.125, 1, 1), [1, 0.75, 0])
        XCTAssertEqual(rgb(0.25, 1, 1), [0.5, 1, 0])
        XCTAssertEqual(rgb(0.375, 1, 1), [0, 1, 0.25])
        XCTAssertEqual(rgb(0.625, 1, 1), [0, 0.25, 1])
        XCTAssertEqual(rgb(0.75, 1, 1), [0.5, 0, 1])
        XCTAssertEqual(rgb(0.875, 1, 1), [1, 0, 0.75])
        XCTAssertEqual(rgb(0.25, 0.5, 0.5), [0.375, 0.5, 0.25])
    }

    func testHuesOutsideOneTurnWrapAround() {
        XCTAssertEqual(rgb(1, 1, 1), rgb(0, 1, 1))
        XCTAssertEqual(rgb(1.25, 1, 1), rgb(0.25, 1, 1))
        XCTAssertEqual(rgb(-0.25, 1, 1), rgb(0.75, 1, 1))
    }

    func testMixesTakeTheShorterWayAroundTheWheel() {
        let red = SIMD4(1.0, 0, 0, 1), yellow = SIMD4(1.0, 1, 0, 1), cyan = SIMD4(0.0, 1, 1, 1), blue = SIMD4(0.0, 0, 1, 1)
        assertMix(red, yellow, 0.5, [1, 0.5, 0, 1])
        assertMix(red, blue, 0.5, [1, 0, 1, 1])
        assertMix(blue, red, 0.5, [1, 0, 1, 1])
        assertMix(red, cyan, 0.5, [0.5, 1, 0, 1])
        assertMix(cyan, red, 0.5, [0.5, 1, 0, 1])
    }

    func testMixesKeepTheirEndsAndFadeTheAlpha() {
        let ink = SIMD4(0.2, 0.4, 0.8, 0.2), paper = SIMD4(0.9, 0.3, 0.6, 0.6)
        assertMix(ink, paper, 0, ink)
        assertMix(ink, paper, 1, paper)
        assertMix([1, 0, 0, 0.2], [1, 0, 0, 0.6], 0.25, [1, 0, 0, 0.3])
        assertMix([0.5, 0.5, 0.5, 1], [0, 0, 1, 1], 0.5, [0.75, 0.375, 0.75, 1])
    }

    func testAShadeScalesTheStrongestChannelAndKeepsTheAlpha() {
        assertClose(ColorRef.scaledBrightness([0.2, 0.4, 0.8, 0.75], 0.5), [0.1, 0.2, 0.4, 0.75])
        assertClose(ColorRef.scaledBrightness([0.2, 0.4, 0.8, 0.75], 1.5), [0.25, 0.5, 1, 0.75])
        assertClose(ColorRef.scaledBrightness([0, 0, 0, 0.5], 1.5), [0, 0, 0, 0.5])
        XCTAssertEqual(ColorRef.shaded(.rgba(0xff80_0040), 0.5), .rgba(0x8040_0040))
        XCTAssertEqual(ColorRef.shaded(.rgba(0x4080_ffcc), 2), .rgba(0x4080_ffcc))
        XCTAssertEqual(ColorRef.shaded(.rgba(0x0000_0033), 4), .rgba(0x0000_0033))
    }

    func testAMixCountsEachColourByItsAlpha() {
        assertClose(ColorRef.mixedComponents([1, 0, 0, 1], [0, 0, 1, 1], 0.25), [0.75, 0, 0.25, 1])
        assertClose(ColorRef.mixedComponents([0, 0, 0, 1], [1, 0.5, 0, 0.5], 0.5), [1.0 / 3, 0.5 / 3, 0, 0.75])
        assertClose(ColorRef.mixedComponents([0.2, 0.4, 0.8, 1], [0, 0, 0, 0], 0.5), [0.2, 0.4, 0.8, 0.5])
        assertClose(ColorRef.mixedComponents([1, 0, 0, 0], [0, 0, 1, 0], 0.5), .zero)
        XCTAssertEqual(ColorRef.mixed(.rgba(0x0000_00ff), .rgba(0xffff_ff33), 0.25), .rgba(0x1010_10cc))
        XCTAssertEqual(ColorRef.mixed(.rgba(0xff00_0000), .rgba(0x0000_ff00), 0.5), .rgba(0))
    }

    func testAColourKeepsItsBytes() {
        for value: UInt32 in [0, 0x0102_0304, 0x7f80_81fe, 0xffff_ffff] { XCTAssertEqual(ColorRef.packed(ColorRef.components(value)), value) }
        XCTAssertEqual(ColorRef.packed([-1, 0.5, 2, 1]), 0x0080_ffff)
    }

    func testShadedTokensNameTheirBaseAndFactor() {
        for (token, base, factor) in [("red.darker", "red", 0.85), ("card.lighter", "card", 1.15), ("red.darker.lighter", "red.darker", 1.15), (".darker", "", 0.85)] {
            let shade = ColorRef.shadedToken(token)
            XCTAssertEqual(shade?.base, base, token)
            XCTAssertEqual(shade?.factor, factor, token)
        }
        for plain in ["", "red", "darker", "red.darkers", "red.Darker", "red.lighter "] {
            XCTAssertNil(ColorRef.shadedToken(plain), plain)
        }
    }

    func testTokenOverridesKeepTheLayerOrderAndSkipWhatIsNoColour() {
        let tokens = Value.record(LoomRecord(["accent": .string("red"), "broken": .string("nope@"), "gone": .string("clear"), "size": .int(4)]))
        let state = Value.record(LoomRecord(["accent": .string("#00ff00")]))
        let overrides = ColorRef.tokenOverrides(in: [tokens, nil, .null, .string("accent"), state])
        XCTAssertEqual(overrides.map { $0.token }, ["accent", "accent"])
        XCTAssertEqual(overrides.map { $0.color }, [.token("red"), .rgba(0x00ff_00ff)])
        XCTAssertTrue(ColorRef.tokenOverrides(in: [nil, .record(LoomRecord())]).isEmpty)
    }

    func testHexRGBARecordFieldsLibraryEnumsAndTextMeasureBuilders() throws {
        XCTAssertEqual(ColorRef.hexRGBA("#112233"), 0x1122_33ff)
        XCTAssertEqual(ColorRef.hexRGBA("#11223380"), 0x1122_3380)
        for bad in ["#123", "#12345", "112233", "#11223g", ""] { XCTAssertNil(ColorRef.hexRGBA(bad), bad) }

        let fields = try LoomRecordFields(.record(["name": "chat", "count": 3, "flag": true, "null": .null, "items": ["a", "b"]]))
        XCTAssertEqual(try fields.text("name"), "chat")
        XCTAssertEqual(try fields.integer("count"), 3)
        XCTAssertEqual(try fields.flag("flag"), true)
        XCTAssertNil(try fields.optionalText("null"))
        XCTAssertNil(try fields.optionalText("missing"))
        XCTAssertEqual(try fields.optionalTexts("items"), ["a", "b"])
        XCTAssertThrowsError(try fields.integer("name"))
        XCTAssertThrowsError(try fields.flag("count"))

        for kind in LoomFunction.Kind.allCases { XCTAssertEqual(LoomFunction.Kind(named: kind.name), kind) }
        for access in LoomAccess.allCases { XCTAssertEqual(LoomAccess(named: access.name), access) }
        for sensitivity in LoomSensitivity.allCases { XCTAssertEqual(LoomSensitivity(named: "\(sensitivity)"), sensitivity) }
        XCTAssertNil(LoomFunction.Kind(named: "verb"))
        XCTAssertNil(LoomAccess(named: "root"))
        XCTAssertNil(LoomSensitivity(named: "unknown"))

        XCTAssertEqual(LoomTextMeasure.rectValue(LoomRect(x: 1, y: -2, width: 3, height: 4)), [1.0, -2.0, 3.0, 4.0])
        for bad in [nil, LoomRect.null, LoomRect(x: 0, y: 0, width: 0, height: 4), LoomRect(x: .nan, y: 0, width: 2, height: 2), LoomRect(x: 0, y: 0, width: .infinity, height: 2)] as [LoomRect?] {
            XCTAssertEqual(LoomTextMeasure.rectValue(bad), .null)
        }
        XCTAssertEqual(LoomTextMeasure.inkScale(2), 2)
        XCTAssertEqual(LoomTextMeasure.inkScale(16), 16)
        for bad in [Value.int(0), -1, 16.5, .double(.nan), .null] { XCTAssertNil(LoomTextMeasure.inkScale(bad)) }
        XCTAssertEqual(LoomTextMeasure.containerRoom(40), 30.0)
        XCTAssertEqual(LoomTextMeasure.containerRoom(4), 1.0)
        XCTAssertEqual(LoomTextMeasure.containerRoom(.null), .null)
        XCTAssertEqual(LoomTextMeasure.frameValue(y: 13, width: 10.2, height: 16, line: 0, lineLimit: 1, startsRightToLeft: false, containsRightToLeft: true),
                       .record(["y": 13.0, "width": 11.0, "height": 16.0, "rtl": true]))
        XCTAssertEqual(LoomTextMeasure.fontMetricsValue(ascender: 12, descender: -3, leading: 0, capHeight: 9, xHeight: 6),
                       .record(["ascender": 12.0, "descender": -3.0, "leading": 0.0, "capHeight": 9.0, "xHeight": 6.0]))
    }
}
