import Foundation
import XCTest
@testable import LoomCore
#if canImport(AppKit) && canImport(CoreText)
import AppKit
import CoreText
#endif

final class TextFlowTests: XCTestCase {
    private final class FixedShaper: LoomTextShaper {
        var shaped: [String] = []
        var breaks: [Int]?
        var finalAdvance: CGFloat = 10

        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            shaped.append(text)
            let end = text.utf16.count
            var location = 0
            return text.map { character in
                let length = character.utf16.count
                defer { location += length }
                let isRightToLeft = character.unicodeScalars.contains { (0x0590...0x08FF).contains($0.value) }
                let advance = location + length == end ? finalAdvance : 10
                return LoomGlyphCluster(range: NSRange(location: location, length: length), advance: advance, rightToLeft: isRightToLeft)
            }
        }

        func lineBreaks(in text: String) -> [Int]? { breaks }
    }

    private let shaper = FixedShaper()

    #if canImport(AppKit) && canImport(CoreText)
    private let font = LoomFont.systemFont(ofSize: 13)
    #else
    private let font = LoomFont(name: "Fixed", size: 13, ascender: 12, descender: -3, capHeight: 9)
    #endif

    private func breaker(_ text: String) -> LoomClusterBreaker {
        LoomClusterText([.init(text, style: LoomClusterStyle(font: font))], shaper: shaper).breaker()
    }

    private func last(_ text: String, from start: Int = 0, width: CGFloat, _ truncation: LoomTextTruncation) -> (shown: String, cut: Range<Int>?) {
        let breaker = breaker(text)
        let count = breaker.count(at: start, width: width)
        let line = breaker.lastLine(at: start, count: count, width: width, truncation: truncation) { self.breaker("…").rest(at: 0) }.line
        let shown = line.glyphs.map { $0.isToken ? "…" : (text as NSString).substring(with: $0.range) }.joined()
        return (shown, line.cut)
    }

    func testFlowWrapsIndentsAndStopsAtTheLimit() {
        let breaker = breaker("one two three four")
        var flow = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: 75)
        flow.wrap(breaker, breakWidth: 75, indent: 20, limit: 2) { start, count, width in
            breaker.lastLine(at: start, count: count, width: width, truncation: .end) { self.breaker("…").rest(at: 0) }
        }
        XCTAssertEqual(flow.lines.map(\.characterRange), [NSRange(location: 0, length: 4), NSRange(location: 4, length: 14)])
        XCTAssertEqual(flow.origins, [CGPoint(x: 20, y: 13), CGPoint(x: 0, y: 29)])
        XCTAssertTrue(flow.truncated)
        XCTAssertEqual(flow.lines[1].cut, 10..<18)
        XCTAssertEqual(flow.truncationSource?.metrics.width, 140)
        XCTAssertEqual(flow.size, CGSize(width: 70, height: 32))
        var clipped = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(ascent: 12, descent: 3, fixedHeight: 20), width: 45)
        clipped.wrap(breaker, breakWidth: 45, limit: 1, clips: true) { _, _, _ in XCTFail("A clipped line is not shortened"); return (breaker.rest(at: 0), breaker.rest(at: 0)) }
        XCTAssertTrue(clipped.truncated)
        XCTAssertNil(clipped.lines[0].cut)
        XCTAssertEqual(clipped.origins, [CGPoint(x: 0, y: 14.5)])
        clipped.align(.end)
        XCTAssertEqual(clipped.origins[0].x, 0)
        let empty = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: 45)
        XCTAssertEqual(empty.size, CGSize(width: 0, height: 16))
    }

    private func wrapped<Breaker: LoomFlowBreaking>(_ breaker: Breaker, width: CGFloat) -> [LoomClusterLine] where Breaker.Line == LoomClusterLine {
        var flow = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: width)
        flow.wrap(breaker, breakWidth: width) { _, _, _ in (breaker.rest(at: 0), breaker.rest(at: 0)) }
        return flow.lines
    }

    private func kept(_ text: String, of previous: String, width: CGFloat) -> LoomKeptLines? {
        let units = Array(text.utf16), starts = wrapped(breaker(previous), width: width).map(\.characterRange.location)
        return LoomKeptLines(starts: starts, text: units, shared: LoomKeptLines.shared(units, Array(previous.utf16)))
    }

    func testFinishedParagraphsKeepTheirLines() {
        let text = "one two\nthree four\nfive"
        XCTAssertEqual(wrapped(breaker(text), width: 75).map(\.characterRange.location), [0, 8, 14, 19])
        for next in [text + " six", text + "\nsix", "one two\nthree four\n12", "one two\nthree four\n(\u{0645}"] {
            let kept = kept(next, of: text, width: 75)
            XCTAssertEqual(kept?.starts, [0, 8, 14, 19], next)
            XCTAssertEqual(kept?.context, 19, next)
        }
        let edited = kept("one two\nthree five\nfive", of: text, width: 75)
        XCTAssertEqual(edited?.starts, [0, 8])
        XCTAssertEqual(edited?.context, 8)
        for (next, previous) in [("one too\nthree four\nfive", text), ("", text), (text, "")] { XCTAssertNil(kept(next, of: previous, width: 75)) }
    }

    func testAnOpenedDirectionReachesTheParagraphsAfterIt() {
        for mark in ["\u{202A}", "\u{202E}", "\u{2066}", "\u{2067}", "\u{2068}"] {
            let text = "one \(mark)two\nthree four\nfive"
            XCTAssertNil(kept(text + " six", of: text, width: 75), mark.debugDescription)
        }
        for mark in ["\u{200E}", "\u{200F}", "\u{061C}"] {
            let text = "one \(mark)two\nthree four\nfive"
            XCTAssertNotNil(kept(text + " six", of: text, width: 75), mark.debugDescription)
        }
    }

    func testALongParagraphIsShapedFromAWordNearItsEnd() throws {
        for word in ["words ", "слова "] {
            let body = "first\n1. " + String(repeating: word, count: 80)
            for (text, previous) in [(body + "more", body), (body, body + "more"), (body + "a", body + "b"), (body + "\nmore", body + "\n")] {
                let kept = try XCTUnwrap(kept(text, of: previous, width: 200)), start = try XCTUnwrap(kept.starts.last)
                XCTAssertGreaterThan(start, body.utf16.count - 60)
                XCTAssertTrue((64...64 + word.utf16.count).contains(start - kept.context))
                XCTAssertTrue(String(decoding: Array(text.utf16)[kept.context...], as: UTF16.self).hasPrefix(word))
            }
        }
    }

    func testAParagraphThatLaterTextCanTurnIsLaidOutAsAWhole() {
        let long = String(repeating: "word ", count: 60), numbers = String(repeating: "12 ", count: 60)
        for paragraph in [numbers, "\u{2067}" + long, long + "\u{200F}" + long, long + "\r" + long, long + "(\u{0645} " + long, long + numbers] {
            XCTAssertNil(kept(paragraph + "more", of: paragraph, width: 200), paragraph)
            let kept = kept("first\n" + paragraph + "more", of: "first\n" + paragraph, width: 200)
            XCTAssertEqual(kept?.starts, [0, 6], paragraph)
            XCTAssertEqual(kept?.context, 6, paragraph)
        }
        for paragraph in ["\u{0645} " + long, "\u{061F} " + long, "日 " + long] {
            let kept = kept(paragraph + "more", of: paragraph, width: 200)
            XCTAssertGreaterThan(kept?.starts.count ?? 0, 10, paragraph)
            XCTAssertEqual(kept?.context, 0, paragraph)
        }
    }

    func testAResumedBreakerMatchesAFullLayoutAfterRandomEdits() {
        let words = ["the", "Привет", "extraordinarily", "\u{0645}\u{0631}\u{062D}\u{0628}\u{0627}", "\u{05E9}\u{05DC}", "日本語", "🎉", "12", "3.5", "-", "(", ")", "[x]", "—", "e\u{301}"]
        let ends = ["\n", "\n\n", "\r\n", "\u{2028}", "\n- ", "", "  "]
        var random = RowLocalsRNG(seed: 499), reused = 0, whole = 0
        for document in 0..<40 {
            let width = CGFloat(Int.random(in: 60...320, using: &random)), simple = document % 2 == 0, breaks = document % 4 < 2 ? 60 : 8
            func part() -> String {
                let word = (simple ? words[..<3] : words[...]).randomElement(using: &random)!
                return word + (Int.random(in: 0..<breaks, using: &random) == 0 ? ends.randomElement(using: &random)! : " ")
            }
            var parts = (0..<Int.random(in: 20...90, using: &random)).map { _ in part() }
            var text = parts.joined(), lines = wrapped(breaker(text), width: width)
            for _ in 0..<8 {
                switch Int.random(in: 0..<8, using: &random) {
                case 0...3: parts += (0..<Int.random(in: 1...9, using: &random)).map { _ in part() }
                case 4, 5: parts[parts.count - 1] = part()
                case 6: parts.removeLast(min(parts.count - 1, Int.random(in: 1...9, using: &random)))
                default: parts[Int.random(in: parts.indices, using: &random)] = part()
                }
                let next = parts.joined(), full = wrapped(breaker(next), width: width)
                if let kept = kept(next, of: text, width: width) {
                    let blank = kept.context > 0 ? String(repeating: " ", count: kept.context - 1) + "\n" : ""
                    let tail = breaker(blank + String(decoding: Array(next.utf16)[kept.context...], as: UTF16.self))
                    let resumed = wrapped(LoomResumedBreaker(tail, lines: lines, kept: kept), width: width)
                    XCTAssertEqual(resumed.map(\.characterRange), full.map(\.characterRange), next)
                    XCTAssertEqual(resumed.map { $0.glyphs.map(\.x) }, full.map { $0.glyphs.map(\.x) }, next)
                    reused += zip(resumed, lines).prefix { $0 === $1 }.count
                }
                whole += full.count
                (text, lines) = (next, full)
            }
        }
        XCTAssertGreaterThan(reused, whole / 2)
    }

    func testBalancedTextIsFoundInABoxOfAnyWidth() {
        let text = "one two three four five six", breaker = breaker(text)
        func lines(_ width: CGFloat) -> Int {
            var start = 0, lines = 0
            while start < text.count {
                start += breaker.count(at: start, width: width)
                lines += 1
            }
            return lines
        }
        for tenths in 300...2800 {
            let width = CGFloat(tenths) / 10, balanced = breaker.balancedWidth(width)
            XCTAssertLessThanOrEqual(balanced, width)
            XCTAssertEqual(lines(balanced), lines(width), "\(width) -> \(balanced)")
        }
    }

    func testTheLastLineShortensLikeCoreText() {
        XCTAssertEqual(last("one two three", width: 55, .end).shown, "one…")
        XCTAssertEqual(last("one two three", width: 55, .end).cut, 3..<13)
        XCTAssertEqual(last("one two three", width: 65, .start).shown, "…three")
        XCTAssertEqual(last("one two three", width: 75, .start).cut, 0..<8)
        XCTAssertEqual(last("abcdefgh", width: 60, .middle).shown, "ab…gh")
        XCTAssertEqual(last("ab\ncd", width: 200, .end).shown, "ab…")
        XCTAssertEqual(last("ab \ncd", width: 200, .end).cut, 2..<3)
        XCTAssertEqual(last("abcdef\ngh", width: 45, .end).shown, "abc…")
        XCTAssertEqual(last("x\nab\ncd", from: 2, width: 200, .end).cut, 4..<4)
        XCTAssertNil(last("abc", width: 5, .end).cut)
        XCTAssertEqual(last("abc", width: 5, .end).shown, "a")
    }

    func testBreakingInsideAWordFitsTheFinalFormOfTheLastGlyph() {
        shaper.finalAdvance = 18
        let text = breaker("abcdef")
        var flow = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: 30)
        flow.wrap(text, breakWidth: 30) { _, _, _ in fatalError() }
        XCTAssertEqual(flow.lines.map { $0.characterRange.length }, [2, 2, 2])
        XCTAssertEqual(flow.lines.map(\.flowWidth), [28, 28, 28])
    }

    func testRunsThatOnlyDifferInInkAreShapedTogether() {
        var struck = LoomClusterStyle(font: font), wide = LoomClusterStyle(font: font), image = LoomClusterStyle(font: font), other = LoomClusterStyle(font: font)
        struck.strikethrough = true
        wide.kern = 2
        image.attachment = 24
        other.face = 1
        let text = LoomClusterText([.init("ab", style: LoomClusterStyle(font: font)), .init("cd", style: struck), .init("ef", style: wide),
                                    .init("🙂x", style: image), .init("gh", style: other)], shaper: shaper)
        let line = text.breaker().rest(at: 0)
        XCTAssertEqual(shaper.shaped, ["abcd", "ef", "gh"])
        XCTAssertEqual(line.glyphs.map(\.style.strikethrough), [false, false, true, true, false, false, false, false, false])
        XCTAssertEqual(line.glyphs[6].range, NSRange(location: 6, length: 3))
        XCTAssertEqual(line.metrics.width, 104)
    }

    func testReusedLineKeepsItsDirectionWhenWrappingResumes() {
        let text = "אב\nhello", breaker = breaker(text)
        var flow = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: 75)
        let known = breaker.line(at: 0, count: 3), kept = LoomKeptLines(starts: [0, 3], text: Array(text.utf16), shared: 3)
        flow.wrap(LoomResumedBreaker(breaker, lines: [known], kept: kept), breakWidth: 75) { start, _, _ in
            let line = breaker.rest(at: start)
            return (line, line)
        }
        flow.align(.start, natural: true)
        XCTAssertTrue(flow.lines.first === known)
        XCTAssertEqual(flow.lines.map(\.characterRange), [NSRange(location: 0, length: 3), NSRange(location: 3, length: 5)])
        XCTAssertEqual(flow.origins, [CGPoint(x: 30, y: 13), CGPoint(x: 0, y: 29)])
    }

    func testAForcedBreakAdvancesByAWholeClusterEvenWithoutRoom() {
        let text = "A👨🏽‍💻e\u{301}🇬🇧B"
        let breaker = breaker(text)
        for width: CGFloat in [-1, 0, 1] {
            var flow = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: width)
            flow.wrap(breaker, breakWidth: width) { _, _, _ in fatalError() }
            XCTAssertEqual(flow.lines.map { $0.characterRange.length }, text.map { $0.utf16.count })
        }
    }

    func testTheShaperCanChooseTheBreaks() {
        shaper.breaks = [3, 6]
        let breaker = breaker("abcdef")
        XCTAssertEqual(breaker.count(at: 0, width: 45), 3)
        XCTAssertEqual(breaker.count(at: 3, width: 45), 3)
        XCTAssertEqual(shaper.shaped, ["abcdef"])
        XCTAssertEqual(breaker.balancedWidth(45), 30)
    }

    #if canImport(AppKit) && canImport(CoreText)
    private final class CoreTextShaper: LoomTextShaper {
        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: style.font]))
            let source = text as NSString, runs = line.directionRuns
            return line.clusters(in: source).map { cluster in
                LoomGlyphCluster(range: source.rangeOfComposedCharacterSequence(at: cluster.location), advance: cluster.extent.maxX - cluster.extent.minX,
                                 rightToLeft: runs.contains { $0.isRightToLeft && NSLocationInRange(cluster.location, $0.range) })
            }.sorted { $0.range.location < $1.range.location }
        }
    }

    private let texts = [
        "Plain text that is long enough to wrap onto a second and a third line, so that layout is visible.",
        "Read well-known words (twice), then stop: 12.45, 3/4 and 50% are numbers.",
        "one  two   three    four     five",
        "First paragraph is short\nSecond one is longer than the first\n\nLast",
        "日本語のテキストは単語の間に空白がなくても折り返します",
        "Family 👩‍👩‍👧 and 👋🏽 stay whole in résumé lines",
        "Donaudampfschifffahrtsgesellschaftskapitän",
        "שלום עולם זה טקסט ארוך מספיק כדי לעבור שורה",
    ]

    func testPortableLinesMatchCoreText() {
        for text in texts {
            let string = NSAttributedString(string: text, attributes: [.font: font])
            let native = LoomTypesetter.Breaker(CTTypesetterCreateWithAttributedString(string), length: string.length)
            let portable = LoomClusterText([.init(text, style: LoomClusterStyle(font: font))], shaper: CoreTextShaper()).breaker()
            for width in stride(from: 40, through: 400, by: 7) {
                var left = LoomTextFlow<CTLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: CGFloat(width))
                var right = LoomTextFlow<LoomClusterLine>(grid: LoomLineGrid(height: 15, spacing: 1), width: CGFloat(width))
                left.wrap(native, breakWidth: CGFloat(width)) { _, _, _ in fatalError() }
                right.wrap(portable, breakWidth: CGFloat(width)) { _, _, _ in fatalError() }
                XCTAssertEqual(right.lines.map(\.characterRange), left.lines.map(\.characterRange), "\(text) \(width)")
                XCTAssertEqual(right.size.width, left.size.width, accuracy: 1, "\(text) \(width)")
            }
        }
    }

    func testPortableTruncationMatchesCoreText() {
        let modes: [(LoomTextTruncation, CTLineTruncationType)] = [(.end, .end), (.start, .start), (.middle, .middle)]
        for text in texts where !text.contains("\n") {
            let attributes: [NSAttributedString.Key: Any] = [.font: font]
            let native = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
            let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: attributes))
            let shaper = CoreTextShaper(), style = LoomClusterStyle(font: font)
            let portable = LoomClusterText([.init(text, style: style)], shaper: shaper).breaker()
            for width in stride(from: 40, through: 400, by: 7) where native.flowWidth >= CGFloat(width) {
                for (mode, type) in modes {
                    let expected = CTLineCreateTruncatedLine(native, Double(width), type, token)!
                    let line = portable.lastLine(at: 0, count: 1, width: CGFloat(width), truncation: mode) {
                        LoomClusterText([.init("…", style: style)], shaper: shaper).breaker().rest(at: 0)
                    }.line
                    let letter: CGFloat = 16, isRightToLeft = expected.containsRightToLeft
                    XCTAssertEqual(line.flowWidth, expected.flowWidth, accuracy: mode == .middle ? letter * 2 : isRightToLeft ? letter : 1, "\(mode) \(width) \(text)")
                    XCTAssertLessThanOrEqual(line.flowWidth, CGFloat(width), "\(mode) \(width) \(text)")
                    XCTAssertEqual(line.cut?.lowerBound == 0, mode == .start)
                    XCTAssertEqual(line.cut?.upperBound == text.utf16.count, mode == .end)
                }
            }
        }
    }
    #endif
}
