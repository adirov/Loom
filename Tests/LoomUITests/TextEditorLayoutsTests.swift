import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class TextEditorLayoutsTests: XCTestCase {
    private struct Seeded: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 29)
        }
    }

    private final class Editor: LoomTextEditor {
        let size: CGSize

        static let font = NSFont.systemFont(ofSize: 13)

        init(_ layout: TextEditorLayout, size: CGSize) {
            self.size = size
            super.init(layout, history: TextEditorUndoStack(), attributes: [.font: Self.font], substitutions: .init(quote: false, dash: false, correction: false, replacement: false))
            caretBlinkInterval = 0
            scrollsWithinBounds = true
            textInset = CGSize(width: 4, height: 3)
            layout.width = size.width - 8
            self.layout()
        }

        override var viewport: CGSize? { size }
        override func writeCopy(_ text: NSAttributedString) -> Bool { true }
    }

    private final class StorageEdits: NSObject, NSTextStorageDelegate {
        weak var editor: LoomTextEditor?

        func textStorage(_ storage: NSTextStorage, didProcessEditing mask: NSTextStorageEditActions, range: NSRange, changeInLength delta: Int) {
            editor?.processEdit(range: range, delta: delta, characters: mask.contains(.editedCharacters), attributes: mask.contains(.editedAttributes))
        }
    }

    private enum Step {
        case type(String)
        case command(String)
        case press(CGPoint, clicks: Int, dragged: CGPoint?)
        case mark(String)
        case select(Int, Int)
        case attachment

        var isPress: Bool {
            guard case .press = self else { return false }
            return true
        }

        var movesByCaret: Bool {
            guard case let .command(name) = self else { return false }
            return ["moveUp", "moveDown", "moveLeft", "moveRight"].contains { name.hasPrefix($0) }
        }
    }

    private static let latin = ["the ", "quick", " ", "one, two ", "well-known ", "\n", "Съешь ", "ещё", "👍🏽", "👨‍👩‍👧 ", "e\u{301}", "天气很好，", "我们"]
    private static let bidi = ["مرحبا ", "لا", "العربية ", " שלום", "עולם", "(123) ", "123", " abc", "\n"]
    private static let commands = ["moveLeft:", "moveRight:", "moveUp:", "moveDown:", "moveToBeginningOfLine:", "moveToEndOfLine:", "moveToLeftEndOfLine:",
                                   "moveToRightEndOfLine:", "moveParagraphForward:", "moveToEndOfDocument:", "moveLeftAndModifySelection:", "moveRightAndModifySelection:", "moveUpAndModifySelection:",
                                   "moveDownAndModifySelection:", "deleteBackward:", "deleteForward:", "deleteToEndOfLine:", "insertNewline:",
                                   "undo:", "undo:", "redo:", "cut:"]

    private func step(_ random: inout Seeded, _ words: [String], length: Int) -> Step {
        func point() -> CGPoint { CGPoint(x: CGFloat.random(in: -5..<240, using: &random), y: CGFloat.random(in: -5..<170, using: &random)) }
        switch Int.random(in: 0..<100, using: &random) {
        case ..<35: return .type(words.randomElement(using: &random) ?? "")
        case ..<75: return .command(Self.commands.randomElement(using: &random) ?? "")
        case ..<85: return .press(point(), clicks: Bool.random(using: &random) ? 1 : 3, dragged: Bool.random(using: &random) ? point() : nil)
        case ..<92: return .mark(["ni", "に", words.first == Self.bidi.first ? "مر" : "n", ""].randomElement(using: &random) ?? "")
        case ..<98: return .select(Int.random(in: 0...length, using: &random), Int.random(in: 0..<12, using: &random))
        default: return words.first == Self.bidi.first ? .command("insertNewline:") : .attachment
        }
    }

    private func apply(_ step: Step, to editor: Editor, _ attachment: LoomTextInlineAttachment) {
        switch step {
        case let .type(text): editor.insert(text, replacing: NSRange(location: NSNotFound, length: 0))
        case let .command(name): _ = editor.performAction(name, sender: nil)
        case let .press(point, clicks, dragged):
            func press(_ kind: NSEvent.EventType, _ point: CGPoint) {
                guard let event = NSEvent.mouseEvent(with: kind, location: point, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1) else { return }
                _ = editor.press(event, at: point)
            }
            press(.leftMouseDown, point)
            if let dragged { press(.leftMouseDragged, dragged) }
            press(.leftMouseUp, dragged ?? point)
        case let .mark(text): editor.mark(text, selecting: NSRange(location: text.utf16.count, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        case let .select(location, length):
            let text = editor.string as NSString, start = location < text.length ? text.rangeOfComposedCharacterSequence(at: location).location : text.length
            editor.select(text.rangeOfComposedCharacterSequences(for: NSRange(location: start, length: min(length, text.length - start))))
        case .attachment: editor.insertAttachment(attachment)
        }
    }

    private func turns(_ text: String) -> Bool { text.unicodeScalars.contains(where: LoomBidiLine.isRightToLeft) }

    private func isWrapped(_ editor: Editor) -> Bool {
        let text = editor.string as NSString
        return editor.lines.line(at: 0).range != text.paragraphRange(for: NSRange(location: 0, length: 0)) || text.range(of: "\n").location != NSNotFound
    }

    private func breaksDiffer(in text: String) -> Bool { text.range(of: "\\s[),，]|\\(\\s", options: .regularExpression) != nil }

    private func compare(_ words: [String], seed: UInt64, alignment: Bool) -> Int {
        var compared = 0
        for round in 0..<12 {
            var random = Seeded(state: (seed + UInt64(round)) &* 7919)
            let size = CGSize(width: [70, 120, 235][round % 3], height: 160), attachment = LoomTextInlineAttachment(identifier: "a", size: CGSize(width: 18, height: 18), baselineOffset: 4, text: "x")
            let kit = TextKitLayout(nil), edits = StorageEdits(), typeset = TextEditorTypesetterLayout()
            let native = Editor(kit, size: size), portable = Editor(typeset, size: size)
            edits.editor = native
            kit.storage.delegate = edits
            typeset.onEdit = { [weak portable] in portable?.processEdit(range: $0, delta: $1, characters: $2, attributes: $3) }
            for editor in [native, portable] { editor.alignsParagraphsByWritingDirection = alignment }
            for index in 0..<150 {
                let step = self.step(&random, words, length: native.length), note = "seed \(seed) round \(round) step \(index) \(step)"
                if turns(native.string), step.isPress || step.movesByCaret && isWrapped(native) { continue }
                for editor in [native, portable] {
                    apply(step, to: editor, attachment)
                    editor.typingAttributes[.font] = Editor.font
                }
                if breaksDiffer(in: native.string) { break }
                compared += 1
                XCTAssertEqual(portable.string, native.string, note)
                XCTAssertEqual(portable.selection, native.selection, note)
                XCTAssertEqual(portable.markedRange, native.markedRange, note)
                XCTAssertEqual([portable.history.canUndo, portable.history.canRedo], [native.history.canUndo, native.history.canRedo], note)
                XCTAssertEqual(portable.scrollOffset, native.scrollOffset, accuracy: 0.05, note)
                let caret = native.caretRect(at: native.head), other = portable.caretRect(at: portable.head)
                if turns(native.string) {
                    let index = min(native.head, native.length - 1)
                    XCTAssertEqual(typeset.line(at: index).range, kit.line(at: index).range, note)
                    XCTAssertEqual(typeset.glyphOrigin(at: index).x, kit.glyphOrigin(at: index).x, accuracy: 1, note)
                } else {
                    XCTAssertEqual(caret.minX, other.minX, accuracy: 0.05, note)
                }
                for (one, two) in [(caret.minY, other.minY), (caret.maxY, other.maxY)] { XCTAssertEqual(one, two, accuracy: 0.05, note) }
                guard portable.string == native.string, portable.selection == native.selection, testRun?.failureCount == 0 else { return compared }
            }
        }
        return compared
    }

    func testBothLayoutsGiveTheSameEditing() {
        XCTAssertGreaterThan(compare(Self.latin, seed: 1, alignment: false), 900)
        XCTAssertGreaterThan(compare(Self.latin, seed: 40, alignment: true), 900)
    }

    func testBothLayoutsGiveTheSameEditingInBothDirections() {
        XCTAssertGreaterThan(compare(Self.bidi, seed: 80, alignment: true), 900)
        XCTAssertGreaterThan(compare(Self.bidi + Self.latin, seed: 120, alignment: true), 900)
    }
}
