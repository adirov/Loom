import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class TextEditorTests: XCTestCase {
    func testTypingIsOneUndoStepUntilTheCaretMoves() {
        let editor = GridEditor()
        editor.type("abc")
        editor.send("moveLeft:")
        editor.type("x")
        XCTAssertEqual(editor.string, "abxc")
        editor.send("undo:")
        XCTAssertEqual(editor.string, "abc")
        editor.send("undo:")
        XCTAssertEqual(editor.string, "")
        XCTAssertFalse(editor.send("undo:"))
        editor.send("redo:", "redo:")
        XCTAssertEqual(editor.string, "abxc")
        XCTAssertFalse(editor.send("redo:"))
    }

    func testDeletionsJoinAndAnEditAfterUndoDropsTheRedoSteps() {
        let editor = GridEditor("one two")
        editor.send("deleteBackward:", "deleteBackward:", "deleteBackward:")
        XCTAssertEqual(editor.string, "one ")
        editor.send("undo:")
        XCTAssertEqual(editor.string, "one two")
        editor.type("!")
        XCTAssertEqual(editor.allowsAction("redo:"), false)
        editor.send("deleteWordBackward:", "deleteWordBackward:")
        XCTAssertEqual(editor.string, "")
    }

    func testBackspaceErasesOneSignOfASyllableAndDeleteAllOfThem() {
        for (text, kept) in ["\u{915}\u{93F}": 1, "\u{E17}\u{E35}\u{E48}": 2, "\u{645}\u{651}\u{64E}": 2, "\u{645}\u{6CC}\u{200C}": 2, "e\u{301}": 0, "🇷🇺": 0] {
            let editor = GridEditor(text)
            editor.send("deleteBackward:")
            XCTAssertEqual(editor.length, kept, text)
            editor.send("undo:")
            XCTAssertEqual(Array(editor.string.utf16), Array(text.utf16), text)
            editor.send("moveToBeginningOfDocument:", "deleteForward:")
            XCTAssertEqual(editor.length, text.dropFirst().utf16.count, text)
        }
    }

    func testTheUndoStackKeepsALimitedNumberOfSteps() {
        let editor = GridEditor()
        for _ in 0..<(TextEditorUndoStack.limit + 5) { editor.replace(NSRange(0), with: NSAttributedString(string: "a")) }
        while editor.send("undo:") {}
        XCTAssertEqual(editor.string, "aaaaa")
    }

    func testRemovingAnEditorReleasesOnlyItsUndoActions() {
        let stack = TextEditorUndoStack(), editor = GridEditor()
        var owner: NSObject? = NSObject()
        weak var held = owner
        var performed = false
        stack.beginUndoGrouping()
        stack.register(for: editor) { [owner] _ in XCTFail(String(describing: owner)) }
        stack.register { performed = true }
        stack.endUndoGrouping()
        owner = nil
        XCTAssertNotNil(held)
        stack.removeActions(of: editor)
        XCTAssertNil(held)
        stack.undo()
        XCTAssertTrue(performed)
    }

    func testHistoryCanBeLockedAndReportsAppliedSteps() {
        let editor = GridEditor()
        editor.type("one")
        var allows = false
        var applied = 0
        editor.allowsHistoryChanges = { allows }
        editor.onHistoryApplied = { applied += 1 }
        XCTAssertFalse(editor.send("undo:"))
        allows = true
        XCTAssertTrue(editor.send("undo:"))
        XCTAssertEqual(editor.string, "")
        XCTAssertEqual(applied, 1)
    }

    func testMovementFollowsCharactersWordsAndParagraphs() {
        let editor = GridEditor("ab \u{1F44D}\u{1F3FD} cd\nef", columns: 20)
        editor.select(NSRange(0))
        editor.send("moveRight:", "moveRight:", "moveRight:", "moveRight:")
        XCTAssertEqual(editor.selection, NSRange(7))
        editor.send("moveWordRightAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(7, 3))
        editor.send("moveLeft:")
        XCTAssertEqual(editor.selection, NSRange(7))
        editor.send("moveToEndOfParagraph:")
        XCTAssertEqual(editor.selection, NSRange(10))
        editor.send("moveParagraphForwardAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(10, 3))
        editor.send("moveToBeginningOfDocumentAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(0, 10))
    }

    func testReadOnlyMovementRejectsPartialSelectorsAndKeepsTheAnchor() {
        let editor = GridEditor("one two")
        editor.isEditable = false
        editor.select(NSRange(3))
        for name in ["moveRight", "moveRight:\0extra", "movepageUp:", "moveWordLeftAndModifySelection"] {
            XCTAssertNil(editor.movement(for: name), name)
        }
        XCTAssertTrue(editor.send("moveToBeginningOfDocumentAndModifySelection:"))
        XCTAssertEqual(editor.selection, NSRange(0, 3))
        XCTAssertTrue(editor.send("moveToEndOfDocumentAndModifySelection:"))
        XCTAssertEqual(editor.selection, NSRange(3, 4))
        XCTAssertEqual(editor.string, "one two")
    }

    func testVerticalMovementKeepsTheColumn() {
        let editor = GridEditor("abcdef\nab\nabcdef")
        editor.select(NSRange(4))
        editor.send("moveDown:")
        XCTAssertEqual(editor.selection, NSRange(9))
        editor.send("moveDown:")
        XCTAssertEqual(editor.selection, NSRange(14))
        editor.send("moveUp:", "moveUp:")
        XCTAssertEqual(editor.selection, NSRange(4))
        editor.send("moveUp:")
        XCTAssertEqual(editor.selection, NSRange(0))
    }

    func testPageMovementKeepsOneLineInViewAndRemembersTheColumnPastAShortLine() {
        let editor = GridEditor("abcd\n1234\nx\n1234\nabcd\n1234")
        editor.size.height = 65
        editor.select(NSRange(3))
        editor.send("pageDown:")
        XCTAssertEqual(editor.selection, NSRange(11))
        editor.send("pageDown:")
        XCTAssertEqual(editor.selection, NSRange(20))
        editor.send("pageUpAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(11, 9))
        editor.send("pageUpAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(3, 17))
        editor.send("pageDownAndModifySelection:", "pageDownAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(20))
        editor.send("moveToEndOfDocument:")
        XCTAssertEqual(editor.selection, NSRange(26))
        editor.send("moveToBeginningOfDocument:")
        XCTAssertEqual(editor.selection, NSRange(0))
    }

    func testPagingWithoutShiftStartsAtTheNearEdgeOfASelection() {
        let editor = GridEditor(String(repeating: "abc\n", count: 12))
        editor.select(NSRange(21))
        editor.send("pageDownAndModifySelection:", "pageUp:")
        XCTAssertEqual(editor.selection, NSRange(5))
        editor.select(NSRange(21))
        editor.send("pageUpAndModifySelection:", "pageDown:")
        XCTAssertEqual(editor.selection, NSRange(37))
    }

    func testPageMovementCountsWrappedLinesAndCanReachATrailingEmptyLine() {
        let editor = GridEditor("abcdefghijklmnopqr\n", columns: 3)
        editor.size.height = 80
        editor.select(NSRange(2))
        editor.send("pageDown:")
        XCTAssertEqual(editor.selection, NSRange(11))
        editor.send("pageDown:")
        XCTAssertEqual(editor.selection, NSRange(19))
        editor.send("pageUp:")
        XCTAssertEqual(editor.selection, NSRange(11))
        editor.size.height = 9
        editor.send("pageUp:")
        XCTAssertEqual(editor.selection, NSRange(8))
        editor.size.height = 200
        editor.send("pageUp:")
        XCTAssertEqual(editor.selection, NSRange(2))
        editor.send("pageUp:")
        XCTAssertEqual(editor.selection, NSRange(0))
    }

    func testPageSelectionReturnsToTheSameSideOfAWrap() {
        let editor = GridEditor("abcdefghijklmnopqrst", columns: 4)
        editor.size.height = 60
        editor.select(NSRange(1))
        editor.send("moveToEndOfLine:", "pageDownAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(4, 8))
        XCTAssertEqual(editor.caretRect(at: 12).minY, 40)
        editor.send("pageUpAndModifySelection:")
        XCTAssertEqual(editor.selection, NSRange(4))
        XCTAssertTrue(editor.caretIsUpstream)
    }

    func testTheEndOfAWrappedLineIsUpstream() {
        let editor = GridEditor("abcdefgh", columns: 4)
        editor.select(NSRange(1))
        editor.send("moveToEndOfLine:")
        XCTAssertEqual(editor.selection, NSRange(4))
        XCTAssertTrue(editor.caretIsUpstream)
        XCTAssertEqual(editor.caretRect(at: 4), CGRect(x: 39, y: 0, width: 1, height: 20))
        editor.send("moveToBeginningOfLine:")
        XCTAssertEqual(editor.selection, NSRange(0))
        editor.select(NSRange(4))
        XCTAssertEqual(editor.caretRect(at: 4), CGRect(x: 0, y: 20, width: 1, height: 20))
        editor.pointer(.primaryDown, 200, 10)
        editor.pointer(.primaryUp, 200, 10)
        XCTAssertEqual(editor.selection, NSRange(4))
        XCTAssertTrue(editor.caretIsUpstream)
    }

    func testPointerSelectsCharactersWordsAndParagraphs() {
        let editor = GridEditor("one two\nsix", columns: 20)
        editor.pointer(.primaryDown, 11, 5)
        editor.pointer(.primaryDragged, 59, 5)
        editor.pointer(.primaryUp, 59, 5)
        XCTAssertEqual(editor.selection, NSRange(1, 5))
        editor.pointer(.primaryDown, 5, 25, modifiers: .shift)
        XCTAssertEqual(editor.selection, NSRange(1, 7))
        editor.pointer(.primaryDown, 58, 5, clicks: 2)
        XCTAssertEqual(editor.selection, NSRange(4, 3))
        editor.pointer(.primaryDragged, 11, 5, clicks: 2)
        XCTAssertEqual(editor.selection, NSRange(0, 7))
        editor.pointer(.primaryUp, 11, 5)
        editor.pointer(.primaryDown, 11, 5, clicks: 3)
        XCTAssertEqual(editor.selection, NSRange(0, 8))
    }

    func testAPressInTheSelectionDragsItAfterThreePoints() {
        let editor = GridEditor("one two three", columns: 20)
        editor.select(NSRange(4, 4))
        editor.pointer(.primaryDown, 55, 10)
        editor.pointer(.primaryDragged, 57, 10)
        XCTAssertNil(editor.dragged)
        editor.pointer(.primaryDragged, 59, 10)
        XCTAssertEqual(editor.dragged, "two ")
        XCTAssertEqual(editor.dropAction(at: CGPoint(x: 1, y: 10), offer: LoomTextDropOffer(copy: true, move: true), fromSelf: true), .move)
        XCTAssertEqual(editor.base.last, .caret(CGRect(x: 0, y: 0, width: 1, height: 20)))
        XCTAssertTrue(editor.drop(.move, at: CGPoint(x: 1, y: 10), fromSelf: true))
        XCTAssertEqual(editor.string, "two one three")
        XCTAssertEqual(editor.selection, NSRange(0, 4))
        editor.send("undo:")
        XCTAssertEqual(editor.string, "one two three")
    }

    func testAReplacedSelectionCannotBeDroppedButAnOutsideCopyStillWorks() {
        let editor = GridEditor("one two")
        let start = CGPoint(x: 1, y: 10), offer = LoomTextDropOffer(copy: true)
        editor.select(NSRange(4, 3))
        editor.pointer(.primaryDown, 55, 10)
        editor.pointer(.primaryDragged, 25, 10)
        XCTAssertEqual(editor.dropAction(at: start, offer: offer, fromSelf: true), .copy)
        editor.setAttributedText(NSAttributedString(string: "changed"))
        XCTAssertNil(editor.dropCaretIndex)
        XCTAssertEqual(editor.dropAction(at: start, offer: offer, fromSelf: true), .none)
        XCTAssertNil(editor.dropCaretIndex)
        XCTAssertFalse(editor.drop(.copy, at: start, fromSelf: true) { NSAttributedString(string: "two") })
        XCTAssertTrue(editor.drop(.copy, at: start, fromSelf: false) { NSAttributedString(string: "new ") })
        XCTAssertEqual(editor.string, "new changed")
    }

    func testAReleasedPressInTheSelectionPlacesTheCaret() {
        let editor = GridEditor("one two", columns: 20)
        editor.select(NSRange(0, 7))
        editor.pointer(.primaryDown, 31, 10)
        XCTAssertEqual(editor.selection, NSRange(0, 7))
        editor.pointer(.primaryUp, 31, 10)
        XCTAssertEqual(editor.selection, NSRange(3))
    }

    func testACompositionIsUnderlinedAndCommitsAsOneStep() {
        let editor = GridEditor("ab")
        editor.mark("k", selecting: NSRange(1), replacing: .none)
        editor.mark("\u{304B}\u{306A}", selecting: NSRange(0, 1), replacing: .none)
        XCTAssertEqual(editor.string, "ab\u{304B}\u{306A}")
        XCTAssertEqual(editor.markedRange, NSRange(2, 2))
        XCTAssertEqual(editor.selection, NSRange(2, 1))
        XCTAssertEqual(editor.grid.underlines.map(\.range), [NSRange(2, 2), NSRange(2, 1)])
        XCTAssertEqual(editor.grid.underlines.map(\.style), [.marked, .clause])
        editor.insert("\u{4EEE}\u{540D}", replacing: .none)
        XCTAssertEqual(editor.string, "ab\u{4EEE}\u{540D}")
        XCTAssertEqual(editor.markedRange, .none)
        XCTAssertTrue(editor.grid.underlines.isEmpty)
        editor.send("undo:")
        XCTAssertEqual(editor.string, "ab")
        XCTAssertEqual(editor.selection, NSRange(2))
        editor.send("redo:")
        XCTAssertEqual(editor.string, "ab\u{4EEE}\u{540D}")
    }

    func testPasteCommitsAComposedMarkBeforeThePasteStep() {
        let editor = GridEditor("ab")
        editor.mark("e\u{301}", selecting: .none, replacing: NSRange(1))
        XCTAssertTrue(editor.insertPasted(NSAttributedString(string: "!")))
        XCTAssertEqual(editor.string, "ae\u{301}!b")
        editor.send("undo:")
        XCTAssertEqual(editor.string, "ae\u{301}b")
        editor.send("undo:")
        XCTAssertEqual(editor.string, "ab")
    }

    func testAnEmptyMarkCancelsAndARefusedCommitRestoresTheText() {
        let editor = GridEditor("hello")
        editor.select(NSRange(1, 3))
        editor.mark("x", selecting: NSRange(1), replacing: .none)
        XCTAssertEqual(editor.string, "hxo")
        editor.mark("", selecting: NSRange(0), replacing: .none)
        XCTAssertEqual(editor.string, "hello")
        XCTAssertEqual(editor.selection, NSRange(1, 3))
        editor.shouldChangeText = { _, _ in false }
        editor.mark("y", selecting: NSRange(1), replacing: .none)
        editor.unmark()
        XCTAssertEqual(editor.string, "hello")
        XCTAssertEqual(editor.allowsAction("undo:"), false)
    }

    func testAnOutsideEditMovesTheSelectionAndClearsTheHistory() {
        let editor = GridEditor()
        editor.type("draft")
        editor.mark("ab", selecting: NSRange(2), replacing: .none)
        editor.grid.replace(NSRange(0, 1), with: NSAttributedString(string: "the d"))
        XCTAssertEqual(editor.markedRange, NSRange(9, 2))
        editor.unmark()
        XCTAssertEqual(editor.string, "the draftab")
        editor.send("undo:")
        XCTAssertEqual(editor.string, "the draft")
        XCTAssertFalse(editor.send("undo:"))
        editor.mark("ab", selecting: NSRange(2), replacing: .none)
        editor.grid.replace(NSRange(0, 11), with: NSAttributedString(string: "new"))
        XCTAssertEqual(editor.markedRange, .none)
        XCTAssertEqual(editor.selection, NSRange(3))
    }

    func testASelectionPaintsItsLinesAndACaretMoveRedrawsLittle() {
        let editor = GridEditor("abcdefgh\nab", columns: 4)
        editor.select(NSRange(2, 8))
        XCTAssertEqual(editor.base, [
            .selection(CGRect(x: 20, y: 0, width: 20, height: 20), focused: true), .selection(CGRect(x: 0, y: 20, width: 40, height: 20), focused: true),
            .selection(CGRect(x: 0, y: 40, width: 10, height: 20), focused: true), .text(.zero),
        ])
        XCTAssertTrue(editor.caret.isEmpty)
        editor.select(NSRange(0))
        editor.send("moveRight:")
        XCTAssertEqual(editor.caret, [.caret(CGRect(x: 10, y: 0, width: 1, height: 20))])
        XCTAssertEqual(editor.invalidatedArea, CGRect(x: -2, y: -2, width: 15, height: 24))
        editor.blinkCaret()
        XCTAssertTrue(editor.caret.isEmpty)
        editor.type("x")
        XCTAssertNil(editor.invalidatedArea)
    }

    func testTheCaretStaysVisibleWhenTheEditorScrolls() {
        let editor = GridEditor()
        editor.size.height = 50
        editor.scrollsWithinBounds = true
        editor.type("1\n2\n3\n4")
        XCTAssertEqual(editor.maximumScrollOffset, 30)
        XCTAssertEqual(editor.scrollOffset, 30)
        XCTAssertEqual(editor.caretRect(at: 7), CGRect(x: 10, y: 30, width: 1, height: 20))
        editor.send("moveToBeginningOfDocument:")
        XCTAssertEqual(editor.scrollOffset, 0)
        XCTAssertTrue(editor.handleScrollWheel(InputEventStub(dy: -12)))
        XCTAssertEqual(editor.scrollOffset, 12)
        editor.scrollBounceDuration = 0
        _ = editor.handleScrollWheel(InputEventStub(dy: 40, phase: .began))
        XCTAssertLessThan(editor.scrollOffset, 0)
        _ = editor.handleScrollWheel(InputEventStub(phase: .ended))
        XCTAssertEqual(editor.scrollOffset, 0)
        editor.scrollsWithinBounds = false
        editor.send("moveToEndOfDocument:")
        XCTAssertEqual(editor.revealed, CGRect(x: 10, y: 60, width: 1, height: 20))
    }

    func testAMisspelledWordIsMarkedWhenTheCaretLeavesIt() {
        let editor = GridEditor(columns: 20)
        editor.isContinuousSpellCheckingEnabled = true
        editor.misspellings = [NSRange(0, 3)]
        editor.type("teh")
        XCTAssertNil(editor.spellingMark(at: 0))
        editor.type(" ")
        XCTAssertEqual(editor.spellingMark(at: 0), .spelling)
        XCTAssertTrue(editor.base.contains { if case .flags(.spelling, let dots) = $0 { return dots.count == 7 } else { return false } })
        let menu = editor.menu(at: CGPoint(x: 15, y: 5), guesses: { _ in ["the"] }, lookUpTitle: { $0 })
        XCTAssertEqual(menu.misspelling?.word, "teh")
        XCTAssertEqual(menu.lookUp?.range, NSRange(0, 3))
        editor.apply(TextEditorSpellingChoice(range: NSRange(0, 3), word: "teh", replacement: "the"))
        XCTAssertEqual(editor.string, "the ")
    }

    func testReplacingDashesInTheTextIsOneStep() {
        let editor = GridEditor("a--b--c")
        editor.dashes = [NSRange(1, 2), NSRange(4, 2)]
        editor.send("replaceDashesInSelection:")
        XCTAssertEqual(editor.string, "a\u{2014}b\u{2014}c")
        XCTAssertEqual(editor.selection, NSRange(5))
        editor.send("undo:")
        XCTAssertEqual(editor.string, "a--b--c")
        editor.select(NSRange(0, 1))
        editor.send("uppercaseWord:")
        XCTAssertEqual(editor.string, "A--b--c")
    }

    func testCopyingPutsTheTextOfAttachmentsOnTheClipboard() {
        let editor = GridEditor("a b", columns: 20)
        var reported: [CGRect] = []
        editor.onAttachmentFrames = { reported = $0.map(\.frame) }
        editor.select(NSRange(1, 1))
        XCTAssertTrue(editor.insertAttachment(LoomTextInlineAttachment(identifier: "face", size: GridTextLayout.cell, text: "(face)")))
        XCTAssertNil(editor.typingAttributes[.attachment])
        XCTAssertEqual(editor.attachmentFrames.map(\.frame), [CGRect(x: 10, y: -5, width: 10, height: 20)])
        XCTAssertEqual(reported, editor.attachmentFrames.map(\.frame))
        XCTAssertEqual(editor.allowsAction("paste:"), false)
        editor.send("selectAll:", "cut:")
        XCTAssertEqual(editor.clipboard?.string, "a(face)b")
        XCTAssertEqual(editor.string, "")
        editor.send("paste:")
        XCTAssertEqual(editor.string, "a(face)b")
        editor.isEditable = false
        XCTAssertEqual(editor.allowsAction("paste:"), false)
        XCTAssertFalse(editor.send("paste:"))
    }

    func testAccessibilityReadsLinesAndRects() {
        let editor = GridEditor("abcdef\n", columns: 4)
        XCTAssertEqual(editor.accessibility.lines, [NSRange(0, 4), NSRange(4, 3), NSRange(7)])
        XCTAssertEqual(editor.accessibilityRect(for: NSRange(2, 4)), CGRect(x: 0, y: 0, width: 40, height: 40))
        XCTAssertEqual(editor.rect(for: NSRange(2, 4))?.range, NSRange(2, 2))
        XCTAssertEqual(editor.accessibilityRange(at: CGPoint(x: 11, y: 25)), NSRange(5, 1))
        editor.setAttributedText(NSAttributedString(string: ""))
        XCTAssertEqual(editor.accessibility.lines, [NSRange(0)])
    }
}
