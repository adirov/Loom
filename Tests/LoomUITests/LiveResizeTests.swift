import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

extension TextBox {
    var drawnGlyphs: [[CGGlyph]] {
        lines.map { line in
            (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).flatMap { run -> [CGGlyph] in
                var glyphs = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
                CTRunGetGlyphs(run, CFRange(location: 0, length: 0), &glyphs)
                return glyphs
            }
        }
    }

    var drawnPositions: [[CGPoint]] {
        lines.map { line in
            (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).flatMap { run -> [CGPoint] in
                var points = [CGPoint](repeating: .zero, count: CTRunGetGlyphCount(run))
                CTRunGetPositions(run, CFRange(location: 0, length: 0), &points)
                return points
            }
        }
    }

    var keptLengths: [Int] {
        lines.dropLast(truncated ? 1 : 0).map { CTLineGetStringRange($0).length }
    }
}

final class LiveResizeTests: LoomUITestCase {
    @MainActor func testLiveResizeKeepsCenteredHostedCardAndPlaceholderInStep() throws {
        let bounds = CGRect(x: 0, y: 0, width: 720, height: 600)
        let card = LoomView(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"))
        let view = LoomView(document: try LoomCompiler.compile("""
        ZStack {
            Rect().frame(width: 180, height: 40).fill(.accent).animation(duration: 0.2).id("placeholder")
            Media("card").frame(width: 320, height: 320).transition("slideRightFade@50/0.3/spring|fade/0.15/easeOut").id("card")
        }.fillWidth().fillHeight()
        """), frame: bounds, media: { _, _ in LoomDocumentModalView.HostedControl(view: card) })
        let window = makeWindow(view, frame: bounds, style: [.titled, .resizable])
        defer { window.close() }
        view.updateNow()
        let placeholder = try XCTUnwrap(view.element(id: "placeholder")?.renderObject as? CALayer)
        view.viewWillStartLiveResize()
        defer { view.viewDidEndLiveResize() }
        for size in [CGSize(width: 840, height: 682), CGSize(width: 648, height: 510)] {
            view.setFrameSize(size)
            XCTAssertEqual(card.frame.midX, size.width / 2)
            XCTAssertEqual(card.frame.midY, size.height / 2)
            XCTAssertEqual(placeholder.frame.midX, size.width / 2)
            XCTAssertEqual(placeholder.frame.midY, size.height / 2)
            XCTAssertEqual(card.layer?.animationKeys() ?? [], [])
            XCTAssertNil(placeholder.animation(forKey: "position"))
        }
    }

    func testTextBoxServesWideningMatchesDirectShaping() {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let samples = [
            "Short title",
            "12:34",
            "A message that is long enough to wrap onto a second line in a narrow column of a chat list",
            "Line one\nline two is a bit longer\n\nfour",
            "Supercalifragilisticexpialidocious is a long word that cannot break anywhere at all",
            "Hi Supercalifragilisticexpialidocious",
            "self-contained hyphen-words and a/b/c paths in a sentence that wraps across lines",
            "Emoji 👩‍👩‍👧‍👦 and ‘quotes’ — with a dash, and نص عربي mixed in",
            "日本語の文章が折り返されるときのテスト文字列です",
            "**Bold** text with a [link](https://example.com) inside a sentence that wraps",
            "Single line with trailing spaces   ",
        ]
        var widenedHits = 0
        var singleLineHits = 0
        for text in samples {
            for limit in [0, 1, 2] {
                for align in [Align.start, .center, .end] {
                    for markdown in ["", "bold"] {
                        let key = TextKey(
                            text: text,
                            font: FontSpec(),
                            lineLimit: limit,
                            align: align,
                            strike: false,
                            underline: false,
                            markdown: markdown,
                            ink: nil
                        )
                        for baseW in stride(from: CGFloat(60), through: 360, by: 37) {
                            guard let box = system.layout(key, width: baseW, generation: nil) else {
                                return XCTFail("missing box for \(text)")
                            }
                            for w in stride(from: baseW + 1, through: baseW + 80, by: 1) where box.serves(w) {
                                let direct = system.layout(key, width: w, generation: nil)!
                                XCTAssertEqual(
                                    direct.lines.map { CTLineGetStringRange($0).location },
                                    box.lines.map { CTLineGetStringRange($0).location },
                                    "loc mismatch for '\(text)' limit=\(limit) align=\(align) base=\(baseW) w=\(w)"
                                )
                                XCTAssertEqual(
                                    direct.lines.map { CTLineGetStringRange($0).length },
                                    box.lines.map { CTLineGetStringRange($0).length },
                                    "len mismatch for '\(text)' limit=\(limit) align=\(align) base=\(baseW) w=\(w)"
                                )
                                XCTAssertEqual(direct.origins, box.origins, "origins mismatch for '\(text)' base=\(baseW) w=\(w)")
                                XCTAssertEqual(direct.size, box.size, "size mismatch for '\(text)' base=\(baseW) w=\(w)")
                                widenedHits += 1
                                if box.lines.count <= 1 { singleLineHits += 1 }
                            }
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(widenedHits, 5000)
        XCTAssertGreaterThan(singleLineHits, 2000)
    }

    func testTruncatedTextBoxServesItsUsedWidthLikeDirectShaping() {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let samples = [
            "A message that is long enough to wrap onto a second line in a narrow column of a chat list and then keeps going for a while",
            "The quarterly report shows steady growth across regions while analysts expect new markets to open next year with stronger demand",
            "Supercalifragilisticexpialidocious is a long word that cannot break anywhere at all, followed by more words to truncate",
            "self-contained hyphen-words and a/b/c paths in a sentence that wraps across lines and gets cut off at the end of the box",
            "Emoji 👩‍👩‍👧‍👦 and ‘quotes’ — with a dash, and نص عربي mixed in, plus enough trailing words to need three full lines here",
            "日本語の文章が折り返されるときのテスト文字列です。さらに長くするために文章を続けて、三行目で切れるようにします。",
            "**Bold** text with a [link](https://example.com) inside a sentence that wraps and wraps and wraps until it is truncated",
            "Line one\nline two is a bit longer than the first one\n\nfour and five and six",
        ]
        var narrowedHits = 0
        for text in samples {
            for limit in [2, 3] {
                for align in [Align.start, .center, .end] {
                    for markdown in ["", "bold"] {
                        let key = TextKey(text: text, font: FontSpec(), lineLimit: limit, align: align, strike: false, underline: false, markdown: markdown, ink: nil)
                        for baseW in stride(from: CGFloat(60), through: 360, by: 13) {
                            guard let box = system.layout(key, width: baseW, generation: nil) else {
                                return XCTFail("missing box for \(text)")
                            }
                            guard box.truncated, box.lines.count > 1 else { continue }
                            for w in stride(from: box.size.width, to: baseW, by: 1) {
                                XCTAssertTrue(box.serves(w), "'\(text)' limit=\(limit) base=\(baseW) w=\(w)")
                                let direct = system.layout(key, width: w, generation: nil)!
                                let label = "'\(text)' limit=\(limit) align=\(align) base=\(baseW) w=\(w)"
                                XCTAssertEqual(direct.lines.map { CTLineGetStringRange($0).location }, box.lines.map { CTLineGetStringRange($0).location }, label)
                                XCTAssertEqual(direct.keptLengths, box.keptLengths, label)
                                XCTAssertEqual(direct.drawnGlyphs, box.drawnGlyphs, label)
                                XCTAssertEqual(direct.drawnPositions, box.drawnPositions, label)
                                XCTAssertEqual(direct.origins, box.origins, label)
                                XCTAssertEqual(direct.size, box.size, label)
                                XCTAssertTrue(direct.truncated, label)
                                narrowedHits += 1
                            }
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(narrowedHits, 300)
    }

    func testLiveResizeReflowsPlainPreviewsExactlyLikeColdLayout() throws {
        let live = TextSystem(theme: .light)
        let cold = TextSystem(theme: .light)
        live.sharedBoxes = nil
        cold.sharedBoxes = nil
        let samples = [
            "Meeting at 10:15, with a long preview and a tab\there",
            "رسالة جديدة 👩🏽‍💻 and 日本語の文章が折り返される",
            "Café with friends and colleagues",
            "Cafe\u{301} with friends and colleagues",
            "First line\nSecond line followed by a very long word"
        ]
        live.setLiveResizing(true)
        for width: CGFloat in [210, 85.5, 39, 130, 265, 1, 100] {
            for text in samples {
                for limit in [0, 1, 2] {
                    let key = TextKey(text: text, font: FontSpec(size: 14), lineLimit: limit, align: .center, strike: false, underline: false)
                    let box = try XCTUnwrap(live.layout(key, width: width, generation: nil))
                    let expected = try XCTUnwrap(cold.layout(key, width: width, generation: nil))
                    XCTAssertEqual(box.string.length, text.utf16.count)
                    XCTAssertEqual(box.size, expected.size)
                    XCTAssertEqual(box.origins, expected.origins)
                    XCTAssertEqual(box.truncated, expected.truncated)
                    XCTAssertEqual(box.drawnGlyphs, expected.drawnGlyphs)
                    XCTAssertEqual(box.drawnPositions, expected.drawnPositions)
                    XCTAssertEqual(box.lines.map { CTLineGetStringRange($0).length }, expected.lines.map { CTLineGetStringRange($0).length })
                }
            }
        }
        live.setLiveResizing(false)
    }

    func testTypesetterKeptBetweenWidthsMatchesColdShaping() throws {
        let kept = TextSystem(theme: .light)
        kept.sharedBoxes = nil
        let prose = "A **bold** start, a [link](https://example.com) and enough words to wrap over several lines of the bubble"
        let keys = [
            TextKey(text: prose, font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false, markdown: "rich"),
            TextKey(text: prose, font: FontSpec(size: 14), lineLimit: 2, align: .center, strike: true, underline: true),
            TextKey(text: "رسالة طويلة 👩🏽‍💻 日本語の文章が折り返される and a tail that keeps going", font: FontSpec(size: 17), lineLimit: 0, align: .start, strike: false, underline: false),
            TextKey(text: String(repeating: "Cafe\u{301} and more. ", count: 30), font: FontSpec(size: 13), lineLimit: 3, align: .start, strike: false, underline: false, truncation: 1)
        ]
        for theme: LoomTheme in [.light, .dark, .light] {
            kept.theme = theme
            for width: CGFloat in [320, 140, 260, 90, 400, 139] {
                for key in keys {
                    let cold = TextSystem(theme: theme)
                    cold.sharedBoxes = nil
                    let box = try XCTUnwrap(kept.layout(key, width: width, generation: nil))
                    let expected = try XCTUnwrap(cold.layout(key, width: width, generation: nil))
                    XCTAssertEqual(box.size, expected.size)
                    XCTAssertEqual(box.origins, expected.origins)
                    XCTAssertEqual(box.truncated, expected.truncated)
                    XCTAssertEqual(box.drawnGlyphs, expected.drawnGlyphs)
                    XCTAssertEqual(box.drawnPositions, expected.drawnPositions)
                    XCTAssertEqual(box.lines.map { CTLineGetStringRange($0).length }, expected.lines.map { CTLineGetStringRange($0).length })
                }
            }
        }
    }

    private func liveSystem() -> TextSystem {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        system.setLiveResizing(true)
        return system
    }

    private func paragraph(_ start: String) -> TextKey {
        TextKey(text: start + " starts a paragraph with enough plain words to wrap over several lines at every width of this test", font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false)
    }

    func testLiveResizeKeepsEveryWidthOfAFrame() throws {
        let system = liveSystem()
        let key = paragraph("One")
        let widths: [CGFloat] = [260, 210, 150, 90]
        for width in widths { _ = system.box(for: key, width: width) }
        XCTAssertEqual(system.cachedWidths(key), widths)
        let layouts = system.layouts
        for width in widths {
            let box = try XCTUnwrap(system.box(for: key, width: width))
            let expected = try XCTUnwrap(TextSystem(theme: .light).layout(key, width: width, generation: nil))
            XCTAssertEqual(box.size, expected.size)
            XCTAssertEqual(box.origins, expected.origins)
            XCTAssertEqual(box.drawnGlyphs, expected.drawnGlyphs)
            XCTAssertEqual(box.drawnPositions, expected.drawnPositions)
        }
        XCTAssertEqual(system.layouts, layouts)
    }

    func testLiveResizeDropsTheWidthUsedLongestAgo() {
        let system = liveSystem()
        let key = paragraph("One")
        for width: CGFloat in [260, 210, 150, 90, 260, 240] { _ = system.box(for: key, width: width) }
        XCTAssertEqual(system.cachedWidths(key), [150, 90, 260, 240])
        for width in stride(from: CGFloat(239), to: 100, by: -1) { _ = system.box(for: key, width: width) }
        XCTAssertEqual(system.cachedWidths(key).count, 4)
    }

    func testWidthsOfALiveResizeStayInsideTheCacheLimit() {
        let system = liveSystem()
        system.cacheLimit = 6
        let keys = ["One", "Two", "Three"].map(paragraph)
        for key in keys {
            for width: CGFloat in [260, 210, 150, 90] { _ = system.box(for: key, width: width) }
        }
        XCTAssertEqual(keys.map { system.cachedWidths($0).count }, [0, 0, 4])
    }

    func testTextKeepsTwoWidthsAfterALiveResize() {
        let system = liveSystem()
        let key = paragraph("One")
        for width: CGFloat in [260, 210, 150, 90] { _ = system.box(for: key, width: width) }
        system.setLiveResizing(false)
        _ = system.box(for: key, width: 240)
        XCTAssertEqual(system.cachedWidths(key), [90, 240])
    }

    func testEndOfALiveResizeForgetsItsWidths() throws {
        let key = paragraph("One")
        let view = try loomView("Text(\"\(key.text)\").id(\"text\").font(size: 14).fillWidth()", width: 320, height: 200)
        view.textSystem.sharedBoxes = nil
        view.updateNow()
        let text = try XCTUnwrap(view.element(id: "text"))
        let drawn = TextSystem.key(text: text.style.text, like: text)
        view.viewWillStartLiveResize()
        for width in stride(from: CGFloat(300), to: 200, by: -10) {
            view.setFrameSize(NSSize(width: width, height: 200))
            view.updateNow()
        }
        XCTAssertGreaterThan(view.textSystem.cachedWidths(drawn).filter { $0 < .greatestFiniteMagnitude }.count, 2)
        view.viewDidEndLiveResize()
        view.waitForTextWarming()
        XCTAssertLessThanOrEqual(view.textSystem.cachedWidths(drawn).filter { $0 < .greatestFiniteMagnitude }.count, 2)
    }

    private func shapingKeys() -> [TextKey] {
        let texts = [
            "", "Short", "  Spaces around  ", "Enough plain words to wrap over several lines of the bubble  ",
            "A **bold** start, a [link](https://example.com) and words that wrap",
            "رسالة طويلة 👩🏽‍💻 日本語の文章が折り返される and a tail", "First line\nSecond line that is longer than the first",
            String(repeating: "Long paragraph with many words. ", count: 40)
        ]
        return texts.flatMap { text in
            [(0, 0), (1, 0), (1, 1), (2, 0)].map { (limit: Int, truncation: UInt8) in
                TextKey(text: text, font: FontSpec(size: 14), lineLimit: limit, align: .start, strike: false, underline: false, markdown: text.contains("**") ? "rich" : "", truncation: truncation)
            }
        }
    }

    func testNaturalLineFromTypesetterMatchesDirectLine() throws {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let font = system.cachedFont(FontSpec(size: 14))
        for key in shapingKeys() where key.markdown.isEmpty && !key.text.contains("\n") && !key.text.isEmpty {
            let box = try XCTUnwrap(system.layout(key, width: .greatestFiniteMagnitude, generation: nil))
            let direct = LoomCoreTextBackend.Label(key.text, font: font).line
            XCTAssertEqual(box.size.width, ceil(LoomTypesetter.lineWidth(direct)))
            let runs = CTLineGetGlyphRuns(direct) as! [CTRun]
            XCTAssertEqual((CTLineGetGlyphRuns(box.lines[0]) as! [CTRun]).map(CTRunGetGlyphCount), runs.map(CTRunGetGlyphCount))
        }
    }

    func testPreparedWidthsMatchColdShaping() throws {
        let widths: [CGFloat] = [180, 70]
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        system.prepare(shapingKeys().map { ($0, widths) })
        for key in shapingKeys() {
            for width in widths + [.greatestFiniteMagnitude] {
                let cold = TextSystem(theme: .light)
                cold.sharedBoxes = nil
                let expected = try XCTUnwrap(cold.layout(key, width: width, generation: nil))
                let box = try XCTUnwrap(system.cachedBox(key, width: width))
                XCTAssertEqual(box.size, expected.size)
                XCTAssertEqual(box.origins, expected.origins)
                XCTAssertEqual(box.truncated, expected.truncated)
                XCTAssertEqual(box.drawnGlyphs, expected.drawnGlyphs)
                XCTAssertEqual(box.drawnPositions, expected.drawnPositions)
            }
        }
    }

    func testPrepareSkipsWidthsTheNaturalLineServes() {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let key = TextKey(text: "Short", font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false)
        system.prepare([(key, [180, 70])])
        XCTAssertEqual(system.layouts, 1)
    }

    func testLiveResizeKeepsBoxesAndStopsWarmStorm() throws {
        let source = """
        state count = 200
        ScrollView {
            List(spacing: 0) {
                for i in range(count) {
                    HStack(spacing: 8) {
                        Text("Title \\(i)").font(size: 14, weight: "medium").lineLimit(1)
                        Spacer()
                        Text("12:\\(i % 60)").font(size: 12).color(.secondary).lineLimit(1)
                    }.padding(h: 12, v: 10).frame(height: 44).fillWidth()
                }
            }
        }
        """
        let view = try loomView(source, width: 320, height: 400, encoded: true)
        view.textSystem.sharedBoxes = nil
        keepWindow(view, style: [.titled, .resizable])
        view.updateNow()
        view.waitForTextWarming()

        let layouts0 = view.textSystem.layouts
        let warmed0 = view.textSystem.warmed

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(321), through: 380, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 400))
        }
        for w in stride(from: CGFloat(379), through: 320, by: -1) {
            view.setFrameSize(NSSize(width: w, height: 400))
        }
        view.viewDidEndLiveResize()
        view.waitForTextWarming()

        XCTAssertEqual(view.textSystem.warmed, warmed0)
        XCTAssertEqual(view.textSystem.layouts, layouts0)
    }

    func testLiveTextIsReadyBeforeTheTransactionCommits() throws {
        let source = """
        state caption = "Before"
        Text(caption).id("label").font(size: 14).fillWidth()
        """
        let doc = try LoomCompiler.compile(source)
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 320, height: 64), rendersInitially: false)
        CATransaction.begin()
        defer { CATransaction.commit() }
        view.updateNow()
        let label = try XCTUnwrap(view.element(id: "label")?.renderObject as? TextLayer)
        let live = try XCTUnwrap(label.sublayers?.first { $0 is LiveTextLayer } as? LiveTextLayer)
        XCTAssertFalse(live.needsDisplay())
        XCTAssertNotNil(live.contents)
        let version = live.version
        set(view, "caption", .string("After"))
        XCTAssertEqual(live.version, version + 1)
        XCTAssertEqual(live.box?.key.text, "After")
        XCTAssertFalse(live.needsDisplay())
        XCTAssertNotNil(live.contents)
        view.updateNow()
        XCTAssertEqual(live.version, version + 1)
        XCTAssertFalse(live.needsDisplay())
    }

    func testBatchedLiveTextMatchesTheDirectDrawBeforeTheTransactionCommits() throws {
        let source = """
        state prefix = "Row"
        VStack(spacing: 4) {
            for i in range(12) { Text(prefix + " \\(i) with a longer caption").id("row\\(i)").font(size: 13).fillWidth() }
        }.fillWidth()
        """
        let doc = try LoomCompiler.compile(source)
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 320, height: 400), rendersInitially: false)
        CATransaction.begin()
        defer { CATransaction.commit() }
        view.updateNow()
        func liveLayers() throws -> [LiveTextLayer] {
            try (0..<12).map { i in
                let label = try XCTUnwrap(view.element(id: "row\(i)")?.renderObject as? TextLayer)
                return try XCTUnwrap(label.sublayers?.first { $0 is LiveTextLayer } as? LiveTextLayer)
            }
        }
        func assertDrawn(_ layers: [LiveTextLayer], _ expected: String) throws {
            for (i, live) in layers.enumerated() {
                XCTAssertFalse(live.needsDisplay())
                XCTAssertEqual(live.box?.key.text, "\(expected) \(i) with a longer caption")
                let drawn = try XCTUnwrap(live.contents.map { $0 as! CGImage })
                let box = try XCTUnwrap(live.box)
                let direct = try XCTUnwrap(LiveTextLayer.Raster(box: box, color: live.color, offset: live.offset, scale: live.contentsScale, width: drawn.width, height: drawn.height, space: try XCTUnwrap(drawn.colorSpace)).draw())
                XCTAssertEqual(drawn.dataProvider?.data as Data?, direct.dataProvider?.data as Data?)
            }
        }
        let layers = try liveLayers()
        try assertDrawn(layers, "Row")
        let versions = layers.map(\.version)
        set(view, "prefix", .string("Line"))
        XCTAssertEqual(try liveLayers().map(\.version), versions.map { $0 + 1 })
        try assertDrawn(try liveLayers(), "Line")
    }

    func testSmallLabelsShareACanvasAndMatchAFreshOne() throws {
        let doc = try LoomCompiler.compile("""
        VStack(spacing: 4) {
            for word in ["9", "12:41", "gjpqy", "Wide", "сб"] { Text(word).id(word).font(size: 11).fillWidth() }
        }.fillWidth()
        """)
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 320, height: 160), rendersInitially: false)
        view.updateNow()
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        for word in ["9", "12:41", "gjpqy", "Wide", "сб"] {
            let label = try XCTUnwrap(view.element(id: word)?.renderObject as? TextLayer)
            let live = try XCTUnwrap(label.sublayers?.first { $0 is LiveTextLayer } as? LiveTextLayer)
            let box = try XCTUnwrap(live.box)
            for (width, height) in [(41, 28), (64, 32), (47, 30)] {
                XCTAssertLessThan(LoomBitmap.rowBytes(width) * height, 16 << 10)
                let raster = LiveTextLayer.Raster(box: box, color: live.color, offset: CGPoint(x: 1, y: 2), scale: 2, width: width, height: height, space: space)
                let shared = try XCTUnwrap(raster.draw())
                let fresh = try XCTUnwrap(LoomRasterSpace.context(width: width, height: height, space: space))
                fresh.translateBy(x: 0, y: CGFloat(height))
                fresh.scaleBy(x: 2, y: -2)
                fresh.translateBy(x: 1, y: 2)
                box.draw(in: fresh, color: live.color, height: box.size.height, backingScale: 2, isolated: true, onEmptyCanvas: true)
                XCTAssertEqual([shared.width, shared.height], [width, height])
                XCTAssertEqual(try pixels(shared), try pixels(XCTUnwrap(fresh.makeImage())), word)
            }
        }
    }

    private func pixels(_ image: CGImage) throws -> [UInt8] {
        let data = try XCTUnwrap(image.dataProvider?.data) as Data
        return (0..<image.height).flatMap { data[($0 * image.bytesPerRow)..<($0 * image.bytesPerRow + image.width * 4)] }
    }

    func testLiveTextLayerDoesNotRedrawWhenOnlyContainerWidthChanges() throws {
        let source = """
        VStack(spacing: 8) {
            Text("Leading label").id("lead").padding(h: 12, v: 4).fillWidth()
            Text("Centered label").id("mid").textAlign(.center).padding(h: 12, v: 4).fillWidth()
            Text("Trailing label").id("trail").textAlign(.trailing).padding(h: 12, v: 4).fillWidth()
        }.padding(12).fillWidth()
        """
        let view = try loomView(source, width: 320, height: 200, encoded: true)
        let window = makeWindow(frame: view.frame, style: [.titled, .resizable])
        window.colorSpace = .sRGB
        window.contentView = view
        windows.append(window)
        view.updateNow()

        func liveLayer(_ id: String) throws -> LiveTextLayer {
            let textLayer = try XCTUnwrap(view.element(id: id)?.renderObject as? TextLayer)
            return try XCTUnwrap(textLayer.sublayers?.first { $0 is LiveTextLayer } as? LiveTextLayer)
        }

        let lead = try liveLayer("lead")
        let mid = try liveLayer("mid")
        let trail = try liveLayer("trail")
        XCTAssertFalse(lead.needsDisplayOnBoundsChange)
        let leadV0 = lead.version
        let midV0 = mid.version
        let trailV0 = trail.version
        let leadX0 = lead.frame.minX
        let midX0 = mid.frame.minX
        let trailX0 = trail.frame.minX

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(321), through: 420, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 200))
        }
        XCTAssertEqual(lead.version, leadV0)
        XCTAssertEqual(mid.version, midV0)
        XCTAssertEqual(trail.version, trailV0)
        XCTAssertEqual(lead.frame.minX, leadX0, accuracy: 0.5)
        XCTAssertEqual(mid.frame.minX - midX0, 50, accuracy: 1.0)
        XCTAssertEqual(trail.frame.minX - trailX0, 100, accuracy: 0.5)

        for w in stride(from: CGFloat(419), through: 320, by: -1) {
            view.setFrameSize(NSSize(width: w, height: 200))
        }
        view.viewDidEndLiveResize()

        XCTAssertEqual(lead.version, leadV0)
        XCTAssertEqual(mid.version, midV0)
        XCTAssertEqual(trail.version, trailV0)
        XCTAssertEqual(trail.frame.minX, trailX0, accuracy: 0.5)
    }

    func testQueuedTextCannotRepaintACollapsedLayer() throws {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let key = TextKey(text: "Queued before collapse", font: FontSpec(size: 14), lineLimit: 1, align: .start, strike: false, underline: false)
        let box = try XCTUnwrap(system.layout(key, width: 172, generation: nil))
        let layer = TextLayer()
        layer.box = box
        layer.bounds = CGRect(x: 0, y: 0, width: 172, height: 30)
        let rasterizer = TextRasterizer.shared
        let async = rasterizer.asyncEnabled
        let stores = TextLayer.drawsIntoStores
        defer {
            TextLayer.drawsIntoStores = stores
            rasterizer.asyncEnabled = async
        }
        TextLayer.drawsIntoStores = false
        rasterizer.asyncEnabled = false
        rasterizer.beginSync()
        layer.refresh()
        XCTAssertNotNil(layer.renderedKey)
        XCTAssertNil(layer.image)
        layer.bounds.size.width = 0
        layer.refresh()
        rasterizer.endSync()
        XCTAssertNil(layer.image)
        XCTAssertNil(layer.displayedBox)
        layer.bounds.size.width = 172
        layer.refresh()
        XCTAssertNotNil(layer.image)
        XCTAssertTrue(layer.displayedBox === box)
    }

    func testCompactRasterMatchesFullDrawPixelForPixelAndSkipsResizeReraster() throws {
        func pixels(_ image: CGImage) -> (w: Int, h: Int, px: [UInt32]) {
            let w = image.width, h = image.height
            var px = [UInt32](repeating: 0, count: w * h)
            px.withUnsafeMutableBytes { b in
                let ctx = CGContext(data: b.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
                ctx.setBlendMode(.copy)
                ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            }
            return (w, h, px)
        }

        let source = """
        VStack(spacing: 6, alignment: .leading) {
            Text("Default label").id("t0").padding(h: 16, v: 4).fillWidth()
            Text("Popcorn jumpy Quiz").id("t1").font(size: 17).fillWidth()
            Text("Ångström Ç ẞ Ệ ỹ ǅ ff").id("t2").font(size: 13, weight: "bold").padding(h: 12, v: 4).fillWidth()
            Text("العربية لغة").id("t3").textAlign(.trailing).padding(h: 12, v: 4).fillWidth()
            Text("Trailing plain").id("t4").textAlign(.trailing).fillWidth()
            Text("Smooth menu title").id("t5").font(size: 13).smoothFonts().padding(h: 8, v: 4).fillWidth()
            Text("Tap **bold** and [link](https://example.com) here").id("t6").markdown().padding(h: 20, v: 6).fillWidth()
            Text("Underlined gy").id("t7").underline().padding(h: 10, v: 4).fillWidth()
            Text("Struck through").id("t8").strikethrough().padding(h: 10, v: 4).fillWidth()
            Text("Italic lean ff fl").id("t9").font(size: 22).markdown().italic().padding(h: 8, v: 4).fillWidth()
        }.padding(10).fillWidth()
        """
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 420, height: 600))
        let window = makeWindow(frame: view.frame, style: [.titled, .resizable])
        window.colorSpace = .sRGB
        window.contentView = view
        windows.append(window)
        view.updateNow()

        let color = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
        let o = TextLayer.outset
        var compactCount = 0
        view.runtime.root.forEachDescendant { e in
            guard e.kind == .text, let box = e.textLayout as? TextBox else { return }
            let size = e.frame.size
            for scale in [CGFloat(1), 2] {
                let plan = TextRasterizer.plan(box, color: color, size: size, scale: scale, inset: e.style.padding, align: e.style.textAlign, space: LoomRasterSpace.sRGB)
                guard plan.mode != 0 else { continue }
                compactCount += 1
                guard let fullImg = TextRasterizer.draw(box, color: color, size: size, scale: scale, inset: e.style.padding, align: e.style.textAlign, space: LoomRasterSpace.sRGB),
                      let compImg = TextRasterizer.raster(plan, box: box, color: color, scale: scale) else {
                    XCTFail("missing image for \(e.style.id)")
                    continue
                }
                let full = pixels(fullImg)
                let comp = pixels(compImg)
                let ox = Int(o.width * scale)
                let cx: Int
                if plan.mode == 1 {
                    cx = ox
                } else {
                    cx = full.w - ox - comp.w
                }
                XCTAssertEqual((full.h - comp.h) % 2, 0, "\(e.style.id) @\(scale)x")
                let cy = (full.h - comp.h) / 2
                var outside = 0, mismatched = 0
                for y in 0 ..< full.h {
                    for x in 0 ..< full.w {
                        let v = full.px[y * full.w + x]
                        let inside = x >= cx && x < cx + comp.w && y >= cy && y < cy + comp.h
                        if inside {
                            if comp.px[(y - cy) * comp.w + (x - cx)] != v { mismatched += 1 }
                        } else if v != 0 {
                            outside += 1
                        }
                    }
                }
                XCTAssertEqual(outside, 0, "\(e.style.id) @\(scale)x: ink outside compact bitmap")
                XCTAssertEqual(mismatched, 0, "\(e.style.id) @\(scale)x: compact bitmap pixels differ")
            }
        }
        XCTAssertGreaterThanOrEqual(compactCount, 14)

        hold(TextLayer.drawsIntoStores, false) { TextLayer.drawsIntoStores = $0 }
        let view2 = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 420, height: 600))
        let window2 = makeWindow(frame: view2.frame, style: [.titled, .resizable])
        window2.colorSpace = .sRGB
        window2.contentView = view2
        windows.append(window2)
        view2.updateNow()

        let rendered0 = TextRasterizer.shared.rendered
        view2.viewWillStartLiveResize()
        for w in stride(from: CGFloat(421), through: 460, by: 1) {
            view2.setFrameSize(NSSize(width: w, height: 600))
        }
        for w in stride(from: CGFloat(459), through: 420, by: -1) {
            view2.setFrameSize(NSSize(width: w, height: 600))
        }
        view2.viewDidEndLiveResize()

        XCTAssertEqual(TextRasterizer.shared.rendered, rendered0)
    }

    func testVisibleOnlyLiveResizeSkipsOffscreenRowsAndPreservesAnchorOnEnd() throws {
        let source = """
        state head = []
        state pinned = []
        state rest = []
        ScrollView {
            List(spacing: 0) {
                for row in head key row.id {
                    Text(row.body).padding(h: 12, v: 8).fillWidth()
                }
                if count(pinned) > 0 {
                    VStack(spacing: 0) {
                        for row in pinned key row.id {
                            Text(row.body).padding(h: 12, v: 8).fillWidth()
                        }
                    }.fillWidth()
                }
                for row in rest key row.id {
                    VStack(spacing: 2, alignment: .leading) {
                        Text(row.title).font(size: 14, weight: "medium").lineLimit(1)
                        Text(row.body).font(size: 13).fillWidth()
                    }.padding(h: 12, v: 8).fillWidth()
                }
            }
        }.fillWidth().fillHeight()
        """
        func makeRow(_ i: Int) -> Value {
            let body = i % 2 == 0
                ? "Short message \(i)"
                : "Message \(i) with enough words to wrap across multiple lines when the window narrows and unwrap when it widens again"
            return .record(["id": .string("r\(i)"), "title": .string("Row \(i)"), "body": .string(body)])
        }
        let state: [String: Value] = [
            "head": .list([makeRow(0)]),
            "pinned": .list((1 ..< 5).map(makeRow)),
            "rest": .list((5 ..< 405).map(makeRow)),
        ]
        let view = try loomView(source, width: 300, height: 480, state: state, encoded: true)
        view.lazyKeep = 8
        view.lazyGridKeep = 8
        keepWindow(view, style: [.titled, .resizable])
        view.updateNow()

        let scroll = try XCTUnwrap(view.firstScroll())
        for _ in 0 ..< 25 {
            view.scroll(scroll, by: 240)
        }
        for _ in 0 ..< 15 {
            view.waitForTextWarming()
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
        }
        let restFE = try XCTUnwrap(view.runtime.lazyForEaches.max { $0.rowCount < $1.rowCount })
        let realizedBefore = restFE.children.count
        XCTAssertGreaterThan(realizedBefore, 60)

        let anchorPin = try XCTUnwrap(view.capturePins(limit: 1).first?.rows.first)
        let anchorIndex = try XCTUnwrap(anchorPin.row.locals.last?.asInt)
        let anchorScreenY0 = anchorPin.y - scroll.scrollOffset.y

        let measures0 = view.layoutEngine.measureCount
        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(301), through: 360, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 480))
        }
        let measuresDuring = Double(view.layoutEngine.measureCount - measures0) / 60.0
        XCTAssertLessThan(measuresDuring, Double(realizedBefore) * 2.0, "off-screen kept rows should be deferred during live resize")
        XCTAssertTrue(view.layoutEngine.hasDeferredResize)

        let midY = try XCTUnwrap(restFE.verticalListPlace).top + restFE.rowOffsets[anchorIndex] - scroll.scrollOffset.y
        XCTAssertEqual(midY, anchorScreenY0, accuracy: 0.5)

        view.viewDidEndLiveResize()
        XCTAssertFalse(view.layoutEngine.hasDeferredResize)
        let endY = try XCTUnwrap(restFE.verticalListPlace).top + restFE.rowOffsets[anchorIndex] - scroll.scrollOffset.y
        XCTAssertEqual(endY, anchorScreenY0, accuracy: 0.5, "E-138 anchor must hold when deferred rows settle on live-resize end")

        #if !LOOM_NO_SWIFT_ENGINE
        let settledOffsets = restFE.rowOffsets
        let settledFrames = restFE.children.compactMap { row -> (Int, CGRect)? in
            guard let i = row.locals.last?.asInt, let first = row.layoutChildren.first else { return nil }
            return (i, first.frame)
        }
        restFE.offsetsValid = false
        restFE.invalidateLayout()
        view.layoutEngine.layout(view.runtime.root, in: view.bounds.size)
        XCTAssertEqual(restFE.rowOffsets, settledOffsets)
        for (i, frame) in settledFrames {
            let row = try XCTUnwrap(restFE.lazyRows?[i])
            XCTAssertEqual(row.layoutChildren.first?.frame, frame)
        }
        #endif
    }

    func testLazyGridLiveResizeSkipsFillGridAndOffscreenCellsAndMatchesColdOnEnd() throws {
        let source = """
        state items = []
        ScrollView {
            LazyGrid(columns: 3, spacing: 8, rowSpacing: 8, cellHeight: 110) {
                for item in items key item.id {
                    VStack(spacing: 4, alignment: .leading) {
                        Rect().fill(.accent).frame(height: 76).fillWidth()
                        Text(item.title).font(size: 12).lineLimit(1).fillWidth()
                    }.padding(4)
                }
            }.padding(12)
        }.fillWidth().fillHeight()
        """
        let state: [String: Value] = [
            "items": .list((0 ..< 500).map { .record(["id": .int($0), "title": .string("Item \($0)")]) })
        ]
        let view = try loomView(source, width: 360, height: 600, state: state, encoded: true)
        view.lazyKeep = 8
        view.lazyGridKeep = 8
        keepWindow(view, style: [.titled, .resizable])
        view.updateNow()

        let scroll = try XCTUnwrap(view.firstScroll())
        for _ in 0 ..< 15 {
            view.scroll(scroll, by: 400)
        }
        for _ in 0 ..< 15 {
            view.waitForTextWarming()
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
        }
        let gridFE = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let realized = gridFE.children.count
        XCTAssertGreaterThan(realized, 120)

        #if !LOOM_NO_SWIFT_ENGINE
        let walks0 = view.layoutEngine.listWalks
        #endif
        let measures0 = view.layoutEngine.measureCount
        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(361), through: 440, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 600))
        }
        #if !LOOM_NO_SWIFT_ENGINE
        XCTAssertEqual(view.layoutEngine.listWalks, walks0, "fixed cellHeight LazyGrid should not re-walk fillGrid on width resize")
        #endif
        let measuresPerStep = Double(view.layoutEngine.measureCount - measures0) / 80.0
        XCTAssertLessThan(measuresPerStep, Double(realized) * 1.5, "off-screen kept grid cells should be deferred during live resize")

        view.viewDidEndLiveResize()
        XCTAssertFalse(view.layoutEngine.hasDeferredResize)
        let expectedCellW = (440 - 24 - 16) / 3.0
        for row in gridFE.children {
            let cell = try XCTUnwrap(row.layoutChildren.first)
            XCTAssertEqual(cell.frame.width, expectedCellW, accuracy: 0.5)
        }
    }

    func testSplitViewCoalescesSlotRelayoutWhenFrameSizeChanges() {
        final class MockPane: LoomSplitPane {
            let view = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 400))
            var relayoutFlags: [Bool] = []
            var slot: (CGFloat, CGFloat) = (0, 0)
            var splitPaneSlot: LoomSplitSlot { LoomSplitSlot(view) }
            func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool) {
                slot = (leading, trailing)
                relayoutFlags.append(relayout)
            }
        }
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 550, height: 400))
        split.canChangeState = false
        let left = MockPane()
        let right = MockPane()
        split.add(pane: left, proportion: LoomSplitProportion(min: 300, max: 350))
        split.add(pane: right, proportion: LoomSplitProportion(min: 350, max: .greatestFiniteMagnitude))
        split.layoutSubtreeIfNeeded()
        right.relayoutFlags.removeAll()

        split.frame = NSRect(x: 0, y: 0, width: 580, height: 400)
        split.layoutSubtreeIfNeeded()
        XCTAssertEqual(right.relayoutFlags, [false])
        XCTAssertEqual(right.slot.0, 230, accuracy: 0.5)

        right.relayoutFlags.removeAll()
        split.layout()
        XCTAssertEqual(right.relayoutFlags, [true])
    }

    func testLiveResizeKeepsTrackingAreaAndDefersTooltipsUntilEnd() throws {
        let source = """
        HStack(spacing: 8) {
            Spacer()
            Text("Info").tooltip("Helpful tip").padding(8)
        }.fillWidth().fillHeight()
        """
        let view = try loomView(source, width: 300, height: 100, encoded: true)
        keepWindow(view, style: [.titled, .resizable])
        view.updateNow()
        view.updateTrackingAreas()

        let areasBefore = view.trackingAreas.filter { $0.owner === view }
        XCTAssertEqual(areasBefore.count, 1)
        let tipRectBefore = try XCTUnwrap(view.tooltipRects.first)

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(301), through: 360, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 100))
            view.updateTrackingAreas()
        }
        let areasAfter = view.trackingAreas.filter { $0.owner === view }
        XCTAssertEqual(areasAfter.count, 1)
        XCTAssertTrue(areasAfter[0] === areasBefore[0])
        XCTAssertEqual(view.tooltipRects.first, tipRectBefore)

        view.viewDidEndLiveResize()
        let tipRectAfter = try XCTUnwrap(view.tooltipRects.first)
        XCTAssertEqual(tipRectAfter.minX - tipRectBefore.minX, 60, accuracy: 0.5)
    }

    func testMovingToAnotherWindowDuringLiveResizeEndsIt() throws {
        let source = """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id {
                    Text(row.body).padding(h: 12, v: 8).fillWidth()
                }
            }
        }.fillWidth().fillHeight()
        """
        let rows: [Value] = (0 ..< 200).map { i in
            .record(["id": .string("r\(i)"), "body": .string("Message \(i) with enough words to wrap across lines when the window narrows")])
        }
        let view = try loomView(source, width: 300, height: 480, state: ["rows": .list(rows)], encoded: true)
        let window = keepWindow(view, style: [.titled, .resizable])
        view.updateNow()

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(301), through: 340, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 480))
        }
        XCTAssertTrue(view.layoutEngine.visibleResizeOnly)

        let other = keepWindow(frame: view.frame, style: [.titled, .resizable])
        window.contentView = NSView()
        other.contentView = view
        XCTAssertFalse(view.layoutEngine.visibleResizeOnly)
        XCTAssertFalse(view.layoutEngine.hasDeferredResize)

        view.setFrameSize(NSSize(width: 320, height: 480))
        XCTAssertFalse(view.layoutEngine.visibleResizeOnly)
        XCTAssertFalse(view.layoutEngine.hasDeferredResize)
    }

    func testLiveResizeSkipsRedundantNativeControlUpdates() throws {
        final class CountingControl: LoomNativeControl {
            let view = NSView()
            var updates = 0
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {
                updates += 1
            }
        }
        let source = """
        state title: string = "Hello"
        VStack(spacing: 8) {
            TextField(title).fillWidth().height(30)
            HStack {
                Spacer()
                Media("fixed").width(32).height(32)
            }.fillWidth()
            Media("flexible").fillWidth().height(40)
        }.fillWidth().padding(12)
        """
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        var fieldControl: CountingControl?
        var fixedMedia: CountingControl?
        var flexMedia: CountingControl?
        let ctx = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, _ in
            let c = CountingControl()
            fieldControl = c
            return c
        })
        let mediaFactory: LoomNativeControlFactory = { e, _ in
            let c = CountingControl()
            if e.style.image == "fixed" { fixedMedia = c } else { flexMedia = c }
            return c
        }
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 320, height: 200), native: ctx, media: mediaFactory)
        keepWindow(view, style: [.titled, .resizable])
        view.updateNow()

        let field = try XCTUnwrap(fieldControl)
        let fixed = try XCTUnwrap(fixedMedia)
        let flex = try XCTUnwrap(flexMedia)
        field.updates = 0
        fixed.updates = 0
        flex.updates = 0

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(321), through: 350, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 200))
        }
        XCTAssertEqual(field.updates, 0)
        XCTAssertEqual(fixed.updates, 0)
        XCTAssertEqual(flex.updates, 30)
        XCTAssertEqual(field.view.frame.width, 350 - 24, accuracy: 0.5)

        set(view, "title", .string("Updated"))
        XCTAssertEqual(field.updates, 1)
        view.viewDidEndLiveResize()
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testAnimatedChipAndItsHostedMediaStayTogetherThroughALiveResize() throws {
        let source = """
        state video = 180.0
        component Chip(c) {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Rect().fill("#2a5db0").frame(width: 64, height: 28)
                    HStack(spacing: 0, alignment: .center) {
                        ZStack(alignment: .center) {
                            Media("emoji:\\(c)").frame(width: 20, height: 20).id("emoji_\\(c)")
                        }.frame(width: 20, height: 20)
                        Text("75").font(size: 13).counter().lineLimit(1).margin(leading: 6)
                    }.pixelCenter().padding(leading: 9, trailing: 11).frame(width: 64, height: 28)
                }.frame(width: 64, height: 28).cornerRadius(14).clip()
            }.frame(width: 64, height: 28)
                .pressScale(0.96).pressOpacity(1).onTap { }
                .transition("springGrow@0.2/0.2|shrink@0.1/0.2").animation(0.2).id("chip_\\(c)")
        }
        ScrollView {
            List(spacing: 0) {
                for k in [1] key k {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#202020").frame(height: video).fillWidth()
                        Wrap(spacing: 6) {
                            for c in ["heart", "fire"] key c { Chip(c: c) }
                        }.frame(width: 200).margin(leading: 52, top: video + 8)
                    }.fillWidth().frame(height: video + 48)
                }
            }
        }.fillWidth().fillHeight()
        """
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 320, height: 480), media: { _, _ in EmptyControl(layerBacked: true, followsOpacity: true, followsMotion: true) }, rendersInitially: false)
        view.hostedViewsFollowScroll = true
        let window = makeWindow(frame: view.frame, style: [.titled, .resizable])
        view.adoptBacking(of: window)
        window.contentView = view
        windows.append(window)
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 120))
        let chip = try XCTUnwrap(view.element(id: "chip_heart")?.renderObject as? CALayer)
        let emoji = try XCTUnwrap(view.nativeView(for: try XCTUnwrap(view.element(id: "emoji_heart")))?.layer)
        func shownMidY(_ layer: CALayer) throws -> CGFloat {
            let root = try XCTUnwrap(view.layer)
            if let displayed = root.presentation() {
                let shown = try XCTUnwrap(layer.presentation())
                return shown.convert(shown.bounds, to: displayed).midY
            }
            var cursor: CALayer? = layer
            while let current = cursor, current !== root {
                XCTAssertNil(current.animation(forKey: "position"))
                XCTAssertNil(current.animation(forKey: "bounds"))
                cursor = current.superlayer
            }
            XCTAssertTrue(cursor === root)
            return layer.convert(layer.bounds, to: root).midY
        }
        let rest = try shownMidY(emoji) - shownMidY(chip)

        view.viewWillStartLiveResize()
        var drift: [CGFloat] = []
        for step in 1...36 {
            let width = 320 + CGFloat(step) * 8
            view.setFrameSize(NSSize(width: width, height: 480))
            view.runtime.set("video", .double(Double(width) * 0.5625))
            clock.advance()
            drift.append((try shownMidY(emoji) - shownMidY(chip) - rest).rounded())
        }
        view.viewDidEndLiveResize()
        XCTAssertEqual(drift.map(abs).max() ?? 0, 0, "emoji offset from its chip per frame: \(drift)")
        XCTAssertNil(chip.animation(forKey: "position"))

        set(view, "video", .double(120))
        XCTAssertNotNil(chip.animation(forKey: "position"), "outside a live resize the chip keeps its own animation")
    }
    #endif
}
