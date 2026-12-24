import AppKit
import LoomCore
import XCTest
@testable import LoomUI

final class TextEditorTypesetterComparisonTests: XCTestCase {
    private struct Seeded: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 29)
        }
    }

    private static let rules = TextEditorLineRules(
        line: { rect, _ in CGRect(x: rect.minX + 9, y: rect.minY, width: rect.width - 24, height: rect.height) },
        before: { $0 % 3 == 0 ? 4 : 0 }, after: { $0 % 3 == 1 ? 7 : 0 }
    )

    private final class Spacing: NSObject, NSLayoutManagerDelegate {
        func layoutManager(_ manager: NSLayoutManager, paragraphSpacingBeforeGlyphAt glyph: Int, withProposedLineFragmentRect rect: NSRect) -> CGFloat {
            TextEditorTypesetterComparisonTests.rules.before(manager.characterIndexForGlyph(at: glyph))
        }

        func layoutManager(_ manager: NSLayoutManager, paragraphSpacingAfterGlyphAt glyph: Int, withProposedLineFragmentRect rect: NSRect) -> CGFloat {
            TextEditorTypesetterComparisonTests.rules.after(manager.characterIndexForGlyph(at: glyph))
        }
    }

    private final class Reference {
        let storage = NSTextStorage()
        let manager = NSLayoutManager()
        let container: NSTextContainer
        private let spacing = Spacing()

        init(_ text: NSAttributedString, width: CGFloat, padding: CGFloat, ruled: Bool) {
            let size = CGSize(width: width, height: .greatestFiniteMagnitude)
            container = NSTextContainer(size: size)
            if ruled { container.exclusionPaths = [CGRect(x: 0, y: 0, width: 9, height: 100_000), CGRect(x: width - 15, y: 0, width: 15, height: 100_000)].map { NSBezierPath(rect: $0) } }
            manager.delegate = ruled ? spacing : nil
            container.lineFragmentPadding = padding
            manager.addTextContainer(container)
            storage.addLayoutManager(manager)
            storage.setAttributedString(text)
            manager.ensureLayout(for: container)
        }

        func line(at character: Int) -> TextEditorLine {
            var glyphs = NSRange()
            let glyph = manager.glyphIndexForCharacter(at: character), rect = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &glyphs)
            return TextEditorLine(range: manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil), rect: rect, used: manager.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil))
        }
    }

    private static let latin = ["The", "quick", "brown", "fox,", "well-known", "a", "(note)", "3.14", "Съешь", "ещё", "этих", "мягких", "булок,", "👍🏽", "👨‍👩‍👧", "🇫🇷"]
    private static let wide = ["今天天气很好，", "我们一起去", "公园散步吧。", "天气"]
    private static let bidi = ["مرحبا", "سلام", "لا", "العربية", "שלום", "עולם", "(בדיקה)", "123", "abc"]

    private func text(_ random: inout Seeded, _ words: [String], _ alignment: NSTextAlignment, indent: CGFloat) -> NSAttributedString {
        let result = NSMutableAttributedString(), style = NSMutableParagraphStyle()
        style.alignment = alignment
        style.headIndent = indent
        style.firstLineHeadIndent = indent * 1.5
        for _ in 0..<30 {
            let end = Int.random(in: 0..<9, using: &random) == 0 ? ["\n", "\n\n", "\r\n"].randomElement(using: &random) ?? "" : ["", " ", " ", "  "].randomElement(using: &random) ?? ""
            result.append(NSAttributedString(string: (words.randomElement(using: &random) ?? "") + end))
            if Int.random(in: 0..<9, using: &random) == 0 {
                result.append(NSAttributedString(attachment: LoomTextInlineAttachment(identifier: "a", size: CGSize(width: 20, height: 24.5), baselineOffset: 3.3, text: "x")))
            }
        }
        result.addAttributes([.font: NSFont.systemFont(ofSize: 13), .paragraphStyle: style], range: NSRange(location: 0, length: result.length))
        return result
    }

    private func equal(_ one: CGRect, _ other: CGRect, _ note: String) {
        for (left, right) in [(one.minX, other.minX), (one.minY, other.minY), (one.maxX, other.maxX), (one.maxY, other.maxY)] { XCTAssertEqual(left, right, accuracy: 0.05, note) }
    }

    private func compare(_ words: [String], seed: UInt64, accuracy: CGFloat = 0.05, indent: CGFloat = 0, ruled: Bool = false, alignments: [NSTextAlignment] = [.natural, .center, .right, .justified]) {
        for round in 0..<20 {
            var random = Seeded(state: (seed + UInt64(round)) &* 7919)
            let alignment = alignments[round % alignments.count]
            let width: CGFloat = [80, 150, 240, 333.5, 600].randomElement(using: &random) ?? 240, padding: CGFloat = round % 8 < 4 ? 0 : 5
            let laid = TextEditorTypesetterLayout(width: width, padding: padding)
            laid.rules = ruled ? Self.rules : nil
            laid.setText(text(&random, words, alignment, indent: indent))
            for step in 0..<3 {
                if step > 0 {
                    let whole = laid.text.string as NSString, start = Int.random(in: 0..<whole.length, using: &random)
                    let range = whole.rangeOfComposedCharacterSequences(for: NSRange(location: start, length: min(step * 4, whole.length - start)))
                    laid.replace(range, with: laid.text.attributedSubstring(from: whole.rangeOfComposedCharacterSequences(for: NSRange(location: 0, length: 3))))
                    if ruled { laid.invalidate() }
                }
                let kit = Reference(laid.text, width: width, padding: padding, ruled: ruled), note = "seed \(seed) round \(round) step \(step)"
                var character = 0
                while character < laid.text.length {
                    let mine = laid.line(at: character), line = kit.line(at: character)
                    XCTAssertEqual(mine.range, line.range, note)
                    guard mine.range == line.range else { return }
                    equal(mine.rect, line.rect, note)
                    if alignment != .justified {
                        equal(mine.used, line.used, note)
                        for index in character..<NSMaxRange(line.range) {
                            let origin = laid.glyphOrigin(at: index), expected = kit.manager.location(forGlyphAt: kit.manager.glyphIndexForCharacter(at: index))
                            XCTAssertEqual(origin.x, expected.x, accuracy: accuracy, "\(note) \(index)")
                            XCTAssertEqual(origin.y, expected.y, accuracy: 0.05, "\(note) \(index)")
                        }
                    }
                    character = NSMaxRange(line.range)
                }
                if kit.manager.extraLineFragmentRect.height > 0 { equal(laid.lastEmptyLine, kit.manager.extraLineFragmentRect, note) }
                equal(laid.used, kit.manager.usedRect(for: kit.container), note)
            }
        }
    }

    func testLatinRussianAndEmojiSitWhereTheLayoutManagerPutsThem() { compare(Self.latin, seed: 100) }
    func testTabsStopWhereTheLayoutManagerPutsThem() { compare(Self.latin + ["\t", "a\t", "\tb"], seed: 500, indent: 8, alignments: [.natural]) }
    func testIdeographsSitWhereTheLayoutManagerPutsThem() { compare(Self.wide, seed: 200) }
    func testArabicAndHebrewSitWhereTheLayoutManagerPutsThem() { compare(Self.bidi, seed: 300, accuracy: 1) }
    func testAHostMovesLinesAsItDoesWithTheLayoutManager() { compare(Self.latin, seed: 400, ruled: true) }

    func testABoxNarrowerThanALetterHoldsALetterAndItsSpacesPerLine() {
        for string in ["one two three four five six", "a  b\nc d "] {
            let text = NSAttributedString(string: string, attributes: [.font: NSFont.systemFont(ofSize: 13)])
            for padding in [0, 5] as [CGFloat] {
                let laid = TextEditorTypesetterLayout(width: 4, padding: padding), kit = Reference(text, width: 4, padding: padding, ruled: false)
                laid.setText(text)
                for character in 0..<text.length { XCTAssertEqual(laid.line(at: character).range, kit.line(at: character).range, "\(string) \(padding) \(character)") }
                XCTAssertEqual(laid.containerSize, kit.manager.usedRect(for: kit.container).size)
            }
        }
        let text = LoomTypesetter.Text("one two three four five six", font: .systemFont(ofSize: 13)), line = text.containerSize(width: 1000).height
        XCTAssertEqual(text.containerSize(width: 4), CGSize(width: 4, height: line * 22))
    }
}
