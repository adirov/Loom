import XCTest
@testable import LoomCore

final class StyleAndSpansCOWTests: XCTestCase {
    func testStyledMarkdownKeepsUTF16RangesAndCanonicalAttributes() throws {
        let rows: Value = .list([
            .record(["text": .string("🙂**a**"), "color": .string("text"), "italic": .bool(true)]),
            .record(["text": .string("[b](target)"), "strike": .bool(true)]),
        ])
        let text = LoomSpans.parse(rows, markdown: LoomRichMarkdown.mode, boldInk: nil)
        XCTAssertEqual(text.string, "🙂ab")
        XCTAssertEqual(text.runs.map(\.range), [NSRange(location: 0, length: 2), NSRange(location: 2, length: 1), NSRange(location: 3, length: 1)])
        let bold = try XCTUnwrap(text.runs.first { $0.weight == "bold" })
        XCTAssertEqual(bold.color?.string, "text")
        XCTAssertTrue(bold.italic)
        let link = try XCTUnwrap(text.runs.last)
        XCTAssertEqual(link.link, "target")
        XCTAssertTrue(link.strike)
        let styled = LoomSpans.parse(.list([.record(["text": .string("abc"), "size": .int(300), "kern": .int(-200),
                                                    "backgroundPadding": .int(24), "name": .string("Fixture"), "style": .string("title")])]))
        let run = try XCTUnwrap(styled.runs.first)
        XCTAssertEqual(run.size, 200)
        XCTAssertEqual(run.kern, -100)
        XCTAssertEqual(run.backgroundPadding, 16)
        XCTAssertEqual(run.fontName, "Fixture")
        XCTAssertEqual(run.style, "title")
    }

    func testStyleRareBoxesUniqueInPlaceMutationPreservesIdentity() throws {
        var style = Style()
        XCTAssertNil(style.rare)
        XCTAssertEqual(style.borderWidth, 0)
        XCTAssertEqual(style.minValue, 0)
        XCTAssertEqual(style.maxValue, 1)
        XCTAssertEqual(style.placeholder, "")
        XCTAssertEqual(style.chartType, "line")
        XCTAssertEqual(style.accessibilityLabel, "")
        XCTAssertEqual(style.zIndex, 0)
        XCTAssertEqual(style.pressScale, 1)
        XCTAssertEqual(style.priority, 0)
        XCTAssertEqual(style.blur, 0)

        style.borderWidth = 2
        let rare = ObjectIdentifier(try XCTUnwrap(style.rare))
        style.shadow = 4
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)

        style.blur = 6
        let fx = ObjectIdentifier(try XCTUnwrap(style.rare?.v.fx))
        style.blend = "multiply"
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.fx.map(ObjectIdentifier.init), fx)

        style.placeholder = "first"
        let text = ObjectIdentifier(try XCTUnwrap(style.rare?.v.text))
        style.markdown = "bold"
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.text.map(ObjectIdentifier.init), text)

        style.minValue = 10
        let control = ObjectIdentifier(try XCTUnwrap(style.rare?.v.control))
        style.maxValue = 50
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.control.map(ObjectIdentifier.init), control)

        style.chartType = "bar"
        let chart = ObjectIdentifier(try XCTUnwrap(style.rare?.v.control?.v.chart))
        style.onZoom = 7
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.control.map(ObjectIdentifier.init), control)
        XCTAssertEqual(style.rare?.v.control?.v.chart.map(ObjectIdentifier.init), chart)

        style.accessibilityLabel = "label"
        let access = ObjectIdentifier(try XCTUnwrap(style.rare?.v.access))
        style.accessibilityHelp = "help"
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.access.map(ObjectIdentifier.init), access)

        style.zIndex = 3
        let motion = ObjectIdentifier(try XCTUnwrap(style.rare?.v.motion))
        style.transition = "fade"
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.motion.map(ObjectIdentifier.init), motion)

        style.pressScale = 0.95
        let interact = ObjectIdentifier(try XCTUnwrap(style.rare?.v.interact))
        style.tooltip = "tip"
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.interact.map(ObjectIdentifier.init), interact)

        style.priority = 2
        let layout = ObjectIdentifier(try XCTUnwrap(style.rare?.v.layout))
        style.minWidth = 44
        XCTAssertEqual(style.rare.map(ObjectIdentifier.init), rare)
        XCTAssertEqual(style.rare?.v.layout.map(ObjectIdentifier.init), layout)

        XCTAssertEqual(style.borderWidth, 2)
        XCTAssertEqual(style.shadow, 4)
        XCTAssertEqual(style.blur, 6)
        XCTAssertEqual(style.blend, "multiply")
        XCTAssertEqual(style.placeholder, "first")
        XCTAssertEqual(style.markdown, "bold")
        XCTAssertEqual(style.minValue, 10)
        XCTAssertEqual(style.maxValue, 50)
        XCTAssertEqual(style.chartType, "bar")
        XCTAssertEqual(style.onZoom, 7)
        XCTAssertEqual(style.accessibilityLabel, "label")
        XCTAssertEqual(style.accessibilityHelp, "help")
        XCTAssertEqual(style.zIndex, 3)
        XCTAssertEqual(style.transition, "fade")
        XCTAssertEqual(style.pressScale, 0.95)
        XCTAssertEqual(style.tooltip, "tip")
        XCTAssertEqual(style.priority, 2)
        XCTAssertEqual(style.minWidth, 44)
        XCTAssertTrue(style.hasSurface)
        XCTAssertTrue(style.hasNonShapeEffects)
        XCTAssertTrue(style.needsLayer)
    }

    func testStyleCopyOnWriteIsolatesAllSubBoxesAndPreservesEqualityAndHashing() throws {
        var original = Style()
        original.borderWidth = 1
        original.blur = 2
        original.placeholder = "orig"
        original.minValue = 5
        original.chartType = "area"
        original.accessibilityLabel = "origLabel"
        original.zIndex = 1
        original.tooltip = "origTip"
        original.priority = 1

        var copy = original
        XCTAssertEqual(copy, original)
        XCTAssertEqual(copy.hashValue, original.hashValue)
        XCTAssertTrue(copy.rare === original.rare)

        copy.chartType = "stacked"
        XCTAssertFalse(copy.rare === original.rare)
        XCTAssertFalse(copy.rare?.v.control === original.rare?.v.control)
        XCTAssertFalse(copy.rare?.v.control?.v.chart === original.rare?.v.control?.v.chart)
        XCTAssertTrue(copy.rare?.v.fx === original.rare?.v.fx)
        XCTAssertTrue(copy.rare?.v.text === original.rare?.v.text)
        XCTAssertTrue(copy.rare?.v.access === original.rare?.v.access)
        XCTAssertTrue(copy.rare?.v.motion === original.rare?.v.motion)
        XCTAssertTrue(copy.rare?.v.interact === original.rare?.v.interact)
        XCTAssertTrue(copy.rare?.v.layout === original.rare?.v.layout)
        XCTAssertEqual(original.chartType, "area")
        XCTAssertEqual(copy.chartType, "stacked")
        XCTAssertNotEqual(copy, original)

        copy.blur = 8
        copy.placeholder = "copy"
        copy.accessibilityLabel = "copyLabel"
        copy.zIndex = 9
        copy.tooltip = "copyTip"
        copy.priority = 4
        copy.borderWidth = 3

        XCTAssertEqual(original.borderWidth, 1)
        XCTAssertEqual(original.blur, 2)
        XCTAssertEqual(original.placeholder, "orig")
        XCTAssertEqual(original.minValue, 5)
        XCTAssertEqual(original.chartType, "area")
        XCTAssertEqual(original.accessibilityLabel, "origLabel")
        XCTAssertEqual(original.zIndex, 1)
        XCTAssertEqual(original.tooltip, "origTip")
        XCTAssertEqual(original.priority, 1)

        var rebuilt = Style()
        rebuilt.priority = 4
        rebuilt.tooltip = "copyTip"
        rebuilt.zIndex = 9
        rebuilt.accessibilityLabel = "copyLabel"
        rebuilt.chartType = "stacked"
        rebuilt.minValue = 5
        rebuilt.placeholder = "copy"
        rebuilt.blur = 8
        rebuilt.borderWidth = 3

        XCTAssertEqual(rebuilt, copy)
        XCTAssertEqual(rebuilt.hashValue, copy.hashValue)
    }

    func testFontFeatureStringAllowsSpacesAroundCommas() {
        XCTAssertEqual(FontSpec(features: "ss01, tnum").features, "ss01,tnum")
        XCTAssertEqual(LoomFontFeatures.tags(of: LoomFontFeatures.set(of: .string(" cv09 ,ss01 "))), "cv09,ss01")
    }

    func testLoomRunRareCopyOnWriteEqualityAndIsPlain() throws {
        var run = LoomRun(location: 0, length: 5)
        XCTAssertTrue(run.isPlain)
        XCTAssertNil(run.rare)

        run.link = nil
        run.emoji = nil
        run.image = nil
        run.background = nil
        run.backgroundPadding = nil
        run.quote = nil
        run.color = nil
        XCTAssertNil(run.rare)
        XCTAssertTrue(run.isPlain)

        run.weight = "bold"
        XCTAssertNil(run.rare)
        XCTAssertEqual(run.weight, "bold")
        XCTAssertFalse(run.isPlain)

        run.weight = "extraBoldCustom"
        let rare = ObjectIdentifier(try XCTUnwrap(run.rare))
        XCTAssertEqual(run.weight, "extraBoldCustom")
        run.link = "https://telegram.org"
        XCTAssertEqual(run.rare.map(ObjectIdentifier.init), rare)

        var copy = run
        XCTAssertEqual(copy, run)
        XCTAssertEqual(copy.hashValue, run.hashValue)
        XCTAssertTrue(copy.rare === run.rare)

        copy.link = "https://example.com"
        XCTAssertFalse(copy.rare === run.rare)
        XCTAssertEqual(run.link, "https://telegram.org")
        XCTAssertEqual(copy.link, "https://example.com")
        XCTAssertNotEqual(copy, run)

        run.color = .rgba(0x112233FF)
        XCTAssertEqual(run.color, .rgba(0x112233FF))
        run.color = .token("accent")
        XCTAssertEqual(run.color, .token("accent"))
        run.color = .rgba(0x445566FF)
        XCTAssertEqual(run.color, .rgba(0x445566FF))
        XCTAssertNil(run.rare?.color)

        var reset = LoomRun(location: 2, length: 3)
        reset.link = "https://t.me"
        reset.background = .token("bg")
        reset.backgroundPadding = 4
        reset.emoji = "123"
        reset.image = "img"
        reset.quote = LoomQuote(id: "q1", color: .token("accent"))
        XCTAssertFalse(reset.isPlain)
        reset.link = nil
        reset.background = nil
        reset.backgroundPadding = nil
        reset.emoji = nil
        reset.image = nil
        reset.quote = nil
        XCTAssertNotNil(reset.rare)
        XCTAssertTrue(reset.isPlain)

        let fresh = LoomRun(location: 2, length: 3)
        XCTAssertNil(fresh.rare)
        XCTAssertEqual(reset, fresh)
        XCTAssertEqual(reset.hashValue, fresh.hashValue)
        XCTAssertTrue(reset.sameStyle(fresh))
    }
}
