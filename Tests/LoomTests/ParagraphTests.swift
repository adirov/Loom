#if canImport(CoreText)
import CoreText
#endif
import Foundation
import XCTest
@testable import LoomCore

final class ParagraphTests: XCTestCase {
    private static func readingParts(of text: String) -> [LoomReadingPart] {
        let known = ["שלו 12 אב": "111122111", "ab שלו 12 אב": "000111122111", "12 שלו": "221111", "שלו 12 ab": "111122122", "שלו 1.5 25%": "11112221222",
                     "שלו ab 12": "111122222", "\u{05D0}\u{05D1} \u{05D2}. ": "111111", "ab \u{5D0} \t \u{5D1}": "00011111"]
        guard let levels = known[text] else { return LoomEstimatedTextShaper().readingParts(of: text) }
        return levels.enumerated().map { LoomReadingPart(end: $0.offset + 1, level: $0.element.wholeNumberValue ?? 0, paragraph: levels.contains("0") ? 0 : 1) }
    }

    private final class FixedShaper: LoomTextShaper {
        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            var location = 0
            return text.map { character in
                let length = character.utf16.count
                defer { location += length }
                return LoomGlyphCluster(range: NSRange(location: location, length: length), advance: 10 + style.kern)
            }
        }

        func readingParts(of text: String) -> [LoomReadingPart] { ParagraphTests.readingParts(of: text) }
    }

    private final class RecordingShaper: LoomTextShaper {
        private let fixed = FixedShaper()
        let findsBreaks: Bool
        private(set) var texts: [String] = []

        init(findsBreaks: Bool = false) {
            self.findsBreaks = findsBreaks
        }

        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            texts.append(text)
            return fixed.clusters(of: text, style: style)
        }

        func lineBreaks(in text: String) -> [Int]? {
            guard findsBreaks else { return nil }
            var location = 0
            return text.compactMap { character in
                location += character.utf16.count
                return character.isWhitespace || location == text.utf16.count ? location : nil
            }
        }

        func taken() -> [String] {
            defer { texts = [] }
            return texts
        }
    }

    private let shaper = FixedShaper()

    #if canImport(CoreGraphics)
    private let ink = LoomColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    #else
    private let ink = LoomColor.black
    #endif

    #if canImport(AppKit) && canImport(CoreText)
    private let font = LoomFont.systemFont(ofSize: 13)
    private let small = LoomFont.systemFont(ofSize: 9)
    #else
    private let font = LoomFont(name: "Fixed", size: 13, ascender: 12, descender: -3, capHeight: 9)
    private let small = LoomFont(name: "Small", size: 9, ascender: 8, descender: -2, capHeight: 6)
    #endif

    private func content(_ text: String, kern: CGFloat = 0) -> LoomClusterText {
        LoomClusterText([.init(text, style: LoomClusterStyle(font: font, kern: kern))], shaper: shaper)
    }

    private func block(_ location: Int, _ length: Int, id: Int = 0) -> LoomParagraphBlock {
        LoomParagraphBlock(range: NSRange(location: location, length: length), padding: 4, trailingInset: 20, id: id)
    }

    private func breaks(_ text: String, width: CGFloat) -> [String] {
        let content = content(text)
        let breaker = content.breaker()
        var result: [String] = []
        var start = 0
        while start < content.length {
            let count = breaker.suggestedCount(at: start, width: width)
            guard count > 0 else { break }
            result.append((text as NSString).substring(with: NSRange(location: start, length: count)))
            start += count
        }
        return result
    }

    func testLinesBreakAfterSpacesHyphensAndHardBreaks() {
        XCTAssertEqual(breaks("one two three", width: 75), ["one two ", "three"])
        XCTAssertEqual(breaks("one two", width: 70), ["one two"])
        XCTAssertEqual(breaks("well-known", width: 60), ["well-", "known"])
        XCTAssertEqual(breaks("a\n\nb", width: 100), ["a\n", "\n", "b"])
        XCTAssertEqual(breaks("a\u{A0}b c", width: 35), ["a\u{A0}b ", "c"])
    }

    func testFigureSpaceKeepsANumberOnOneLine() {
        XCTAssertEqual(breaks("a 1\u{2007}000", width: 55), ["a ", "1\u{2007}000"])
    }

    func testLongWordsAndIdeographsBreakBetweenClusters() {
        XCTAssertEqual(breaks("abcdef", width: 25), ["ab", "cd", "ef"])
        XCTAssertEqual(breaks("👨‍👩‍👧‍👦👨‍👩‍👧‍👦", width: 5), ["👨‍👩‍👧‍👦", "👨‍👩‍👧‍👦"])
        XCTAssertEqual(breaks("ab漢字", width: 35), ["ab漢", "字"])
        XCTAssertEqual(breaks("abc", width: 0), [])
    }

    func testIdeographsKeepTheirPunctuation() {
        XCTAssertEqual(breaks("漢字。漢字", width: 25), ["漢", "字。", "漢字"])
        XCTAssertEqual(breaks("漢字「漢」", width: 35), ["漢字", "「漢」"])
        XCTAssertEqual(breaks("漢字!漢", width: 25), ["漢", "字!", "漢"])
        XCTAssertEqual(breaks("漢字\u{A0}漢", width: 35), ["漢", "字\u{A0}漢"])
    }

    func testHyphensStayWithTheNumberTheyPrecede() {
        XCTAssertEqual(breaks("low -5", width: 55), ["low ", "-5"])
        XCTAssertEqual(breaks("on 2026-12-22", width: 105), ["on ", "2026-12-22"])
        XCTAssertEqual(breaks("over-long", width: 60), ["over-", "long"])
    }

    func testTrailingSpacesDoNotCountAsInk() {
        let line = content("ab  ").breaker().rest(at: 0)
        XCTAssertEqual(line.metrics.width, 40)
        XCTAssertEqual(line.metrics.inkWidth, 20)
        XCTAssertEqual(line.pen(flush: 1, width: 100), 80)
        XCTAssertEqual(line.pen(flush: 1, width: 10), 0)
    }

    func testTheDrawnWidthCountsTrailingSpacesButNoLineBreaks() {
        for (text, width) in [("", 0), ("ab", 20), ("ab  ", 40), ("  ", 20), ("ab  \nabc", 40), ("abc\nab  ", 40), ("ab\r\n\n", 20), ("\u{05D0}\u{05D1}  ", 40)] as [(String, CGFloat)] {
            XCTAssertEqual(content(text).breaker().drawnWidth, width, text.debugDescription)
        }
    }

    func testCaretsAndHitsFollowRightToLeftRuns() {
        let line = content("ab שלו").breaker().rest(at: 0)
        XCTAssertFalse(line.startsRightToLeft)
        XCTAssertTrue(line.containsRightToLeft)
        XCTAssertEqual(line.glyphs.map(\.range.location), [0, 1, 2, 5, 4, 3])
        XCTAssertEqual(line.caret(at: 1).primary, 10)
        XCTAssertEqual(line.caret(at: 3), LoomLineCaret(primary: 60, secondary: 30))
        XCTAssertEqual(line.caret(at: 6).primary, 30)
        XCTAssertEqual(line.character(at: CGPoint(x: 2, y: 0)), 0)
        XCTAssertEqual(line.character(at: CGPoint(x: 8, y: 0)), 1)
        XCTAssertEqual(line.character(at: CGPoint(x: 58, y: 0)), 3)
        XCTAssertEqual(line.character(at: CGPoint(x: 32, y: 0)), 6)
        XCTAssertEqual(line.glyphExtent(of: NSRange(location: 3, length: 2)), LoomLineExtent(minX: 40, maxX: 60))
        XCTAssertNil(line.glyphExtent(of: NSRange(location: 9, length: 2)))
    }

    func testRightToLeftParagraphsKeepNumbersInOrder() {
        let line = content("שלו 12 אב").breaker().rest(at: 0)
        XCTAssertTrue(line.startsRightToLeft)
        XCTAssertEqual(line.glyphs.map(\.range.location), [8, 7, 6, 4, 5, 3, 2, 1, 0])
        let wrapped = content("שלו ab").breaker().line(at: 4, count: 2)
        XCTAssertEqual(wrapped.glyphs.map(\.range.location), [4, 5])
    }

    func testNumbersKeepRightToLeftWordsInReadingOrder() {
        func order(_ text: String) -> [Int] { content(text).breaker().rest(at: 0).glyphs.map(\.range.location) }
        XCTAssertEqual(order("ab שלו 12 אב"), [0, 1, 2, 11, 10, 9, 7, 8, 6, 5, 4, 3])
        XCTAssertEqual(order("12 שלו"), [5, 4, 3, 2, 0, 1])
        XCTAssertEqual(order("שלו 12 ab"), [7, 8, 6, 4, 5, 3, 2, 1, 0])
        XCTAssertEqual(order("שלו 1.5 25%"), [8, 9, 10, 7, 4, 5, 6, 3, 2, 1, 0])
        XCTAssertEqual(order("שלו ab 12"), [4, 5, 6, 7, 8, 3, 2, 1, 0])
        XCTAssertEqual(order("ab 12 cd"), Array(0..<8))
        XCTAssertEqual(order("ab, 12."), Array(0..<7))
    }

    func testRightToLeftLinesHangTheirTrailingSpaceOnTheLeft() {
        let breaker = content("שלו אב").breaker()
        let line = breaker.line(at: 0, count: 4)
        XCTAssertEqual(line.metrics.width, 40)
        XCTAssertEqual(line.metrics.inkWidth, 30)
        XCTAssertEqual(line.glyphs.map(\.x), [-10, 0, 10, 20])
        let pen = line.pen(flush: 1, width: 30)
        XCTAssertEqual(pen + line.caret(at: 0).primary, 30)
        XCTAssertEqual(line.glyphExtent(of: NSRange(location: 0, length: 3)), LoomLineExtent(minX: 0, maxX: 30))
    }

    func testTruncationKeepsTheAskedEnd() {
        let content = content("abcdefgh")
        let line = content.breaker().rest(at: 0)
        func shown(_ truncation: LoomTextTruncation, width: CGFloat, reserve: CGFloat = 0) -> [Int] {
            let result = line.truncated(maxWidth: width, reserve: reserve, truncation: truncation) { content.mark("…", font: font, color: ink) }
            XCTAssertEqual(result.line.characterRange, NSRange(location: 0, length: 8))
            return result.line.glyphs.map { $0.isToken ? -1 : $0.range.location }
        }
        XCTAssertEqual(shown(.end, width: 81), [0, 1, 2, 3, 4, 5, 6, 7])
        XCTAssertEqual(shown(.end, width: 80), [0, 1, 2, 3, 4, 5, 6, 7])
        XCTAssertEqual(shown(.end, width: 79), [0, 1, 2, 3, 4, 5, -1])
        XCTAssertEqual(shown(.end, width: 50, reserve: 20), [0, 1, -1])
        XCTAssertEqual(shown(.start, width: 50), [-1, 4, 5, 6, 7])
        XCTAssertEqual(shown(.middle, width: 50), [0, 1, -1, 6, 7])
        XCTAssertEqual(shown(.end, width: 1), [-1])
        let cut = line.truncated(maxWidth: 50, reserve: 0, truncation: .end) { content.mark("…", font: font, color: ink) }.line
        XCTAssertEqual(cut.caret(at: 4).primary, 40)
        XCTAssertEqual(cut.caret(at: 6).primary, 0)
        XCTAssertEqual(cut.caret(at: 8).primary, 0)
    }

    func testMeasuringGivesTheSameLinesAsDrawing() {
        let texts = ["", "plain words, 12 apples", "caf\u{E9} \u{2014} 3\u{A0}000 \u{20AC}", "\u{65E5}\u{672C}\u{8A9E} text", "trailing   ", "one\ntwo\n\nthree",
                     "\u{05D0}\u{05D1} \u{05D2}", "abc \u{05D0}\u{05D1} 12 \u{05D2} xyz", "\u{05D0}\u{05D1} 12 abc", "\u{1F468}\u{200D}\u{1F469} e\u{301}"]
        for text in texts {
            let runs = [LoomClusterText.Run(text, style: LoomClusterStyle(font: font, kern: 1)), .init(" end", style: LoomClusterStyle(font: small))]
            for content in [content(text), LoomClusterText(runs, shaper: shaper)] {
                let breaker = content.breaker(), measurer = LoomClusterBreaker.Measurer(breaker), mark = content.mark("\u{2026}", font: font, color: ink)
                func check(_ line: LoomClusterBreaker.Measurer.Line, _ drawn: LoomClusterLine, _ note: String) {
                    XCTAssertEqual(line.characterRange, drawn.characterRange, note)
                    XCTAssertEqual(line.metrics, drawn.metrics, note)
                    XCTAssertEqual(line.cut, drawn.cut, note)
                    XCTAssertEqual(line.flowsRightToLeft, drawn.containsRightToLeft, note)
                    XCTAssertEqual(line.startsRightToLeft, drawn.glyphs.first?.isRightToLeft ?? false, note)
                }
                XCTAssertEqual(measurer.length, breaker.length)
                for width in [5, 35, 72, 1000] as [CGFloat] {
                    var start = 0
                    while start < content.length {
                        let count = breaker.count(at: start, width: width), note = "\(text) \(start) \(width)"
                        XCTAssertEqual(measurer.count(at: start, width: width), count, note)
                        XCTAssertEqual(measurer.suggestedCount(at: start, width: width), breaker.suggestedCount(at: start, width: width), note)
                        guard count > 0 else { break }
                        check(measurer.line(at: start, count: count), breaker.line(at: start, count: count), note)
                        check(measurer.rest(at: start), breaker.rest(at: start), note)
                        for truncation in [.end, .middle, .start] as [LoomTextTruncation] {
                            let line = measurer.lastLine(at: start, count: count, width: width, truncation: truncation) { mark }
                            let drawn = breaker.lastLine(at: start, count: count, width: width, truncation: truncation) { mark }
                            check(line.line, drawn.line, "\(note) \(truncation)")
                            check(line.source, drawn.source, "\(note) \(truncation)")
                            XCTAssertEqual(line.isCut, drawn.line !== drawn.source, "\(note) \(truncation)")
                        }
                        start += count
                    }
                }
            }
        }
    }

    func testALineIsAsWideAsItsGlyphs() {
        func check(_ line: LoomClusterLine, _ note: String) {
            let fonts = line.glyphs.map(\.style.font), end = line.glyphs.last.map { $0.x + $0.advance } ?? 0
            let trailing = line.clusters.reversed().prefix { $0.isWhitespace }.reduce(0) { $0 + $1.advance }
            XCTAssertEqual(line.metrics, LoomLineMetrics(width: end - (line.glyphs.first?.x ?? 0), trailingWhitespace: trailing, ascent: fonts.map(\.ascender).max() ?? 0,
                                                         descent: fonts.map { -$0.descender }.max() ?? 0, leading: fonts.map(\.leading).max() ?? 0), note)
            XCTAssertEqual(line.containsRightToLeft, line.glyphs.contains(where: \.isRightToLeft), note)
        }
        let texts = ["", "plain words, 12 apples ", "\u{05D0}\u{05D1} \u{05D2}.  ", "\u{05D0}\u{05D1} plain words here", "\u{05D0} 12 \u{05D1}, 3.5 ", "abc \u{05D0}\u{05D1} 12 \u{05D2} xyz",
                     "\tone\ttwo \t ", "\u{05D0}\t\u{05D1} \t", "one\n\u{05D0}\u{05D1}\n12"]
        let styles = [LoomClusterStyle(font: small, kern: 0.1), LoomClusterStyle(font: font, kern: 1.0 / 3), LoomClusterStyle(font: small)]
        for text in texts {
            let content = LoomClusterText(styles.map { .init(text, style: $0) }, shaper: shaper), breaker = content.breaker()
            for width in [5, 35, 72, 1000] as [CGFloat] {
                var start = 0
                while start < content.length {
                    let count = breaker.count(at: start, width: width)
                    check(breaker.line(at: start, count: count), "\(text) \(start) \(width)")
                    for truncation in [.end, .middle, .start] as [LoomTextTruncation] {
                        let line = breaker.lastLine(at: start, count: count, width: width, truncation: truncation) { self.content("\u{2026}").breaker().rest(at: 0) }
                        check(line.line, "\(text) \(start) \(width) \(truncation)")
                    }
                    start += count
                }
            }
        }
    }

    func testOnlyALineOfMixedDirectionsIsOrderedToMeasureIt() {
        for (text, ordered) in [("plain words, 12 ", false), ("\u{05D0}\u{05D1} \u{05D2}. ", false), ("one \u{05D0}", true), ("\u{05D0} 12", true), ("\u{05D0} one", true)] {
            let line = content(text).breaker().rest(at: 0)
            let measure = LoomClusterLine.Measure(line.clusters, in: line.clusters.indices, styles: [LoomClusterStyle(font: font)], isRightToLeft: line.readsRightToLeft, levels: line.levels)
            XCTAssertEqual(measure.levels.count, ordered ? text.utf16.count : 0, text)
            XCTAssertEqual(measure.order.count, ordered ? text.utf16.count : 0, text)
            XCTAssertEqual(measure.metrics, line.metrics, text)
        }
    }

    func testRunsAreShapedWithTheirOwnText() {
        var struck = LoomClusterStyle(font: font), picture = LoomClusterStyle(font: font), bold = LoomClusterStyle(font: small)
        struck.strikethrough = true
        struck.gap = 3
        picture.attachment = 20
        bold.face = 1
        let shaper = RecordingShaper()
        let text = LoomClusterText([.init("caf\u{E9} ", style: LoomClusterStyle(font: font)), .init("\u{1F468}\u{200D}\u{1F469}x", style: struck), .init("", style: bold),
                                    .init("\u{FFFC}", style: picture), .init("bold", style: bold), .init(" \u{43A}\u{43E}\u{442}", style: struck)], shaper: shaper)
        let breaker = text.breaker()
        XCTAssertEqual(shaper.taken(), ["caf\u{E9} \u{1F468}\u{200D}\u{1F469}x", "bold", " \u{43A}\u{43E}\u{442}"])
        let line = breaker.rest(at: 0)
        XCTAssertEqual(shaper.taken(), [])
        XCTAssertEqual(line.glyphs.map(\.range.location), [0, 1, 2, 3, 4, 5, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19])
        XCTAssertEqual(line.glyphs.map(\.advance), [10, 10, 10, 10, 10, 10, 13, 20, 10, 10, 10, 10, 10, 10, 10, 13])
        XCTAssertEqual(line.glyphs.map(\.style.strikethrough), [false, false, false, false, false, true, true, false, false, false, false, false, true, true, true, true])
        XCTAssertEqual(line.glyphs.map(\.style.face), [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0])
        XCTAssertEqual(line.metrics.ascent, font.ascender)
        XCTAssertEqual(breaker.line(at: 12, count: 4).metrics.ascent, small.ascender)
        XCTAssertEqual(shaper.taken(), [])
        let part = breaker.line(at: 13, count: 5)
        XCTAssertEqual(shaper.taken(), ["old", " \u{43A}"])
        XCTAssertEqual(part.glyphs.map(\.range.location), [13, 14, 15, 16, 17])
        XCTAssertEqual(part.glyphs.map(\.advance), [10, 10, 10, 10, 10])
        XCTAssertEqual(part.glyphs.map(\.style.face), [1, 1, 1, 0, 0])
    }

    func testATextThatGrowsShapesOnlyWhatChanged() {
        let shaper = RecordingShaper(findsBreaks: true), plain = LoomClusterStyle(font: font), bold = LoomClusterStyle(font: small)
        var spaced = plain, wide = bold, struck = bold
        spaced.gap = 3
        wide.kern = 1
        struck.strikethrough = true
        func breaker(_ runs: [(String, LoomClusterStyle)], after earlier: LoomClusterBreaker? = nil, by shaper: RecordingShaper) -> LoomClusterBreaker {
            LoomClusterText(runs.map { .init($0.0, style: $0.1) }, shaper: shaper).breaker(growing: earlier)
        }
        let first = breaker([("one ", plain), ("two ", bold), ("thr", plain)], by: shaper)
        XCTAssertEqual(shaper.taken(), ["one ", "two ", "thr"])
        for (runs, shaped) in [([("one ", plain), ("two ", bold), ("three", plain), (" four", bold)], ["three", " four"]),
                               ([("one ", plain), ("two ", struck), ("", plain), ("thr", plain)], []),
                               ([("one ", plain), ("two ", bold)], []),
                               ([("one ", plain), ("two ", bold), ("\u{301}", bold)], ["two \u{301}"]),
                               ([("one ", plain), ("two ", wide), ("thr", plain)], ["two ", "thr"]),
                               ([("one ", spaced), ("two ", bold), ("thr", plain)], ["one ", "two ", "thr"]),
                               ([("one ", bold), ("two ", bold), ("thr", plain)], ["one two ", "thr"]),
                               ([("on\u{435} ", plain), ("two ", bold), ("thr", plain)], ["on\u{435} ", "two ", "thr"]),
                               ([], [])] as [([(String, LoomClusterStyle)], [String])] {
            let grown = breaker(runs, after: first, by: shaper)
            XCTAssertEqual(shaper.taken(), shaped)
            XCTAssertEqual(grown.length, runs.reduce(0) { $0 + $1.0.utf16.count })
        }
        _ = breaker([("one ", plain), ("two ", bold), ("\u{301}", bold), ("x", plain)], after: breaker([("one ", plain), ("two ", bold), ("\u{301}", bold)], by: shaper), by: shaper)
        XCTAssertEqual(shaper.taken(), ["one ", "two \u{301}", "x"])
        let composed = breaker([("caf\u{E9}", plain), ("x", bold)], by: shaper)
        _ = breaker([("cafe\u{301}", plain), ("x", bold)], after: composed, by: shaper)
        XCTAssertEqual(shaper.taken().map(\.utf16.count), [4, 1, 5, 1])
        for other in [RecordingShaper(findsBreaks: true), RecordingShaper()] {
            let second = breaker([("one ", plain), ("two ", bold), ("three", plain)], after: first, by: other)
            XCTAssertEqual(other.taken(), ["one ", "two ", "three"])
            _ = breaker([("one ", plain), ("two ", bold), ("three", plain), (" four", bold)], after: second, by: other)
            XCTAssertEqual(other.taken(), other.findsBreaks ? [" four"] : ["one ", "two ", "three", " four"])
        }
    }

    func testATextThatGrowsBreaksLikeANewOne() {
        let shaper = RecordingShaper(findsBreaks: true)
        var kerned = LoomClusterStyle(font: font), spaced = kerned, picture = kerned
        kerned.kern = 1
        spaced.gap = 4
        picture.attachment = 20
        let styles = [LoomClusterStyle(font: font), kerned, spaced, LoomClusterStyle(font: small), picture]
        let letters = ["a", "b", " ", "1", "-", "\u{301}", "\r", "\n", "\u{1F468}", "\u{200D}", "\u{1F469}", "\u{1F1FA}", "\u{1F1E6}", "\u{1100}", "\u{1161}",
                       "\u{11A8}", "\u{5D0}", "\u{5B0}", "\u{663}", "\u{65E5}", "\u{A0}", "\u{AD}"]
        var seed: UInt64 = 7
        func next(_ below: Int) -> Int {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            return Int(seed >> 33) % below
        }
        var runs: [LoomClusterText.Run] = [], earlier: LoomClusterBreaker?
        for step in 0..<1500 {
            switch next(runs.isEmpty ? 2 : 16) {
            case 0, 1: runs.append(.init(letters[next(letters.count)], style: styles[next(styles.count)]))
            case 2: runs.removeLast()
            case 3: runs[next(runs.count)] = .init(letters[next(letters.count)], style: styles[next(styles.count)])
            case 4: if step % 9 == 0 { runs = [] }
            default: runs[runs.count - 1] = .init(runs[runs.count - 1].text + letters[next(letters.count)], style: styles[next(9) == 0 ? next(styles.count) : 0])
            }
            let text = LoomClusterText(runs, shaper: shaper), grown = text.breaker(growing: earlier), new = text.breaker()
            earlier = next(4) == 0 ? earlier : grown
            func check(_ line: LoomClusterLine, _ other: LoomClusterLine) {
                XCTAssertEqual(line.metrics, other.metrics, "\(step) \(runs)")
                XCTAssertEqual(line.glyphs.map(\.range), other.glyphs.map(\.range), "\(step) \(runs)")
                XCTAssertEqual(line.glyphs.map(\.x), other.glyphs.map(\.x), "\(step) \(runs)")
                XCTAssertEqual(line.glyphs.map(\.isRightToLeft), other.glyphs.map(\.isRightToLeft), "\(step) \(runs)")
            }
            for width in [25, 90, 1000] as [CGFloat] {
                var start = 0
                while start < text.length {
                    let count = new.count(at: start, width: width)
                    XCTAssertEqual(grown.count(at: start, width: width), count, "\(step) \(runs)")
                    check(grown.line(at: start, count: count), new.line(at: start, count: count))
                    check(grown.rest(at: start), new.rest(at: start))
                    start += max(1, count)
                }
            }
        }
    }

    func testAnEllipsisKeepsItsOwnStyle() {
        let text = LoomClusterText([.init("one ", style: LoomClusterStyle(font: font)), .init("two three", style: LoomClusterStyle(font: small))], shaper: shaper)
        let mark = text.mark("\u{2026}", font: font, color: ink)
        for truncation in [.end, .middle, .start] as [LoomTextTruncation] {
            let line = text.breaker().lastLine(at: 0, count: 8, width: 80, truncation: truncation) { mark }.line
            XCTAssertEqual(line.glyphs.filter(\.isToken).map(\.style.color), [ink])
            for glyph in line.glyphs where !glyph.isToken {
                XCTAssertNil(glyph.style.color)
                XCTAssertTrue(glyph.style.font === (glyph.range.location < 4 ? font : small))
            }
            let again = line.cut(to: 50, truncation: truncation, mark: mark)
            XCTAssertEqual(again.glyphs.last { $0.isToken }?.style.color, ink)
        }
    }

    func testSpacesAreToldFromOtherCharactersByTheirProperties() {
        for unit in UInt16.min ... .max {
            XCTAssertEqual(LoomClusterText.isWhitespace(unit), Unicode.Scalar(unit)?.properties.isWhitespace ?? false, String(unit, radix: 16))
        }
    }

    func testTruncatedLinesKeepTheParagraphDirection() {
        let text = content("שלו ab גדה")
        let line = text.breaker().rest(at: 4)
        XCTAssertEqual(line.glyphs.map(\.range.location), [9, 8, 7, 6, 4, 5])
        let cut = line.truncated(maxWidth: 50, reserve: 0, truncation: .end) { content("…").breaker().rest(at: 0) }.line
        XCTAssertEqual(cut.glyphs.map { $0.isToken ? -1 : $0.range.location }, [-1, 7, 6, 4, 5])
        let moved = line.moved(by: 3).truncated(maxWidth: 50, reserve: 0, truncation: .end) { content("…").breaker().rest(at: 0) }.line
        XCTAssertEqual(moved.glyphs.map(\.isRightToLeft), cut.glyphs.map(\.isRightToLeft))
        XCTAssertEqual(content("שלו\nab ").breaker().line(at: 4, count: 3).glyphs.map(\.x), [0, 10, 20])
    }

    func testTabsReachTheStopsOfTheirLine() {
        func carets(_ text: String, width: CGFloat = 1_000) -> [[CGFloat]] {
            let content = content(text), breaker = content.breaker()
            var lines: [[CGFloat]] = [], start = 0
            while start < content.length {
                let line = breaker.line(at: start, count: breaker.suggestedCount(at: start, width: width))
                start = NSMaxRange(line.characterRange)
                lines.append((line.characterRange.location...start).map { line.caret(at: $0).primary })
            }
            return lines
        }
        XCTAssertEqual(carets("a\tb\tc"), [[0, 10, 28, 38, 56, 66]])
        XCTAssertEqual(carets("\t\tx"), [[0, 28, 56, 66]])
        XCTAssertEqual(carets("abc\tdef\tg", width: 60), [[0, 10, 20, 30, 56], [0, 10, 20, 30, 56], [0, 10]])
        XCTAssertEqual(carets(String(repeating: "\t", count: 14) + "x")[0].suffix(4), [336, 336, 336, 346])
        XCTAssertEqual(carets("\u{5D0}\t\u{5D1}"), [[28, 18, 10, 0]])
        let kerned = content("a\tb", kern: 5).breaker().rest(at: 0)
        XCTAssertEqual(kerned.caret(at: 2).primary, 28)
        let line = content("a\tbcdef").breaker().rest(at: 0)
        XCTAssertEqual(line.truncated(maxWidth: 60, reserve: 0, truncation: .end) { content("…").breaker().rest(at: 0) }.line.glyphs.map(\.x), [0, 10, 28, 38, 48])
    }

    #if canImport(AppKit) && canImport(CoreText)
    private final class CoreTextShaper: LoomTextShaper {
        let font: LoomFont
        init(_ font: LoomFont) { self.font = font }

        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            (0..<text.utf16.count).map { index in
                let range = NSRange(location: index, length: 1), letter = (text as NSString).substring(with: range)
                let line = CTLineCreateWithAttributedString(NSAttributedString(string: letter, attributes: [.init(kCTFontAttributeName as String): font]))
                return LoomGlyphCluster(range: range, advance: CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)))
            }
        }

        func readingParts(of text: String) -> [LoomReadingPart] { ParagraphTests.readingParts(of: text) }
    }

    func testTabsMatchCoreText() {
        for size in [9, 13, 17, 30] as [CGFloat] {
            let font = CTFontCreateWithName("Menlo" as CFString, size, nil), shaper = CoreTextShaper(font)
            for text in ["a\tb\tc", "if x {\n\tlet a = 1\n\t\treturn a\n}", "ab\tcd\tef\tgh\tij", "abcdefgh\tb  \tc", String(repeating: "\t", count: 15) + "x",
                         "ab\t\u{5D0}\u{5D1}\t\u{5D2}", "\u{5D0}\u{5D1}\tcd\t\u{5D2}", "ab \u{5D0} \t \u{5D1}"] {
                let typesetter = CTTypesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: [.init(kCTFontAttributeName as String): font]))
                let breaker = LoomClusterText([.init(text, style: LoomClusterStyle(font: font))], shaper: shaper).breaker()
                for width in [60, 100, 200, 1_000] as [CGFloat] {
                    var start = 0
                    while start < breaker.length {
                        let count = breaker.suggestedCount(at: start, width: width), note = "\(text) \(size) \(width) \(start)"
                        guard count == CTTypesetterSuggestLineBreak(typesetter, start, Double(width)) else { XCTFail(note); break }
                        let line = breaker.line(at: start, count: count)
                        let reference = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: count))
                        XCTAssertEqual(line.metrics.width, CGFloat(CTLineGetTypographicBounds(reference, nil, nil, nil)), accuracy: 0.05, note)
                        for index in start..<(start + count) where !(text as NSString).substring(with: NSRange(location: index, length: 1)).contains("\n") {
                            let place = line.glyphExtent(of: NSRange(location: index, length: 1))
                            let runs = (CTLineGetGlyphRuns(reference) as? [CTRun]) ?? []
                            let x = runs.lazy.compactMap { run -> CGFloat? in
                                let count = CTRunGetGlyphCount(run)
                                var indices = [CFIndex](repeating: 0, count: count), positions = [CGPoint](repeating: .zero, count: count)
                                CTRunGetStringIndices(run, CFRange(), &indices)
                                CTRunGetPositions(run, CFRange(), &positions)
                                return indices.firstIndex(of: index).map { positions[$0].x }
                            }.first
                            if let place, let x { XCTAssertEqual(place.minX, x, accuracy: 0.05, "\(note) \(index)") }
                        }
                        start += count
                    }
                }
            }
        }
    }
    #endif

    func testKerningAndStylesReachTheClusters() {
        XCTAssertEqual(content("ab", kern: 2).breaker().rest(at: 0).metrics.width, 24)
        var struck = LoomClusterStyle(font: font)
        struck.strikethrough = true
        let text = LoomClusterText([.init("ab", style: LoomClusterStyle(font: font)), .init("", style: struck), .init("cd", style: struck)], shaper: shaper)
        var ranges: [NSRange] = []
        text.forEachStyle(in: NSRange(location: 1, length: 2)) { range, _ in ranges.append(range) }
        XCTAssertEqual(ranges, [NSRange(location: 1, length: 1), NSRange(location: 2, length: 1)])
        var effective = NSRange()
        XCTAssertEqual(text.style(at: 3, effectiveRange: &effective)?.strikethrough, true)
        XCTAssertEqual(effective, NSRange(location: 2, length: 2))
    }

    #if !(canImport(AppKit) && canImport(CoreText))
    func testACoverLiesOnTheHiddenGlyphsAndOnNoOther() {
        let rows: [(text: String, hidden: String, flush: CGFloat, quoted: Bool)] = [
            ("הקוד הוא 48213 תודה", "48213", 0, false), ("رمز هو 48213 شكرا", "48213", 0, false), ("رمز sunflower است", "sunflower", 0, false), ("טלפון +972-50 שלי", "+972-50", 0, false),
            ("I met דניאל today", "דניאל", 0, false), ("48213 הוא הקוד", "48213", 0, false), ("הקוד לדלת הזאת הוא 48213 תודה", "הוא 48213", 0, false), ("הקוד הוא סוד גדול", "סוד", 0, true),
            ("סוד גדול\nשורה ארוכה יותר", "סוד", 1, false), ("The secret\nand a longer line", "secret", 0.5, false), ("cafe\u{301}", "e", 0, false), ("See you\nThe door code is 48213, come in", "The door code is 48213, come in", 0.5, false)]
        for (text, hidden, flush, quoted) in rows {
            let content = content(text), hidden = (text as NSString).range(of: hidden, options: .literal)
            var options = LoomParagraphOptions()
            (options.penFlush, options.lineLimit) = (flush, 2)
            let shape = LoomParagraph(content, shaped: content, blocks: quoted ? [block(0, content.length)] : []).shape(width: 200, options: options)
            for (line, origin) in zip(shape.lines, shape.glyphOrigins()) {
                for glyph in line.line.glyphs where !glyph.isToken {
                    let middle = CGPoint(x: origin.x + glyph.x + glyph.advance / 2, y: line.frame.minY - 4)
                    XCTAssertEqual(shape.coverRects(for: hidden).contains { $0.rect.contains(middle) }, NSLocationInRange(glyph.range.location, hidden), "\(text) \(glyph.range)")
                }
            }
        }
    }

    func testPortableParagraphMatchesReferenceFontCapCentres() {
        let text = content("one two three")
        let paragraph = LoomParagraph(text, shaped: text)
        let defaultShape = paragraph.shape(width: 75)
        let reference = LoomFont(name: "Reference", size: 13, ascender: 16, descender: -4, capHeight: 14)
        var options = LoomParagraphOptions()
        options.baselineReferenceFont = reference
        let aligned = paragraph.shape(width: 75, options: options)
        XCTAssertEqual(defaultShape.lines.count, 2)
        XCTAssertEqual(aligned.lines.count, 2)
        XCTAssertEqual(defaultShape.lines.map(\.frame.minY), [13, 29])
        XCTAssertEqual(aligned.lines.map(\.frame.minY), [11, 27])
        XCTAssertEqual(aligned.lines.map(\.range), defaultShape.lines.map(\.range))
        XCTAssertEqual(aligned.size, defaultShape.size)
    }

    func testParagraphsWrapLimitAndDecorateWithoutCoreText() {
        var struck = LoomClusterStyle(font: font)
        struck.strikethrough = true
        let text = LoomClusterText([.init("one two ", style: LoomClusterStyle(font: font)), .init("three", style: struck)], shaper: shaper)
        let paragraph = LoomParagraph(text, shaped: text, hasDecorations: true)
        let shape = paragraph.shape(width: 75)
        XCTAssertEqual(shape.lines.map(\.range), [NSRange(location: 0, length: 8), NSRange(location: 8, length: 5)])
        XCTAssertEqual(shape.lines.map(\.frame.width), [70, 50])
        XCTAssertEqual(shape.size, CGSize(width: 70, height: 32))
        XCTAssertEqual(shape.decorations.map(\.frame), [CGRect(x: 0, y: 0, width: 50, height: 9)])
        var options = LoomParagraphOptions()
        options.lineLimit = 1
        let limited = paragraph.shape(width: 75, options: options)
        XCTAssertTrue(limited.truncated)
        XCTAssertEqual(limited.lines[0].line.glyphs.last?.isToken, true)
        options.lineLimit = 2
        let broken = LoomParagraph(content("one\ntwo\nsix"), shaped: content("one\ntwo\nsix")).shape(width: 300, options: options)
        XCTAssertTrue(broken.truncated)
        XCTAssertEqual(broken.lines[1].line.glyphs.map(\.isToken), [false, false, false, true])
    }

    func testRulesCoverRightToLeftTextOnTheLastAllowedLine() {
        var struck = LoomClusterStyle(font: font, color: .black)
        struck.strikethrough = true
        var options = LoomParagraphOptions()
        options.lineLimit = 1
        func rules(_ runs: [LoomClusterText.Run], width: CGFloat) -> [CGRect] {
            let text = LoomClusterText(runs, shaper: shaper)
            return LoomParagraph(text, shaped: text, hasDecorations: true).shape(width: width, options: options).decorations.map(\.frame)
        }
        let plain = LoomClusterStyle(font: font, color: .black)
        XCTAssertEqual(rules([.init("שלום", style: struck)], width: 200), [CGRect(x: 0, y: 0, width: 40, height: 9)])
        XCTAssertEqual(rules([.init("שלום ", style: plain), .init("עולם", style: struck)], width: 200), [CGRect(x: 0, y: 0, width: 40, height: 9)])
        XCTAssertEqual(rules([.init("שלום עולם", style: struck)], width: 60), [CGRect(x: 0, y: 0, width: 50, height: 9)])
        XCTAssertEqual(rules([.init("one ", style: plain), .init("two three", style: struck)], width: 80), [CGRect(x: 40, y: 0, width: 40, height: 9)])
    }
    #endif

    func testTruncatedKeepsTheTokenInsideTheWidth() throws {
        let line = content("abcdefgh").breaker().rest(at: 0), token = content("…").breaker().rest(at: 0)
        XCTAssertTrue(line.truncated(to: 80, token: token) === line)
        let cut = try XCTUnwrap(line.truncated(to: 45, token: token))
        XCTAssertEqual(cut.metrics.width, 40)
        XCTAssertEqual(cut.glyphs.map(\.isToken), [false, false, false, true])
        XCTAssertEqual(cut.cut, 3 ..< 8)
        XCTAssertNil(line.truncated(to: 5, token: token))
    }

    func testUnchangedBreakLengthSupportsExactFlowReuse() {
        let shaper = RecordingShaper(findsBreaks: true)
        var spaced = LoomClusterStyle(font: font)
        spaced.gap = 4
        let styles = [LoomClusterStyle(font: font), LoomClusterStyle(font: small), spaced]
        let pieces = ["Alpha beta gamma ", "привет мир ", "مرحبا بالعالم ", "日本語テキスト ", "🎉👍🏽 words ", "code_token "]
        var runs: [LoomClusterText.Run] = []
        var earlierBreaker: LoomClusterBreaker?
        var previousLines: [LoomClusterBreaker.Measurer.Line] = []
        var previousWidths: [CGFloat] = []
        let grid = LoomLineGrid(height: 16, spacing: 2)
        var reusedSteps = 0
        for step in 0..<28 {
            runs.append(.init(pieces[step % pieces.count], style: styles[step % styles.count]))
            let text = LoomClusterText(runs, shaper: shaper)
            let grown = text.breaker(growing: earlierBreaker)
            let fresh = text.breaker()
            let measurer = LoomClusterBreaker.Measurer(grown)
            let freshMeasurer = LoomClusterBreaker.Measurer(fresh)
            var flow = LoomTextFlow<LoomClusterBreaker.Measurer.Line>(grid: grid, width: 140)
            if earlierBreaker != nil, grown.unchangedBreakLength > 0, previousLines.count >= 3 {
                var kept = 0
                while kept + 1 < previousLines.count, NSMaxRange(previousLines[kept].characterRange) <= grown.unchangedBreakLength {
                    kept += 1
                }
                if kept > 0 {
                    flow.reuse(previousLines[..<kept], widths: previousWidths, next: previousLines[kept].characterRange.location)
                    reusedSteps += 1
                }
            }
            flow.wrap(measurer, breakWidth: 140) { start, count, _ in
                let line = measurer.line(at: start, count: count)
                return (line, line)
            }
            var reference = LoomTextFlow<LoomClusterBreaker.Measurer.Line>(grid: grid, width: 140)
            reference.wrap(freshMeasurer, breakWidth: 140) { start, count, _ in
                let line = freshMeasurer.line(at: start, count: count)
                return (line, line)
            }
            XCTAssertEqual(flow.lines.map(\.characterRange), reference.lines.map(\.characterRange), "step \(step)")
            XCTAssertEqual(flow.lines.map(\.metrics), reference.lines.map(\.metrics), "step \(step)")
            XCTAssertEqual(flow.origins, reference.origins, "step \(step)")
            XCTAssertEqual(flow.size, reference.size, "step \(step)")
            earlierBreaker = grown
            previousLines = flow.lines
            previousWidths = flow.widths
        }
        XCTAssertGreaterThan(reusedSteps, 15)
    }

    func testEveryPathAgreesOnCuttingTheLastLine() {
        func paths(_ text: String, box: CGFloat) -> [String] {
            let breaker = content(text).breaker(), line = breaker.rest(at: 0), mark = content("\u{2026}").breaker().rest(at: 0)
            func shown(_ result: LoomClusterLine?, _ truncated: Bool = false) -> String {
                let marks = result?.glyphs.filter(\.isToken).count
                return (marks == nil ? "none" : result === mark || marks == result?.glyphs.count ? "mark" : marks == 0 ? "whole" : "cut") + (truncated ? "+" : "")
            }
            let reserved = line.truncated(maxWidth: box, reserve: 0, truncation: .end) { mark }
            let last = breaker.lastLine(at: 0, count: breaker.length, width: box, truncation: .end) { mark }.line
            #if canImport(AppKit) && canImport(CoreText)
            let menlo = CTFontCreateWithName("Menlo" as CFString, 13, nil), original = LoomTypesetter.line(text, font: menlo), token = LoomTypesetter.line("\u{2026}", font: menlo)
            let room = LoomTypesetter.lineWidth(original) * (box / line.metrics.inkWidth), fitted = LoomTypesetter.truncate(original, maxWidth: room, truncation: .end, token: { token })
            let drawn = [fitted.line, LoomTypesetter.truncated(original, width: room, truncation: .end, token: token)].map { result -> String in
                let count = result.map(CTLineGetGlyphCount)
                return count == nil ? "none" : count == CTLineGetGlyphCount(original) ? "whole" : count == CTLineGetGlyphCount(token) ? "mark" : "cut"
            }
            #else
            let fitted = LoomTypesetter.truncate(line, maxWidth: box, truncation: .end, token: { mark })
            let drawn = [shown(fitted.line), shown(LoomTypesetter.truncated(line, width: box, truncation: .end, token: mark))]
            #endif
            return [shown(reserved.line, reserved.truncated), shown(line.truncated(to: box, token: mark)), shown(last), drawn[0] + (fitted.truncated ? "+" : ""), drawn[1]]
        }
        XCTAssertEqual(paths("abcdefgh", box: 80), ["whole", "whole", "whole", "whole", "whole"])
        XCTAssertEqual(paths("abcdefgh", box: 79.75), ["cut+", "cut", "cut", "cut+", "cut"])
        XCTAssertEqual(paths("abcdefgh", box: 5), ["mark+", "none", "whole", "mark+", "none"])
        XCTAssertEqual(paths("abcdef  ", box: 70), ["whole", "whole", "whole", "whole", "whole"])
    }
}
