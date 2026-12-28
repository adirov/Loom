@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class TextMorphTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 120) }

    private func change(_ screen: Screen, _ text: String, at time: Double) {
        screen.runtime.set("text", .string(text))
        screen.frame(size, scale: 1, time: time)
    }

    private func shown(_ screen: Screen) throws -> ShownContent {
        var found: ShownContent?
        screen.runtime.root.forEachDescendant { found = found ?? ($0.renderObject as? Look)?.changes }
        return try XCTUnwrap(found)
    }

    private func label(_ modifiers: String = "", text: String = "Follow") -> String {
        "state text = \"\(text)\"\nVStack { Text(text).font(20).contentTransition(\"textMorph\")\(modifiers).id(\"label\") }"
    }

    func testTheKeptLettersMoveAndTheNewOnesFadeIn() throws {
        let screen = try open(label())
        change(screen, "Following", at: 1)
        let morph = try XCTUnwrap(shown(screen).morph?.letters)
        XCTAssertNil(try shown(screen).swap)
        let start = morph.steps(at: 1)
        XCTAssertEqual(start.map(\.letter), Array(0..<6))
        XCTAssertTrue(start.allSatisfy { $0.isNew && $0.pose.opacity == 1 && $0.pose.x > 1 && $0.pose == start[0].pose })
        XCTAssertEqual(morph.steps(at: 1.2).count, 9)
        XCTAssertNotNil(screen.runtime.root)
        screen.frame(size, scale: 1, time: 1.2)
        XCTAssertNotNil(try shown(screen).morph)
        screen.frame(size, scale: 1, time: 1.4)
        XCTAssertNil(try shown(screen).morph)
        let moving = try open(label(".animation(0.8)"))
        change(moving, "Following", at: 1)
        XCTAssertEqual(try XCTUnwrap(shown(moving).morph?.letters).steps(at: 1).map(\.pose.x), Array(repeating: 0, count: 6))
    }

    func testEveryLetterStandsWhereTheTextDrawsIt() throws {
        let screen = try open(label(".frame(width: 100).lineLimit(0)", text: "one two three four"))
        change(screen, "one two four nine six", at: 1)
        let type = screen.type, e = try XCTUnwrap(screen.element(withId: "label")), placed = type.placed(e)
        var styles: [Span] = []
        let text = try XCTUnwrap(type.letters(placed, styles: &styles))
        XCTAssertGreaterThan(placed.block.lines, 1)
        XCTAssertEqual(styles.count, 1)
        XCTAssertEqual(text.letters, LoomTextMorph.letters(of: "one two four nine six"))
        for (index, letter) in text.letters.enumerated() {
            let rect = try XCTUnwrap(placed.rects(letter.bytes).first)
            XCTAssertEqual(text.center(of: index).x, rect.midX, accuracy: 0.01)
            XCTAssertEqual(text.center(of: index).y, rect.midY, accuracy: 0.01)
        }
    }

    func testLettersOfARightToLeftTextStandFromTheRight() throws {
        let screen = try open(label(text: "مرحبا")), placed = screen.type.placed(try XCTUnwrap(screen.element(withId: "label")))
        var styles: [Span] = []
        let text = try XCTUnwrap(screen.type.letters(placed, styles: &styles)), centers = text.letters.indices.map { text.center(of: $0).x }
        XCTAssertEqual(text.letters.count, 5)
        XCTAssertEqual(centers, centers.sorted(by: >))
        XCTAssertGreaterThan(try XCTUnwrap(centers.last), placed.origin.x)
        XCTAssertLessThan(try XCTUnwrap(centers.first), placed.origin.x + placed.block.size.width)
        change(screen, "مرحبا بكم", at: 1)
        XCTAssertEqual(try XCTUnwrap(shown(screen).morph?.letters).steps(at: 1).filter { $0.isNew && $0.pose.opacity == 1 }.count, 5)
    }

    func testALigatureIsOneWideLetter() throws {
        let screen = try open(label(text: "fi")), placed = screen.type.placed(try XCTUnwrap(screen.element(withId: "label")))
        var styles: [Span] = []
        let text = try XCTUnwrap(screen.type.letters(placed, styles: &styles)), whole = try XCTUnwrap(placed.rects(0..<2).first)
        guard text.letters.count == 1 else { throw XCTSkip("The font has no ligature") }
        XCTAssertEqual(text.center(of: 0).x, whole.midX, accuracy: 0.01)
        let moving = try open(label(text: "five in the office"))
        change(moving, "office and five", at: 1)
        XCTAssertEqual(try XCTUnwrap(shown(moving).morph?.letters).steps(at: 1.05).filter { $0.isNew && $0.pose.opacity == 1 }.count, 5)
    }

    func testAnInterruptedMorphGoesOnFromTheShownLetters() throws {
        let screen = try open(label(".frame(width: 200)"))
        change(screen, "Following", at: 1)
        let first = try XCTUnwrap(shown(screen).morph?.letters)
        change(screen, "Follow", at: 1.15)
        let second = try XCTUnwrap(shown(screen).morph?.letters)
        let leaving = second.steps(at: 1.15).filter { !$0.isNew }.map(\.pose.opacity)
        XCTAssertEqual(leaving, first.steps(at: 1.15).suffix(3).map(\.pose.opacity))
        XCTAssertTrue(leaving.allSatisfy { $0 > 0 && $0 < 1 })
    }

    func testANewLookDoesNotEndTheMorph() throws {
        let screen = try open("state faded = false\n" + label(".opacity(faded ? 0.5 : 1)"))
        change(screen, "Following", at: 1)
        screen.runtime.set("faded", .bool(true))
        screen.frame(size, scale: 1, time: 1.1)
        XCTAssertNotNil(try shown(screen).morph)
        screen.frame(size, scale: 1, time: 1.4)
        XCTAssertNil(try shown(screen).morph)
    }

    func testANewWidthEndsTheMorph() throws {
        let screen = try open("state wide = false\n" + label(".textAlign(.center).frame(width: wide ? 260 : 200)"))
        change(screen, "Following", at: 1)
        XCTAssertNotNil(try shown(screen).morph)
        screen.runtime.set("wide", .bool(true))
        screen.frame(size, scale: 1, time: 1.1)
        XCTAssertNil(try shown(screen).morph)
    }

    func testTextThatCannotBeSplitFades() throws {
        let hidden = "state text = \"Follow\"\nVStack { Text { Span(text).spoiler() }.contentTransition(\"textMorph\") }"
        for source in [label(".glyphRange(0, 3)"), hidden] {
            let screen = try open(source)
            change(screen, "Following", at: 1)
            XCTAssertNil(try shown(screen).morph, source)
            XCTAssertNotNil(try shown(screen).swap, source)
        }
    }

    private func words(_ count: Int, from first: Int = 0) -> String {
        (first..<first + count).map { "word\($0)" }.joined(separator: " ")
    }

    private func long(_ modifiers: String = "", text: String) -> String {
        "state text = \"\(text)\"\nVStack(alignment: .leading) { Text(text).font(10).contentTransition(\"textMorph\")\(modifiers).frame(width: 280).id(\"label\") }"
    }

    private func placed(_ screen: Screen) throws -> Typesetter.Placed { screen.type.placed(try XCTUnwrap(screen.element(withId: "label"))) }

    func testOneChangedWordOfALongTextLeavesTheRestInPlace() throws {
        let head = words(60), tail = words(60, from: 100), screen = try open(long(text: "\(head) old \(tail)")), before = try placed(screen)
        change(screen, "\(head) new \(tail)", at: 1)
        XCTAssertGreaterThan(before.block.lines, 10)
        XCTAssertNil(try shown(screen).swap)
        let morph = try XCTUnwrap(shown(screen).morph?.letters), string = "\(head) new \(tail)", start = head.utf8.count + 1
        for time in [1, 1.05, 1.2] {
            let steps = morph.steps(at: time), kept = steps.filter { $0.isNew && morph.new.letters[$0.letter].bytes.count > 1 }
            let covered = kept.reduce(into: Set<Int>()) { $0.formUnion(morph.new.letters[$1.letter].bytes) }
            XCTAssertTrue(kept.allSatisfy { $0.pose.opacity == 1 })
            XCTAssertEqual(kept.filter { morph.new.letters[$0.letter].bytes.upperBound <= start }.map(\.pose), [.rest])
            XCTAssertTrue(Array(string.utf8).indices.allSatisfy { covered.contains($0) || (start - 1..<start + 4).contains($0) || string.utf8.dropFirst($0).first == 0x20 })
        }
        let changed = morph.steps(at: 1.05).filter { (start..<start + 3).contains(($0.isNew ? morph.new : morph.old).letters[$0.letter].bytes.lowerBound) }
        XCTAssertTrue(changed.contains { !$0.isNew && $0.pose.opacity < 1 })
        XCTAssertLessThan(morph.steps(at: 1).count, 20)
        screen.frame(size, scale: 1, time: 1.5)
        XCTAssertNil(try shown(screen).morph)
    }

    func testWordsThatWrapMoveFromTheirOldLine() throws {
        for (word, align) in [("word", ""), ("слово", ".textAlign(.trailing)"), ("מילה", ".textAlign(.natural)")] {
            let rest = (0..<120).map { "\(word)\($0 % 7)" }.joined(separator: " "), screen = try open(long(align, text: "a \(rest)")), old = try placed(screen)
            change(screen, "wwwwwwwwwwwwwwwwwww \(rest)", at: 1)
            let new = try placed(screen), morph = try XCTUnwrap(shown(screen).morph?.letters, word), delta = 18
            let parts = morph.steps(at: 1).filter { $0.isNew && morph.new.letters[$0.letter].bytes.count > 10 }
            XCTAssertGreaterThan(parts.count, 5, word)
            for step in parts {
                let first = morph.new.letters[step.letter].bytes.lowerBound, letter = first..<first + (word == "word" ? 1 : 2)
                let from = try XCTUnwrap(old.rects(letter.lowerBound - delta..<letter.upperBound - delta).first), to = try XCTUnwrap(new.rects(letter).first)
                XCTAssertEqual(Double(to.minX) + step.pose.x, Double(from.minX), accuracy: 0.6, word)
                XCTAssertEqual(Double(to.minY) + step.pose.y, Double(from.minY), accuracy: 0.01, word)
            }
            XCTAssertTrue(morph.steps(at: 1.5).allSatisfy { $0.pose == .rest })
        }
    }

    func testTextAddedToALongTextFadesInAlone() throws {
        let text = words(80), screen = try open(long(text: text))
        change(screen, text + " and more", at: 1)
        let morph = try XCTUnwrap(shown(screen).morph?.letters), start = morph.steps(at: 1)
        XCTAssertEqual(start.map { morph.new.letters[$0.letter].bytes }, [0..<text.utf8.count])
        XCTAssertEqual(start.map(\.pose), [.rest])
        XCTAssertEqual(morph.steps(at: 1.2).count, 8)
    }

    func testALongTextThatIsReplacedChangesLineByLine() throws {
        let screen = try open(long(text: words(100)))
        change(screen, (0..<100).map { "other\($0)" }.joined(separator: " "), at: 1)
        let morph = try XCTUnwrap(shown(screen).morph), old = morph.old.block, new = try placed(screen).block
        XCTAssertEqual(morph.letters.old.letters.map(\.bytes), (0..<old.lines).map { old.start($0)..<old.end($0) })
        XCTAssertEqual(morph.letters.new.letters.map(\.bytes), (0..<new.lines).map { new.start($0)..<new.end($0) })
        let steps = morph.letters.steps(at: 1.13), leaving = steps.filter { !$0.isNew }.map(\.pose.opacity), entering = steps.filter(\.isNew).map(\.pose.opacity)
        XCTAssertEqual(leaving, leaving.sorted())
        XCTAssertLessThan(leaving[0], 0.1)
        XCTAssertEqual(leaving.last, 1)
        XCTAssertGreaterThan(entering.count, 0)
        XCTAssertLessThan(entering.count, new.lines)
        XCTAssertEqual(entering, entering.sorted(by: >))
        XCTAssertTrue(morph.letters.steps(at: 1.7).allSatisfy { $0.isNew && $0.pose == .rest })
    }

    func testQuotesBackgroundsAndShortenedTextsKeepTheirLines() throws {
        let quote = "Text(spans: [[\"text\": \"Same line\\n\"], [\"text\": text, \"quote\": [\"id\": \"q\", \"color\": \"accent\"]]])"
        let marked = "Text(spans: [[\"text\": \"Same line\\n\"], [\"text\": text, \"background\": \"red\"]])"
        for body in [quote, marked] {
            let screen = try open("state text = \"Follow\"\nVStack(alignment: .leading) { \(body).contentTransition(\"textMorph\").id(\"label\") }")
            change(screen, "Following", at: 1)
            let morph = try XCTUnwrap(shown(screen).morph?.letters, body), steps = morph.steps(at: 1)
            XCTAssertNil(try shown(screen).swap, body)
            XCTAssertEqual(steps.map(\.isNew), [false, true], body)
            XCTAssertEqual(morph.new.letters[steps[1].letter].bytes, 0..<9, body)
            XCTAssertEqual(steps[1].pose, .rest, body)
            let line = morph.new.frame(of: 0), kept = morph.new.frame(of: steps[1].letter)
            XCTAssertEqual(kept.maxY, line.minY, accuracy: 0.01, body)
        }
        let short = try open(label(".lineLimit(1).frame(width: 60)", text: "A long title"))
        change(short, "Another long title", at: 1)
        XCTAssertEqual(try XCTUnwrap(shown(short).morph?.letters).steps(at: 1.12).map(\.isNew), [false, true])
    }

    func testLinesBelowAnAddedLineMoveDown() throws {
        let screen = try open("state text = \"Follow\"\nVStack { Text(spans: [[\"text\": text, \"background\": \"red\"], [\"text\": \"\\nSame line\"]]).contentTransition(\"textMorph\").id(\"label\"); Spacer() }.fillHeight()"), old = try placed(screen)
        change(screen, "Follow\nthem", at: 1)
        let new = try placed(screen), morph = try XCTUnwrap(shown(screen).morph?.letters), start = morph.steps(at: 1)
        XCTAssertEqual([old.block.lines, new.block.lines], [2, 3])
        let kept = try XCTUnwrap(start.first { $0.isNew && morph.new.letters[$0.letter].bytes == 12..<21 })
        XCTAssertEqual(kept.pose.opacity, 1)
        XCTAssertEqual(Double(new.origin.y + new.block.baselines[2]) + kept.pose.y, Double(old.origin.y + old.block.baselines[1]), accuracy: 0.01)
        XCTAssertLessThan(kept.pose.y, -5)
        XCTAssertTrue(morph.steps(at: 1.7).allSatisfy { $0.isNew && $0.pose == .rest })
    }

    func testTheUnchangedLinesOfALongTextAreDrawnAsAtRest() throws {
        let head = words(60), tail = words(60, from: 100)
        for body in ["Text(text)", "Text(spans: [[\"text\": text, \"quote\": [\"id\": \"q\", \"color\": \"accent\"]]])"] {
            func picture(_ times: (Double, Double)) throws -> TestPNG.Picture {
                let stage = try PaintStage("state text = \"\(head) old \(tail)\"\nVStack { \(body).font(10).contentTransition(\"textMorph\").frame(width: 280) }", CGSize(width: 300, height: 260))
                stage.painter.changingNodes = stage.session.runtime.document.contentTransitionNodes
                stage.before = { [unowned stage] time in if time > 0 { stage.session.runtime.set("text", .string("\(head) new \(tail)")) } }
                return try XCTUnwrap(TestPNG.decode(stage.shot(0, times.0, times.1)))
            }
            let moving = try picture((1, 1.1)), rest = try picture((1, 3)), plain = rest.rgb(0, 0)
            func rows(_ matches: (Int, Int) -> Bool) -> [Int] { (0..<rest.height).filter { y in (0..<rest.width).contains { matches($0, y) } } }
            let changed = rows { moving.rgb($0, $1) != rest.rgb($0, $1) }
            XCTAssertGreaterThan(rows { rest.rgb($0, $1) != plain }.count, 80, body)
            XCTAssertFalse(changed.isEmpty, body)
            XCTAssertLessThan((changed.last ?? 0) - (changed.first ?? 0), 24, body)
        }
    }

    func testHugeTextsStartQuickly() throws {
        let text = words(20_000), screen = try open(long(".lineLimit(0)", text: text)), clock = ContinuousClock()
        let spent = clock.measure { change(screen, "first " + text, at: 1) }
        XCTAssertNotNil(try shown(screen).morph)
        XCTAssertLessThan(try XCTUnwrap(shown(screen).morph?.letters).new.letters.count, LoomTextMorph.maxLetters * 2)
        let again = clock.measure { screen.frame(size, scale: 1, time: 1.1) }
        XCTAssertLessThan(spent, .seconds(20))
        XCTAssertLessThan(again, .seconds(2))
    }

    func testReducedMotionFadesTheText() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open(label())
        change(screen, "Following", at: 1)
        XCTAssertNil(try shown(screen).morph)
        XCTAssertNotNil(try shown(screen).swap)
    }
}
