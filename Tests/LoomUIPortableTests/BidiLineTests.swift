import LoomCore
import XCTest
@testable import LoomUI

final class BidiLineTests: XCTestCase {
    private let text: NSString = "ab\u{05D0}\u{05D1}cd"
    private let carets: [CGFloat] = [0, 10, 40, 30, 40, 50, 60]

    private func line(rightToLeftBase: Bool = false, full: NSRange = NSRange(location: 0, length: 6)) -> LoomBidiLine {
        LoomBidiLine(range: NSRange(location: 0, length: 6), full: full, rightToLeftBase: rightToLeftBase, rightToLeftRuns: [NSRange(location: 2, length: 2)]) { (self.carets[$0], self.carets[$0]) }
    }

    private func frame(_ range: NSRange) -> CGRect? {
        let left: [CGFloat] = [0, 10, 30, 20, 40, 50]
        return CGRect(x: left[range.location], y: 0, width: 10, height: 10)
    }

    private func index(at x: CGFloat, in line: LoomBidiLine) -> Int? {
        line.index(at: x, from: 0, to: 60, text: text, frame: frame)
    }

    func testAClickInARightToLeftRunPicksTheMirroredEdge() {
        XCTAssertEqual(index(at: 2, in: line()), 0)
        XCTAssertEqual(index(at: 8, in: line()), 1)
        XCTAssertEqual(index(at: 22, in: line()), 4)
        XCTAssertEqual(index(at: 28, in: line()), 3)
        XCTAssertEqual(index(at: 38, in: line()), 2)
    }

    func testAClickOutsideTheLineFollowsTheParagraphDirection() {
        XCTAssertEqual(index(at: 70, in: line()), 6)
        XCTAssertEqual(index(at: -5, in: line()), 0)
        XCTAssertEqual(index(at: 70, in: line(rightToLeftBase: true)), 0)
        XCTAssertEqual(index(at: -5, in: line(rightToLeftBase: true)), 6)
    }

    func testAClickBetweenGlyphsPicksTheNearestEdge() {
        let found = line().index(at: 25, from: 0, to: 60, text: text) { $0.location < 2 ? self.frame($0) : $0.location == 4 ? CGRect(x: 28, y: 0, width: 10, height: 10) : nil }
        XCTAssertEqual(found, 4)
    }

    func testArrowsMoveByWhatIsShown() {
        XCTAssertEqual(line().target(from: 3, upstream: false, right: true, text: text).index, 2)
        XCTAssertEqual(line().target(from: 3, upstream: false, right: false, text: text).index, 1)
        XCTAssertEqual(line().target(from: 1, upstream: false, right: true, text: text).index, 3)
    }

    func testArrowsLeaveTheLineAtItsEnds() {
        let second = NSRange(location: 1, length: 5)
        func target(right: Bool, from head: Int, rightToLeftBase: Bool = false, full: NSRange, text: NSString) -> [Int] {
            let target = line(rightToLeftBase: rightToLeftBase, full: full).target(from: head, upstream: false, right: right, text: text)
            return [target.index, target.upstream ? 1 : 0]
        }
        XCTAssertEqual(target(right: true, from: 6, full: NSRange(location: 0, length: 6), text: text), [6, 0])
        XCTAssertEqual(target(right: false, from: 0, full: NSRange(location: 0, length: 6), text: text), [0, 0])
        XCTAssertEqual(target(right: false, from: 0, full: second, text: text), [1, 1])
        XCTAssertEqual(target(right: false, from: 0, full: second, text: "\nb\u{05D0}\u{05D1}cd"), [0, 0])
        XCTAssertEqual(target(right: false, from: 0, rightToLeftBase: true, full: NSRange(location: 0, length: 6), text: text), [0, 0])
    }

    func testRightToLeftScalars() {
        XCTAssertTrue(LoomTextDirection.startsRightToLeft("\u{05D0}"))
        XCTAssertTrue(LoomTextDirection.startsRightToLeft("\u{0627}"))
        XCTAssertFalse(LoomTextDirection.startsRightToLeft("a"))
        XCTAssertFalse(LoomTextDirection.startsRightToLeft("Я"))
    }
}

#if LOOM_PORTABLE
import LoomCompiler
import LoomNavigation

final class EditorArrowTests: XCTestCase {
    func testArrowsVisitEveryPlaceOnceAndStopAtBothEnds() throws {
        let h = "\u{05E9}\u{05DC}\u{05D5}\u{05DD}"
        let lines = ["abc def", "\(h) ab", "ab \(h)", "abc \(h) def", "\(h)a", "\u{0627}\u{0628} iPhone 15", "\(h) 123", "a\u{1F600}\u{05D0}e\u{0301}",
                     "abc \(h)\nab \u{05D0}\u{05D1}\nxy", "\(h) ab\n\u{05D0} cd\n\(h)", "abcd \(h) efgh \(h) ab", "\(h) abcd \(h) efgh \(h)"]
        let window = LoomViewWindow(size: CGSize(width: 500, height: 300)), document = try LoomCompiler.compile("Rect().fillWidth().fillHeight()")
        for (text, width, selecting) in lines.flatMap({ text in [(text, 400, ""), (text, 400, "AndModifySelection"), (text, 60, "")] }) {
            let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: width, height: 200), trust: .app), editor = LoomTypesetEditor()
            window.root.addSubview(view)
            editor.attach(to: view)
            editor.setAttributedText(NSAttributedString(string: text, attributes: editor.typingAttributes))
            editor.select(NSRange(location: 0, length: 0))
            func walk(_ direction: String) -> [String] {
                var places = ["\(editor.caretRect(at: editor.head).origin)"]
                while places.count < 2 * text.utf16.count {
                    _ = editor.performCommand("move\(direction)\(selecting):")
                    let place = "\(editor.caretRect(at: editor.head).origin)"
                    if place == places.last { return places }
                    places.append(place)
                }
                XCTFail("the arrow never stops: \(text) \(direction)")
                return places
            }
            let ahead = editor.isRightToLeftParagraph(at: 0) ? "Left" : "Right", behind = ahead == "Left" ? "Right" : "Left"
            _ = walk(behind)
            let there = walk(ahead)
            XCTAssertEqual(walk(behind), there.reversed(), text)
            XCTAssertEqual(Set(there).count, there.count, text)
            if width == 400 { XCTAssertEqual(there.count, text.filter { $0 != "\n" }.count + text.split(separator: "\n").count, text) }
        }
    }
}
#endif
