@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class TextQueriesTests: ScreenTestCase {
    private struct Grid: TextLines {
        var ranges: [Range<Int>]
        var trailing = 0
        var truncated = false
        var isBare = false
        var cut: Range<Int>? {
            guard truncated, !isBare, let end = ranges.last?.upperBound else { return nil }
            return end..<end
        }
        var backwards = false
        var step = 1
        var joined: Range<Int>?
        var joinedGlyphs = 1
        var lines: Int { ranges.count }
        var widths: [Double] { ranges.enumerated().map { Double($1.count) * 10 - ($0 == ranges.count - 1 ? truncated ? -6 : 0 : Double(trailing) * 10) } }
        var baselines: [Double] { ranges.indices.map { Double($0) * 18 + 13 } }
        let size = CGSize.zero
        let height = 18.0, ascent = 12.5, descent = 3.5
        func start(_ line: Int) -> Int { ranges[line].lowerBound }
        func end(_ line: Int) -> Int { ranges[line].upperBound }
        func direction(_ line: Int) -> LineDirection { LineDirection(starts: backwards, contains: backwards) }
        func x(_ line: Int, _ byte: Int) -> Double { Double(min(byte, ranges[line].upperBound) - ranges[line].lowerBound) * 10 }
        func glyph(_ line: Int, _ byte: Int) -> GlyphEdges {
            let range = ranges[line]
            if truncated, byte == range.upperBound { return GlyphEdges(left: x(line, byte), right: widths[line], start: byte) }
            guard range.contains(byte) else { return GlyphEdges(left: x(line, byte), right: x(line, byte), start: byte) }
            let part = joined.flatMap { $0.contains(byte) ? $0 : nil } ?? byte / step * step..<byte / step * step + step
            if backwards { return GlyphEdges(left: Double(range.upperBound - part.upperBound) * 10, right: Double(range.upperBound - part.lowerBound) * 10, start: part.lowerBound, backwards: true) }
            return GlyphEdges(left: x(line, part.lowerBound), right: x(line, part.upperBound), start: part.lowerBound, glyphs: part == joined ? joinedGlyphs : 1)
        }
    }

    private var asked: [(source: Value, width: CGFloat, limit: Int?)] = []

    private func queries(_ grid: Grid) -> TextQueries {
        TextQueries(lay: { source, style, width, limit in
            self.asked.append((source, width, limit))
            let face = Face(family: "Sans", size: Double(style.font.size ?? 13), weight: 400), text = source.asString ?? LoomSpans.plainText(source)
            return text.isEmpty ? nil : LaidText(block: grid, spans: [Span(text: text, face: face)], base: face)
        })
    }

    private func column(_ value: Value, _ name: String) -> [Value] { (value.asList ?? []).map { $0.fields?[name] ?? .null } }

    func testClustersFollowTheLines() {
        let list = queries(Grid(ranges: [0..<3, 3..<6], trailing: 1, joined: 4..<6)).clusters(["ab cé", 13])
        XCTAssertEqual(column(list, "text"), ["a", "b", " ", "c", "é"])
        XCTAssertEqual(column(list, "index"), [0, 1, 2, 3, 4])
        XCTAssertEqual(column(list, "line"), [0, 0, 0, 1, 1])
        XCTAssertEqual(column(list, "caret"), [0.0, 10.0, 20.0, 0.0, 10.0])
        XCTAssertEqual(column(list, "caretEnd"), [10.0, 20.0, 30.0, 10.0, 30.0])
        XCTAssertEqual(column(list, "width"), [10.0, 10.0, 10.0, 10.0, 20.0])
        XCTAssertEqual(column(list, "top"), [0.0, 0.0, 0.0, 18.0, 18.0])
        XCTAssertEqual(column(list, "baseline"), [13.0, 13.0, 13.0, 31.0, 31.0])
        XCTAssertEqual(column(list, "glyphIndex"), [0, 1, 2, 0, 1])
        XCTAssertEqual(column(queries(Grid(ranges: [0..<1])).clusters([" ", 13]), "width"), [10.0])
        XCTAssertEqual(queries(Grid(ranges: [])).clusters(["", 13]), .list([]))
    }

    func testATruncatedLineEndsWithTheEllipsis() {
        let list = queries(Grid(ranges: [0..<3], truncated: true)).clusters(["abcdef", 13, 36, 1])
        XCTAssertEqual(column(list, "text"), ["a", "b", "c", "…"])
        XCTAssertEqual(column(list, "truncation"), [false, false, false, true])
        XCTAssertEqual(column(list, "index"), [0, 1, 2, -1])
        XCTAssertEqual(column(list, "caretEnd"), [10.0, 20.0, 30.0, 36.0])
        XCTAssertEqual(column(list, "x"), [0.0, 10.0, 20.0, 30.0])
        XCTAssertEqual(asked.last?.width, 36)
        XCTAssertEqual(asked.last?.limit, 1)
    }

    func testAPrefixOrMiddleCutKeepsTheSuffixAndItsOriginalIndices() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)))
        let source = "a🙂bcdefghijklmnopqrstuvxyz"
        for mode in ["start", "middle"] {
            let list = queries.clusters([.string(source), ["size": 16, "truncation": .string(mode)], 91, 1])
            let text = column(list, "text").compactMap(\.asString)
            XCTAssertEqual(text.filter { $0 == "…" }.count, 1)
            XCTAssertEqual(text.first, mode == "start" ? "…" : "a")
            XCTAssertEqual(text.last, "z")
            XCTAssertEqual(column(list, "index").last, .int(source.utf16.count - 1))
            XCTAssertEqual(column(list, "truncation").last, false)
        }
    }

    func testAColorEmojiNamesItsFontAndLettersKeepTheirs() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)))
        let list = queries.clusters(["a🐱🐶b", 50]), fonts = column(list, "font").compactMap(\.asString)
        XCTAssertEqual(column(list, "text"), ["a", "🐱", "🐶", "b"])
        XCTAssertEqual(fonts.map { $0.contains("ColorEmoji") }, [false, true, true, false])
        XCTAssertEqual(fonts.first, fonts.last)
    }

    func testQueriesRejectMoreSpansThanTheRendererCanRead() {
        let input = Value.list(Array(repeating: ["text": "a"], count: LoomSpans.maxSpans + 1))
        let text = queries(Grid(ranges: [0..<1]))
        XCTAssertEqual(text.clusters([input, 12]), .null)
        XCTAssertEqual(text.lines([input, 12]), .null)
        XCTAssertEqual(text.frames([input, 12]), .null)
        XCTAssertTrue(asked.isEmpty)
    }

    func testCharactersOfOneGlyphAreOneCluster() {
        let list = queries(Grid(ranges: [0..<5], joined: 1..<3)).clusters(["afib ", 13])
        XCTAssertEqual(column(list, "text"), ["a", "fi", "b", " "])
        XCTAssertEqual(column(list, "index"), [0, 1, 3, 4])
        XCTAssertEqual(column(list, "length"), [1, 2, 1, 1])
        XCTAssertEqual(column(list, "x"), [0.0, 10.0, 30.0, 40.0])
        XCTAssertEqual(column(list, "width"), [10.0, 20.0, 10.0, 10.0])
        XCTAssertEqual(column(list, "glyphIndex"), [0, 1, 2, 3])
    }

    func testAGlyphGroupCountsEveryMarkOnce() {
        let list = queries(Grid(ranges: [0..<5], joined: 1..<3, joinedGlyphs: 2)).clusters(["afib ", 13])
        XCTAssertEqual(column(list, "glyphs"), [1, 2, 1, 1])
        XCTAssertEqual(column(list, "glyphIndex"), [0, 1, 3, 4])
        let marked = queries(Grid(ranges: [0..<5], joined: 1..<4, joinedGlyphs: 2)).clusters(["ax\u{301}b", 13])
        XCTAssertEqual(column(marked, "glyphs"), [1, 2, 1])
        XCTAssertEqual(column(marked, "glyphIndex"), [0, 1, 3])
    }

    func testTheEllipsisOnAHebrewLineComesFirstVisually() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)))
        let clusters = queries.clusters(["שלום לכולם וברוכים הבאים", 16, 74, 1])
        let xs = column(clusters, "x").compactMap(\.asDouble)
        XCTAssertGreaterThan(xs.count, 1)
        XCTAssertEqual(column(clusters, "truncation").first, true)
        XCTAssertEqual(column(clusters, "glyphIndex").first, 0)
        XCTAssertEqual(xs, xs.sorted())
    }

    func testTheScaledMaskIgnoresKerning() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)))
        let font: Value = ["size": 16, "kern": 3]
        XCTAssertNotEqual(queries.ink(["abc", font]), queries.ink(["abc", 16]))
        XCTAssertEqual(queries.ink(["abc", font, 2]), queries.ink(["abc", 16, 2]))
    }

    func testRightToLeftClustersComeInVisualOrder() {
        let grid = Grid(ranges: [0..<6], backwards: true, step: 2), list = queries(grid).clusters(["שלו", 13])
        XCTAssertEqual(column(list, "text"), ["ו", "ל", "ש"])
        XCTAssertEqual(column(list, "x"), [0.0, 20.0, 40.0])
        XCTAssertEqual(column(list, "caret"), [20.0, 40.0, 60.0])
        XCTAssertEqual(column(list, "caretEnd"), [0.0, 20.0, 40.0])
        XCTAssertEqual(column(queries(grid).frames(["שלו", 13]), "rtl"), [true])
        XCTAssertEqual(column(queries(Grid(ranges: [0..<3])).frames(["abc", 13]), "rtl"), [false])
    }

    func testAFrameHasTheDirectionOfItsFirstRunAndTheLastAllowedLineOfAnyRun() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)))
        func directions(_ text: String, _ limit: Value = .null, width: Value = 400) -> [Value] { column(queries.frames([.string(text), 13, width, limit]), "rtl") }
        let mixed = "Hello \u{0645}\u{0631}\u{062D}\u{0628}\u{0627}", arabic = "\u{0645}\u{0631}\u{062D}\u{0628}\u{0627}"
        XCTAssertEqual(directions(mixed), [false])
        XCTAssertEqual(directions(mixed, 2), [false])
        XCTAssertEqual(directions(mixed, 1), [true])
        XCTAssertEqual(directions("\(mixed)\n\(mixed)", 3), [false, false])
        XCTAssertEqual(directions("\(mixed)\n\(mixed)", 2), [false, true])
        XCTAssertEqual(directions("\(arabic)\nHello\n12 \(arabic)"), [true, false, true])
        XCTAssertEqual(directions("Hello wonderful world \(arabic) \(arabic)", 1, width: 60), [false])
        XCTAssertEqual(directions("\(arabic) \(arabic) \(arabic)", 1, width: 60), [true])
    }

    func testLinesAndFramesDescribeEachLine() {
        let grid = Grid(ranges: [0..<3, 3..<6], trailing: 1), lines = queries(grid).lines(["ab cde", 13, 30])
        XCTAssertEqual(column(lines, "text"), ["ab ", "cde"])
        XCTAssertEqual(column(lines, "index"), [0, 3])
        XCTAssertEqual(column(lines, "length"), [3, 3])
        XCTAssertEqual(column(lines, "width"), [20.0, 30.0])
        XCTAssertEqual(column(lines, "baseline"), [13.0, 13.0])
        let frames = queries(grid).frames(["ab cde", 13, 30, 2])
        XCTAssertEqual(column(frames, "y"), [13.0, 31.0])
        XCTAssertEqual(column(frames, "height"), [16.0, 16.0])
        XCTAssertEqual(queries(grid).containerSize(["ab cde", 13, 40]), [40.0, 32.0])
        XCTAssertEqual(asked.last?.width, 30)
    }

    func testLinesKeepHardBreaksWithAMiddleTruncationFont() throws {
        prepareDesktopText()
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
        let lines = TextQueries(type).lines(["first\nsecond", ["size": 13, "truncation": "middle"], 400])
        XCTAssertEqual(column(lines, "text"), ["first\n", "second"])
        XCTAssertEqual(column(lines, "index"), [0, 6])
    }

    func testFontAndInkScaleWithTheSize() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)))
        let font = try XCTUnwrap(queries.font([20]).fields)
        let cap = try XCTUnwrap(font["capHeight"]?.asDouble)
        let x = try XCTUnwrap(font["xHeight"]?.asDouble)
        XCTAssertGreaterThan(cap, x)
        XCTAssertGreaterThan(x, 0)
        func ink(_ text: String, _ size: Value) throws -> [Double] {
            try XCTUnwrap(queries.ink([.string(text), size]).asList?.compactMap(\.asDouble))
        }
        XCTAssertEqual(try ink("H", 20)[3], cap, accuracy: 1)
        XCTAssertEqual(try ink("x", 20)[3], x, accuracy: 1)
        XCTAssertGreaterThan(try ink("Й", 20)[3], try ink("И", 20)[3])
        XCTAssertGreaterThan(try ink("Д", 20)[1] + ink("Д", 20)[3], 0)
        for (small, large) in zip(try ink("5", 20), try ink("5", 40)) { XCTAssertEqual(small * 2, large, accuracy: 0.1) }
        XCTAssertEqual(queries.ink([" ", 20]), .null)
        XCTAssertNotEqual(queries.ink(["😀", 20]), .null)
        XCTAssertEqual(queries.lines(["Й", 20]).asList?.first?.fields?["ink"], queries.ink(["Й", 20]))
    }

    func testFontRecordsAreReadLikeOnMacOS() {
        XCTAssertEqual(TextQueries.plain(.null), 13)
        XCTAssertEqual(TextQueries.plain(["name": "Menlo-Bold", "size": 12]), ["size": 12, "monospaced": true])
        XCTAssertEqual(TextQueries.plain(["name": "Menlo", "design": "serif"]), ["monospaced": true])
        let spans: Value = [["text": "a", "font": 20], ["text": "b", "size": 9, "font": ["size": 11, "weight": "bold"]], ["text": "c", "name": "Menlo"], "d", ["text": "e", "color": "accent"]]
        XCTAssertEqual(TextQueries.fonts(spans, base: ["size": 12, "name": "Helvetica"]),
                       [["text": "a", "size": 20], ["text": "b", "size": 11, "weight": "bold"], ["text": "c", "size": 12, "monospaced": true], ["text": "d", "size": 12], ["text": "e", "size": 12]])
        XCTAssertEqual(TextQueries.fonts(["a", ["text": "b", "name": "Helvetica"]], base: ["size": 12, "name": "Menlo"]),
                       [["text": "a", "size": 12, "monospaced": true], ["text": "b", "size": 12]])
        XCTAssertEqual(TextQueries.fonts("a", base: 12), "a")
    }

    func testTextSizeKeepsTheFractionalWidthThatTextMeasureRoundsUp() throws {
        prepareDesktopText()
        let size = CGSize(width: 300, height: 100)
        let screen = try open("""
        import text
        VStack {
            Text(str(text.size("End-to-end Encrypted", 13)[0])).id("size")
            Text(str(text.measure("End-to-end Encrypted", 13)[0])).id("measure")
            Text(str(text.size([["text": "Two lines of "], ["text": "words", "weight": "bold"]], 13, 60)[0])).id("wrapped")
            Text(str(text.size("Hi\\nwonderful\\nok", 13)[0])).id("middle")
            Text(str(text.measure("W", 13, 5)[0])).id("narrow")
            Text(str(text.measure("WWWW", 13, 8)[0])).id("narrower")
        }
        """, size: size)
        var shown: [String: Double] = [:]
        screen.runtime.root.forEachDescendant { if !$0.style.id.isEmpty { shown[$0.style.id] = Double($0.style.text) } }
        let face = screen.type.palette.face(FontSpec(size: 13))
        let line = screen.type.block(.init(spans: [Span(text: "End-to-end Encrypted", face: face)], width: .infinity)).widths[0]
        XCTAssertNotEqual(line, line.rounded(.up))
        XCTAssertEqual(try XCTUnwrap(shown["size"]), line, accuracy: 1e-4)
        XCTAssertEqual(shown["measure"], line.rounded(.up))
        let wrapped = try XCTUnwrap(shown["wrapped"])
        XCTAssertLessThanOrEqual(wrapped, 60)
        XCTAssertNotEqual(wrapped, wrapped.rounded())
        let widest = screen.type.block(.init(spans: [Span(text: "wonderful", face: face)], width: .infinity)).widths[0]
        XCTAssertEqual(try XCTUnwrap(shown["middle"]), widest, accuracy: 1e-4)
        XCTAssertEqual(shown["narrow"], 5)
        XCTAssertEqual(shown["narrower"], 8)
    }

    func testTheFirstSpanSetsTheLineHeightOfMeasuredSpans() throws {
        prepareDesktopText()
        let mixed = "[[\"text\": \"\", \"size\": 40], [\"text\": \"ab \", \"size\": 24, \"weight\": \"medium\"], [\"text\": \"cd\", \"size\": 14]]"
        let document = try LoomCompiler.compile("""
        import text
        let mixed = \(mixed)
        func show(v) = join(map(v, n => str(n)), " ")
        VStack {
            Text(show(text.measure(mixed, 13, 40))).id("measure")
            Text(show(text.size(mixed, 13, 40))).id("size")
            Text(show(text.measure(mixed, ["name": "Menlo", "size": 13], 40))).id("named")
            Text(show(text.measure(mixed, 13, 40, 1))).id("limited")
            Text(show(text.measure(mixed, ["size": 13, "rendered": true], 40))).id("rendered")
            Text(show(text.measure(["ab", ["text": "cd", "size": 30]], 13))).id("plainFirst")
            Text(show(text.measure([["text": "ab", "font": ["size": 24]]], 13))).id("record")
            Text(show(text.measure([["text": "ab", "size": 24]], ["weight": "medium"]))).id("weight")
            Text(show(map(text.clusters(mixed, 13, 40), c => c.top))).id("tops")
            Text(show(map(text.clusters(mixed, 13, 40), c => c.baseline))).id("baselines")
            Text(show(map(text.clusters(mixed, 13, 40, 1), c => c.size))).id("sizes")
            Text(show(map(text.lines(mixed, 13, 40), l => l.baseline))).id("lines")
            Text(show(map(text.frames(mixed, 13, 40), f => f.y))).id("frames")
        }
        """, libraries: .standard)
        let size = CGSize(width: 400, height: 400), screen = try Screen(document: document, title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        var shown: [String: [Double]] = [:]
        screen.runtime.root.forEachDescendant { if !$0.style.id.isEmpty { shown[$0.style.id] = $0.style.text.split(separator: " ").compactMap { Double($0) } } }
        func line(_ size: CGFloat, _ weight: String? = nil, monospaced: Bool? = nil) -> TextBlock {
            screen.type.block(.init(spans: [Span(text: "ab", face: screen.type.palette.face(FontSpec(size: size, weight: weight, monospaced: monospaced)))], width: .infinity))
        }
        let small = line(13), large = line(24, "medium"), height = large.height
        XCTAssertGreaterThan(height, small.height + 10)
        for (id, line) in [("measure", large), ("size", large), ("named", line(24, "medium", monospaced: true))] {
            XCTAssertEqual(shown[id]?.dropFirst().map { $0 }, [line.height * 2, 2], id)
        }
        XCTAssertEqual(shown["limited"]?.dropFirst().map { $0 }, [height, 1])
        XCTAssertEqual(shown["rendered"]?.dropFirst().map { $0 }, [small.height * 2, 2])
        XCTAssertEqual(shown["plainFirst"]?.dropFirst().map { $0 }, [small.height, 1])
        XCTAssertEqual(shown["record"], [line(24).widths[0].rounded(.up), line(24).height, 1])
        XCTAssertEqual(shown["weight"], [large.widths[0].rounded(.up), height, 1])
        XCTAssertEqual(shown["tops"], [0, 0, 0, height, height])
        XCTAssertEqual(shown["sizes"]?.last, 24)
        let first = large.baselines[0]
        for (id, expected) in [("baselines", [first, first, first, first + height, first + height]), ("lines", [first, first]), ("frames", [first, first + height])] {
            let values = try XCTUnwrap(shown[id])
            XCTAssertEqual(values.count, expected.count, id)
            for (value, wanted) in zip(values, expected) { XCTAssertEqual(value, wanted, accuracy: 1e-4, id) }
        }
    }

    func testADocumentWithoutAScreenMeasuresItsTextToo() throws {
        prepareDesktopText()
        let source = """
        import text
        state size = [0, 0, 0]
        on measure(words, width) { size = text.measure(words, 13, width) }
        Rect()
        """
        let document = try LoomCompiler.compile(source), hosted = try Screen(document: document, title: "", size: CGSize(width: 10, height: 10), state: [:]), alone = LoomRule(document: document, libraries: .standard, trust: .app)
        for arguments: [Value] in [["One line", 400], ["Several words that need more than one line", 90]] {
            hosted.runtime.handle("measure", arguments)
            alone.handle("measure", arguments)
            XCTAssertEqual(alone.value(of: "size"), hosted.runtime.value(of: "size"))
            XCTAssertGreaterThan(alone.value(of: "size")?.asList?.last?.asInt ?? 0, 0)
        }
    }

    #if !canImport(CoreText)
    private final class Fonts: LoomEnvironment, LoomTextFontProvider {
        func localized(_ key: String) -> String { key }
        func loomTextFont(style: String, weight: String?, size: CGFloat?) -> LoomFont? {
            style == "label" ? LoomFont.systemFont(ofSize: size ?? 21, weight: weight.map { LoomFontWeight(named: $0) } ?? .bold) : nil
        }
    }

    func testATextWithoutAScreenHasTheFontThatItsEnvironmentGivesToAStyle() throws {
        prepareDesktopText()
        let source = """
        import text
        state answers = []
        on measure(words, font) {
            answers = [text.measure(words, font, 90), text.size(words, font, 90), text.drawingSize(words, font), text.containerSize(words, font, 90),
                text.clusters(words, font, 90), text.frames(words, font, 90), text.lines(words, font, 90)]
        }
        Rect()
        """
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), libraries: .standard, trust: .app)), fonts = Fonts()
        func answers(_ font: Value) -> [Value] {
            runtime.handle("measure", ["Several words that need more than one line", font])
            return runtime.value(of: "answers")?.asList ?? []
        }
        let plain = answers(["style": "label"]), unknown = answers(["style": "other", "weight": "medium"])
        runtime.environment = fonts
        XCTAssertNotEqual(answers(["style": "label"]), plain)
        XCTAssertEqual(answers(["style": "other", "weight": "medium"]), unknown)
        for (styled, exact): (Value, Value) in [
            (["style": "label"], ["size": 21, "weight": "bold"]), (["style": "label", "weight": "medium"], ["size": 21, "weight": "medium"]),
            (["style": "label", "size": 17], ["size": 17, "weight": "bold"]),
            (["style": "label", "truncation": "middle", "kern": 2], ["size": 21, "weight": "bold", "truncation": "middle", "kern": 2]),
        ] {
            XCTAssertEqual(answers(styled), answers(exact))
            XCTAssertEqual(answers(styled).count, 7)
            XCTAssertFalse(answers(styled).contains(.null))
        }
    }
    #endif

    func testTheDrawingSizeIncludesTrailingSpaces() throws {
        prepareDesktopText()
        let document = try LoomCompiler.compile("""
        import text
        func edge(value, font) = max(map(text.clusters(value, font), c => c.x + c.width))
        VStack {
            for value, i in ["title", "title  ", "  ", "title  \\nab", "ab\\ntitle  "] key i {
                for font, j in [13, ["name": "Menlo", "size": 12]] key j {
                    let drawn = text.drawingSize(value, font)
                    let size = text.size(value, font)
                    Text(join([str(drawn[0]), str(edge(value, font)), str(size[0]), str(drawn[1]), str(size[1])], " ")).id("\\(i).\\(j)")
                }
            }
        }
        """, libraries: .standard)
        let size = CGSize(width: 400, height: 400), screen = try Screen(document: document, title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        var shown: [String: [Double]] = [:]
        screen.runtime.root.forEachDescendant { if !$0.style.id.isEmpty { shown[$0.style.id] = $0.style.text.split(separator: " ").compactMap { Double($0) } } }
        XCTAssertEqual(shown.count, 10)
        for font in 0..<2 {
            let plain = try XCTUnwrap(shown["0.\(font)"])
            for text in 0..<5 {
                let note = "\(text).\(font)", values = try XCTUnwrap(shown[note])
                XCTAssertEqual(values[0], values[1], accuracy: 0.01, note)
                XCTAssertEqual(values[2], text == 2 ? 0 : plain[0], accuracy: 0.01, note)
                XCTAssertEqual(values[3], values[4], note)
                if text > 0 { XCTAssertGreaterThan(values[0], values[2] + 4, note) }
            }
        }
    }

    func testOnlyTheFontOfASpanCountsWhenItIsMeasured() throws {
        prepareDesktopText()
        let kinds = [
            "quote": "\"quote\": [\"id\": \"q\", \"code\": true, \"header\": \"Swift\"]", "code": "\"code\": true", "italic": "\"italic\": true",
            "image": "\"image\": \"star\"", "emoji": "\"emoji\": \"1\"", "background": "\"background\": \"accent\", \"backgroundPadding\": 12",
            "pill": "\"background\": \"accent\", \"pill\": true", "record": "\"font\": [\"quote\": [\"id\": \"q\"], \"code\": true]",
        ]
        func rows(_ id: String, _ field: String) -> String {
            let spans = "[[\"text\": \"before \"], [\"text\": \"a sample of text that wraps\"\(field.isEmpty ? "" : ", " + field)], [\"text\": \" after\"]]"
            return """
                Text(show(text.measure(\(spans), 13, 120))).id("\(id).measure")
                Text(show(text.measure(\(spans), ["name": "Menlo", "size": 13], 120))).id("\(id).named")
                Text(show(text.size(\(spans), ["size": 13, "rendered": true], 120))).id("\(id).size")
                Text(show(map(text.clusters(\(spans), 13, 120), c => c.x))).id("\(id).clusters")
                Text(show(map(text.lines(\(spans), 13, 120), l => l.width))).id("\(id).lines")
                Text(show(map(text.frames(\(spans), 13, 120), f => f.y))).id("\(id).frames")
            """
        }
        let document = try LoomCompiler.compile("""
        import text
        func show(v) = join(map(v, n => str(n)), " ")
        VStack {
        \((kinds.sorted { $0.key < $1.key } + [(key: "plain", value: "")]).map { "    VStack {\n\(rows($0.key, $0.value))\n    }" }.joined(separator: "\n"))
        }
        """, libraries: .standard)
        let size = CGSize(width: 400, height: 400), screen = try Screen(document: document, title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        var shown: [String: String] = [:]
        screen.runtime.root.forEachDescendant { if !$0.style.id.isEmpty { shown[$0.style.id] = $0.style.text } }
        for query in ["measure", "named", "size", "clusters", "lines", "frames"] {
            let plain = try XCTUnwrap(shown["plain." + query])
            XCTAssertFalse(plain.isEmpty, query)
            for kind in kinds.keys { XCTAssertEqual(shown[kind + "." + query], plain, "\(kind) \(query)") }
        }
    }

    func testTheDesignOfAMeasuredSpanIsItsOwn() throws {
        prepareDesktopText()
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)), queries = TextQueries(type)
        for design in ["rounded", "serif", "monospaced"] {
            var spec = FontSpec(size: 17)
            spec.design = FontSpec.designCode(.string(design))
            let face = type.palette.face(spec)
            for span in [["text": "ab", "size": 17, "design": .string(design)], ["text": "ab", "font": ["size": 17, "design": .string(design)]]] as [Value] {
                let laid = try XCTUnwrap(queries.laid([[span, " c"], 13], width: .null))
                XCTAssertEqual(laid.spans.map(\.face), [face, type.palette.face(FontSpec(size: 13))], design)
                XCTAssertEqual(laid.base, face, design)
            }
        }
    }

    func testMarkdownOfTheFontLeavesMeasuredSpansAsTheyAre() throws {
        prepareDesktopText()
        let queries = TextQueries(try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))), font: Value = ["size": 13, "markdown": "bold"]
        XCTAssertEqual(queries.laid([["**a** b"], font], width: .null)?.text, "**a** b")
        XCTAssertEqual(queries.laid(["**a** b", font], width: .null)?.text, "a b")
    }

    func testEmptyTextHasNoSize() {
        let empty = queries(Grid(ranges: [])), font: Value = ["name": "Menlo", "size": 12]
        XCTAssertEqual(empty.again("text.measure", ["", font]), [0.0, 0.0, 0])
        XCTAssertEqual(empty.again("text.drawingSize", ["", font]), [0.0, 0.0])
        XCTAssertEqual(empty.again("text.measure", ["", 13]), .null)
    }

    func testTheResultsMatchTheTextThatIsDrawn() throws {
        prepareDesktopText()
        let words = "Hello wonderful w\u{f6}rld of letters", spans = "[[\"text\": \"Hello wonder\"], [\"text\": \"ful w\u{f6}rld\", \"size\": 17, \"weight\": \"bold\"], [\"text\": \" of letters\"]]"
        let list: Value = [["text": "Hello wonder"], ["text": "ful w\u{f6}rld", "size": 17, "weight": "bold"], ["text": " of letters"]]
        for (source, shown) in [(Value.string(words), "Text(\"\(words)\")"), (list, "Text(spans: \(spans))")] {
            for limit in [0, 2] {
                let document = "VStack { \(shown).font(size: 13).lineLimit(\(limit)).frame(width: 90) }"
                let screen = try Screen(document: LoomCompiler.compile(document), title: "", size: CGSize(width: 200, height: 200), state: [:])
                screen.frame(CGSize(width: 200, height: 200), scale: 1, time: 0)
                var text: Element?
                screen.change(0) { $0.root.forEachDescendant { if $0.kind == .text { text = $0 } } }
                let block = screen.type.block(try XCTUnwrap(text), width: 90), queries = TextQueries(screen.type)
                XCTAssertEqual(block.truncated, limit == 2)
                XCTAssertGreaterThan(block.lines, 1)
                XCTAssertEqual(column(queries.lines([source, 13, 90]), "text").compactMap(\.asString).joined(), words)
                let clusters = try XCTUnwrap(queries.clusters([source, 13, 90, limit == 0 ? .null : .int(limit)]).asList).compactMap(\.fields)
                var right = [Double](repeating: 0, count: block.lines), found = ""
                for cluster in clusters {
                    let line = try XCTUnwrap(cluster["line"]?.asInt), x = try XCTUnwrap(cluster["x"]?.asDouble), letters = try XCTUnwrap(cluster["text"]?.asString)
                    if letters != " " { right[line] = x + (cluster["width"]?.asDouble ?? 0) }
                    guard cluster["truncation"] == false else { continue }
                    XCTAssertEqual(x, block.x(line, found.utf8.count), accuracy: 0.01, "\(letters) in \(document)")
                    XCTAssertEqual(cluster["index"], .int(found.utf16.count))
                    found += letters
                }
                XCTAssertTrue(words.hasPrefix(found))
                XCTAssertEqual(found == words, limit == 0)
                XCTAssertEqual(clusters.last?["truncation"], .bool(limit == 2))
                for (a, b) in zip(right, block.widths) { XCTAssertEqual(a, b, accuracy: 0.01, document) }
            }
        }
    }

    func testTextTooNarrowForTheEllipsisHasOnlyItsShownLetters() {
        let list = queries(Grid(ranges: [0..<1], truncated: true, isBare: true)).clusters(["abcdef", 13, 4, 1])
        XCTAssertEqual(column(list, "text"), ["a"])
        XCTAssertEqual(column(list, "truncation"), [false])
    }

    func testTheLastClusterFitsAnAddressAndItsTrailingSpace() throws {
        prepareDesktopText()
        let source = """
        import text
        state address = "· EQAB 0123 4567 89AB CDEF 0123 4567 89AB CDEF 0123 4567 89XY "
        VStack {
            let font = ["size": 12.85, "weight": "semibold", "monospaced": true]
            let pieces = text.clusters(address, font)
            let width = count(pieces) == 0 ? 0 : max(map(pieces, c => c.x + c.width))
            Text(address).font(size: font.size, weight: font.weight).monospaced().lineLimit(1).frame(width: max(332, ceil(width) + 2))
        }
        """
        let size = CGSize(width: 660, height: 80)
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        screen.frame(size, scale: 2, time: 0)
        var label: Element?
        screen.change(0) { $0.root.forEachDescendant { if $0.kind == .text { label = $0 } } }
        let placed = screen.type.placed(try XCTUnwrap(label))
        XCTAssertGreaterThan(placed.width, 332)
        XCTAssertEqual(placed.block.lines, 1)
        XCTAssertFalse(placed.block.truncated)
        XCTAssertTrue(placed.text.hasSuffix("89XY "))
    }

    func testDocumentsReachTheQueries() throws {
        let source = "import text\nstate size = 20\nVStack { Rect().frame(width: text.font([\"size\": size]).capHeight, height: 10) }"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 100, height: 100), state: [:])
        screen.frame(CGSize(width: 100, height: 100), scale: 1, time: 0)
        var width: CGFloat = 0
        screen.change(0) { $0.root.forEachDescendant { if $0.kind == .rect { width = $0.frame.width } } }
        let font = try XCTUnwrap(TextQueries(screen.type).font([20]).fields)
        XCTAssertEqual(Double(width), try XCTUnwrap(font["capHeight"]?.asDouble), accuracy: 0.5)
    }
}
