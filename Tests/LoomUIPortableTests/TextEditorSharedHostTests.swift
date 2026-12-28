import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class TextEditorSharedHostTests: XCTestCase {
    private final class ProbeEditor: LoomTextEditor {
        var events: [String] = []
        var invalidations: [CGRect?] = []

        init(_ layout: TextEditorLayout) {
            super.init(layout, history: TextEditorUndoStack(), attributes: [:], substitutions: .init(quote: false, dash: false, correction: false, replacement: false))
            caretBlinkInterval = 0
        }

        override func didAttach(to _: LoomView) { events.append("attach") }
        override func didDetach(from _: LoomView) { events.append("detach") }
        override func display(_ base: [TextEditorPaint]?, caret _: [TextEditorPaint], invalidating area: CGRect?) {
            if base != nil { invalidations.append(area) }
        }
    }

    func testEndStopsBeforeTheWholeLineBreak() {
        let editor = ProbeEditor(TextEditorTypesetterLayout(TextEditorSample.plain("a\r\nb\rc\nd\u{2028}e\u{2029}f\r"), width: 200))
        for (start, end) in [(0, 1), (3, 4), (5, 6), (7, 8), (9, 10), (11, 12), (13, 13)] {
            editor.select(NSRange(start))
            XCTAssertTrue(editor.performAction("moveToEndOfLine:", sender: nil))
            XCTAssertEqual(editor.selection, NSRange(end))
        }
    }

    func testWritingDirectionResolutionAndParagraphAlignmentRules() {
        XCTAssertFalse(LoomWritingDirection.resolvesRightToLeft(""))
        XCTAssertFalse(LoomWritingDirection.resolvesRightToLeft("hello 123"))
        XCTAssertFalse(LoomWritingDirection.resolvesRightToLeft("hi و 2026"))
        XCTAssertTrue(LoomWritingDirection.resolvesRightToLeft("سلام hello"))
        XCTAssertTrue(LoomWritingDirection.resolvesRightToLeft("2026 שלום"))
        XCTAssertTrue(LoomWritingDirection.resolvesRightToLeft("\u{200F}123"))
        XCTAssertFalse(LoomWritingDirection.resolvesRightToLeft("\u{2067}שלום\u{2069} hello"))
        XCTAssertFalse(LoomWritingDirection.resolvesRightToLeft(String(repeating: "1 ", count: 80) + "abc שלום"))
        XCTAssertTrue(LoomWritingDirection.resolvesRightToLeft(String(repeating: "1 ", count: 80) + "שלום abc"))

        var forcedLeft = TextEditorParagraphStyle()
        forcedLeft.baseIsRightToLeft = false
        XCTAssertFalse(LoomWritingDirection.isRightToLeft("שלום", style: forcedLeft))
        var forcedRight = TextEditorParagraphStyle()
        forcedRight.baseIsRightToLeft = true
        XCTAssertTrue(LoomWritingDirection.isRightToLeft("hello", style: forcedRight))

        let storage = NSMutableAttributedString(string: "hello\nשלום")
        XCTAssertEqual(LoomWritingDirection.paragraphIsRightToLeft(storage, at: 0), false)
        XCTAssertEqual(LoomWritingDirection.paragraphIsRightToLeft(storage, at: 6), true)
        XCTAssertNil(LoomWritingDirection.paragraphIsRightToLeft(NSAttributedString(string: ""), at: 0))

        let first = NSRange(location: 0, length: 6), second = NSRange(location: 6, length: 4)
        XCTAssertTrue(LoomWritingDirection.paragraphAlignmentChanges(in: storage, paragraph: first, rightToLeft: false).isEmpty)
        let toRight = LoomWritingDirection.paragraphAlignmentChanges(in: storage, paragraph: second, rightToLeft: true)
        XCTAssertEqual(toRight.map(\.range), [second])
        for change in toRight { storage.addAttribute(.paragraphStyle, value: change.value, range: change.range) }
        XCTAssertTrue(LoomWritingDirection.paragraphAlignmentChanges(in: storage, paragraph: second, rightToLeft: true).isEmpty)
        let backToNatural = LoomWritingDirection.paragraphAlignmentChanges(in: storage, paragraph: second, rightToLeft: false)
        XCTAssertEqual(backToNatural.map(\.range), [second])
    }

    func testSharedLayoutDefaultsAndExternalStorageObservation() {
        let laid = TextEditorTypesetterLayout(width: 180, padding: 6)
        var edits: [(NSRange, Int, Bool, Bool)] = []
        laid.onEdit = { edits.append(($0, $1, $2, $3)) }
        laid.storage.replaceCharacters(in: NSRange(location: 0, length: 0), with: "hi\nשלום")
        XCTAssertEqual(edits.count, 1)
        XCTAssertEqual(edits[0].0, NSRange(location: 0, length: 7))
        XCTAssertEqual(edits[0].1, 7)
        XCTAssertTrue(edits[0].2)
        XCTAssertFalse(laid.isRightToLeft(at: 0))
        XCTAssertTrue(laid.isRightToLeft(at: 3))

        let rightAttrs = laid.aligned([:], toRight: true)
        let emptyRight = laid.emptyLine(rightAttrs)
        XCTAssertEqual(emptyRight.edge, .right)
        XCTAssertEqual(emptyRight.padding, 6)
        XCTAssertEqual(emptyRight.width, 180)
        XCTAssertEqual(laid.emptyLine(laid.aligned(rightAttrs, toRight: false)).edge, .left)

        let attachment = LoomTextInlineAttachment(identifier: "a", size: CGSize(width: 12, height: 14), baselineOffset: 2, text: "x")
        laid.replace(NSRange(location: 0, length: 0), with: NSAttributedString(string: "\u{FFFC}", attributes: [.attachment: attachment]))
        let found = laid.attachments(in: NSRange(location: 0, length: laid.text.length))
        XCTAssertEqual(found.count, 1)
        XCTAssertTrue(found[0].value === attachment)
        XCTAssertEqual(found[0].text, "x")
        XCTAssertEqual(found[0].range, NSRange(location: 0, length: 1))
    }

    func testSharedEditorHostLifecycleRefreshAndPaste() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 160, height: 80), trust: .app)
        let editor = ProbeEditor(TextEditorTypesetterLayout(width: 160))
        editor.attach(to: view)
        XCTAssertTrue(editor.view === view)
        XCTAssertEqual(editor.events, ["attach"])
        XCTAssertEqual(editor.viewport, CGSize(width: 160, height: 80))
        for point in [CGPoint(x: 10, y: 10), CGPoint(x: 300, y: 10)] {
            XCTAssertEqual(editor.isVisible(point), view.visibleRect.contains(point))
        }
        let pointer = InputEventStub()
        pointer.locationInWindow = CGPoint(x: 24, y: 12)
        XCTAssertEqual(editor.location(of: pointer), view.convert(pointer.locationInWindow, from: nil))

        editor.invalidations = []
        editor.setAttributedText(NSAttributedString(string: "hello"), undoable: false)
        XCTAssertEqual(editor.string, "hello")
        XCTAssertTrue(editor.invalidations.contains(where: { $0 == nil }))

        editor.select(NSRange(location: 5, length: 0))
        XCTAssertTrue(editor.insertPasted(NSAttributedString(string: " world")))
        XCTAssertEqual(editor.string, "hello world")

        editor.isEditable = false
        XCTAssertFalse(editor.insertPasted(NSAttributedString(string: "!")))
        XCTAssertEqual(editor.string, "hello world")

        editor.detach()
        XCTAssertNil(editor.view)
        XCTAssertEqual(editor.events, ["attach", "detach"])
        XCTAssertNil(view.onHostLayout)
        XCTAssertNil(view.onKeyboardFocus)
    }
}
