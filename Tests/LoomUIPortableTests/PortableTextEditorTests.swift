#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableTextEditorTests: XCTestCase {
    private let window = LoomViewWindow(size: CGSize(width: 300, height: 200))
    private var view: LoomView!
    private var editor: LoomTypesetEditor!

    override func setUpWithError() throws {
        view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), frame: CGRect(x: 20, y: 10, width: 200, height: 100), trust: .app)
        window.root.addSubview(view)
        editor = LoomTypesetEditor()
        editor.caretBlinkInterval = 0
        editor.attach(to: view)
        window.makeFirstResponder(view)
    }

    override func tearDown() {
        editor.detach()
        LoomTypesetEditor.copiesText = { _ in false }
        LoomTypesetEditor.dragsText = { _ in }
        LoomTypesetEditor.pastesText = { nil }
    }

    private var page: LoomView { view.subviews.compactMap { $0 as? LoomView }[0] }
    private var shapes: [LoomHostView] { view.subviews.filter { !($0 is LoomView) } }

    private var layout: LoomHostTextLayout? { page.elements(where: { $0.kind == .text }).first.flatMap { page.hostText($0.style.spans)?.layout } }
    private var drawn: String? { layout.map { layout in layout.lines.map { layout.string.substring(with: $0.characterRange) }.joined() } }

    @discardableResult
    private func key(_ name: String, _ modifiers: LoomModifierFlags = []) -> Bool {
        let event = InputEventStub()
        (event.eventKind, event.eventModifiers, event.keyCode, event.eventWindow) = (.keyDown, modifiers, LoomKeyNames.code(of: name) ?? 0, window)
        if name.count == 1 { event.charactersIgnoringModifiers = name }
        return window.send(event)
    }

    @discardableResult
    private func pointer(_ kind: LoomEventKind, at index: Int, clicks: Int = 1, moved: CGFloat = 0, modifiers: LoomModifierFlags = []) -> Bool {
        let caret = editor.caretRect(at: index), event = InputEventStub()
        (event.eventKind, event.clickCount, event.eventWindow) = (kind, clicks, window)
        event.eventModifiers = modifiers
        event.locationInWindow = view.convert(CGPoint(x: caret.minX + moved, y: caret.midY), to: nil)
        return window.send(event)
    }

    private let main = LoomModifierFlags.command
    private let word: LoomModifierFlags = LoomSystem.current == .mac ? .option : .command

    func testKeysReachTheFocusedEditor() {
        editor.insert("one two", replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(key("left"))
        XCTAssertTrue(key("backspace"))
        XCTAssertEqual(editor.string, "one to")
        XCTAssertTrue(key("enter"))
        XCTAssertEqual(editor.string, "one t\no")
        XCTAssertTrue(key("a", main))
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 7))
        XCTAssertFalse(key("escape"))
        editor.keyHandler = { $0.keyCode == LoomKeyNames.code(of: "enter") }
        XCTAssertTrue(key("enter"))
        XCTAssertEqual(editor.string, "one t\no")
        window.makeFirstResponder(nil)
        XCTAssertFalse(key("backspace"))
    }

    func testAViewSpeaksWithTheLabelOfItsEditor() {
        view.setAccessibilityLabel("Message")
        XCTAssertEqual(editor.accessibility.label, "Message")
        XCTAssertEqual(view.accessibilityLabel(), "Message")
        editor.detach()
        XCTAssertNil(view.accessibilityLabel())
        view.setAccessibilityLabel("Page")
        XCTAssertEqual(view.accessibilityLabel(), "Page")
        XCTAssertEqual(editor.accessibility.label, "Message")
    }

    func testKeysTakeOneWordOfATextWithoutSpaces() {
        editor.insert("我们周末去公园散步", replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(key("backspace", word))
        XCTAssertEqual(editor.string, "我们周末去公园")
        XCTAssertTrue(key("z", main))
        XCTAssertEqual(editor.string, "我们周末去公园散步")
        editor.select(NSRange(location: 2, length: 0))
        XCTAssertTrue(key("delete", word))
        XCTAssertEqual(editor.string, "我们去公园散步")
        XCTAssertTrue(key("right", word))
        XCTAssertEqual(editor.selection, NSRange(location: 3, length: 0))
        XCTAssertTrue(key("right", word.union(.shift)))
        XCTAssertEqual(editor.selection, NSRange(location: 3, length: 2))
        XCTAssertTrue(key("left", word))
        XCTAssertTrue(key("left", word))
        XCTAssertEqual(editor.selection, NSRange(location: 2, length: 0))
        pointer(.primaryDown, at: 5, clicks: 2)
        pointer(.primaryUp, at: 5, clicks: 2)
        XCTAssertEqual(editor.selection, NSRange(location: 5, length: 2))
    }

    func testWordDeletionStopsAtTheLineBreak() {
        for (text, caret, command, result) in [("one\r\ntwo", 5, "backspace", "onetwo"), ("one\ntwo", 3, "delete", "onetwo"),
                                               ("one\n\ntwo", 5, "backspace", "one\ntwo"), ("one\n  two", 6, "backspace", "one\ntwo"), ("one\r\ntwo", 4, "delete", "one\rtwo")] {
            editor.setAttributedText(NSAttributedString(string: text))
            editor.select(NSRange(caret))
            XCTAssertTrue(key(command, word))
            XCTAssertEqual(editor.string, result)
        }
    }

    func testAWordGoesWithTheSpaceBehindItOnWindowsOnly() {
        let windows = LoomSystem.current == .windows
        editor.insert("one two three", replacing: NSRange(location: NSNotFound, length: 0))
        editor.select(NSRange(location: 0, length: 0))
        key("right", word)
        XCTAssertEqual(editor.selection, NSRange(location: windows ? 4 : 3, length: 0))
        key("right", word.union(.shift))
        XCTAssertEqual(editor.selectedText, windows ? "two " : " two")
        key("left", word.union(.shift))
        XCTAssertEqual(editor.selection, NSRange(location: windows ? 4 : 3, length: windows ? 0 : 1))
        editor.select(NSRange(location: 0, length: 0))
        key("delete", word)
        XCTAssertEqual(editor.string, windows ? "two three" : " two three")
        key("z", main)
        XCTAssertEqual(editor.string, "one two three")
    }

    func testAHandlerOfTheWindowComesBeforeTheEditor() {
        let owner = NSObject()
        window.router.setKey(LoomKeyNames.code(of: "enter") ?? 0, with: owner, priority: .modal, modifiers: nil) { _ in .invoked }
        XCTAssertTrue(key("enter"))
        XCTAssertEqual(editor.string, "")
    }

    func testCopyCutPasteAndUndo() {
        var copied: [String] = []
        LoomTypesetEditor.copiesText = { copied.append($0); return true }
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        editor.select(NSRange(location: 0, length: 3))
        key("c", main)
        key("x", main)
        XCTAssertEqual(copied, ["one", "one"])
        XCTAssertEqual(editor.string, " two")
        editor.paste("1")
        XCTAssertEqual(editor.string, "1 two")
        key("z", main)
        key("z", main)
        XCTAssertEqual(editor.string, "one two")
        key("z", main.union(.shift))
        XCTAssertEqual(editor.string, " two")
        view.copyAttributedText = { copied.append("rich " + $0.string); return true }
        key("a", main)
        key("c", main)
        XCTAssertEqual(copied.last, "rich  two")
    }

    func testThePasteCommandInsertsTheTextOfTheHost() {
        _ = editor.performCommand("paste:")
        XCTAssertEqual(editor.string, "")
        LoomTypesetEditor.pastesText = { "pasted" }
        _ = editor.performCommand("paste:")
        XCTAssertEqual(editor.string, "pasted")
        key("z", main)
        XCTAssertEqual(editor.string, "")
        _ = editor.performCommand("paste:")
        editor.isEditable = false
        _ = editor.performCommand("paste:")
        XCTAssertEqual(editor.string, "pasted")
    }

    func testAnAppThatChangesTheTextItselfKeepsItsUndoSteps() {
        func write(_ text: String, before: String) {
            editor.registerUndo { write(before, before: text) }
            editor.editedText.text.setAttributedString(NSAttributedString(string: text, attributes: editor.typingAttributes))
        }
        editor.insert("typed", replacing: NSRange(location: NSNotFound, length: 0))
        write("one", before: "typed")
        write("two", before: "one")
        key("z", main)
        XCTAssertEqual(editor.string, "one")
        key("z", main)
        XCTAssertEqual(editor.string, "typed")
        key("z", main.union(.shift))
        key("z", main.union(.shift))
        XCTAssertEqual(editor.string, "two")
        XCTAssertFalse(editor.isApplyingHistory)
        editor.clearHistory()
        key("z", main)
        XCTAssertEqual(editor.string, "two")
    }

    func testAnAppMeasuresAndFindsTextInTheEditor() throws {
        editor.insert("one two\nthree", replacing: NSRange(location: NSNotFound, length: 0))
        let text = editor.editedText
        XCTAssertEqual(text.lines.map(\.range), [NSRange(location: 0, length: 8), NSRange(location: 8, length: 5)])
        let word = try XCTUnwrap(text.segments(of: NSRange(location: 4, length: 3)).first?.bounds)
        XCTAssertEqual(text.index(at: CGPoint(x: word.minX + 1, y: word.midY)), 4)
        XCTAssertEqual(text.range(in: text.usedRect), NSRange(location: 0, length: 13))
        XCTAssertEqual(text.segments(of: NSRange(location: 6, length: 4)).map(\.range), [NSRange(location: 6, length: 2), NSRange(location: 8, length: 2)])
        let height = text.usedRect.height
        text.rules = LoomEditorLineRules(line: { proposed, _ in proposed.insetBy(dx: 10, dy: 0) }, before: { _ in 0 }, after: { $0 < 8 ? 7 : 0 })
        XCTAssertEqual(try XCTUnwrap(text.segments(of: NSRange(location: 0, length: 1)).first).bounds.minX, 10, accuracy: 0.5)
        XCTAssertEqual(text.usedRect.height, height + 7, accuracy: 0.5)
    }

    func testTheCaretOfAnEmptyLineStandsWhereItsFirstLetterAppears() {
        editor.editedText.padding = 5
        editor.editedText.rules = LoomEditorLineRules(line: { proposed, _ in CGRect(x: proposed.minX - 5, y: proposed.minY, width: proposed.width - 5, height: proposed.height) }, before: { _ in 0 }, after: { _ in 0 })
        for start in ["", "one\n"] {
            editor.setAttributedText(NSAttributedString(string: start, attributes: editor.typingAttributes))
            let caret = editor.caretRect(at: start.utf16.count)
            XCTAssertEqual(caret.minX, 0)
            editor.insert("M", replacing: NSRange(location: start.utf16.count, length: 0))
            XCTAssertEqual(editor.caretRect(at: start.utf16.count).origin, caret.origin)
        }
    }

    func testAPressSelectsAndKeepsTheDragOutsideTheView() {
        editor.setAttributedText(NSAttributedString(string: "one two three", attributes: editor.typingAttributes))
        window.makeFirstResponder(nil)
        pointer(.primaryDown, at: 4)
        XCTAssertIdentical(window.focusTarget, view)
        XCTAssertTrue(window.isPressingText)
        pointer(.primaryDragged, at: 7)
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
        pointer(.primaryDragged, at: 0, moved: -30)
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 4))
        pointer(.primaryUp, at: 0, moved: -30)
        XCTAssertFalse(window.isPressingText)
        pointer(.primaryDown, at: 5, clicks: 2)
        pointer(.primaryUp, at: 5, clicks: 2)
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
    }

    func testPressesReachTheEditorInsideASlot() throws {
        let host = LoomHostView(), slot = LoomViewSlot(host)
        view.removeFromSuperview()
        view.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        host.addSubview(view)
        let outer = LoomView(document: try LoomCompiler.compile("Media(\"editor\").frame(width: 200, height: 100)"), frame: CGRect(x: 20, y: 10, width: 200, height: 100), media: { _, _ in slot }, trust: .app)
        window.root.addSubview(outer)
        outer.updateNow()
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        let place = view.convert(CGPoint(x: editor.caretRect(at: 4).minX, y: editor.caretRect(at: 4).midY), to: nil)
        for policy in [LoomNativeHitPolicy.view, .subviews] {
            slot.hitPolicy = policy
            window.makeFirstResponder(nil)
            XCTAssertIdentical(window.textInput(at: place), view)
            XCTAssertNil(window.focusedTextInput)
            XCTAssertTrue(pointer(.primaryDown, at: 4))
            XCTAssertIdentical(window.focusTarget, view)
            XCTAssertIdentical(window.pressedTextInput, view)
            XCTAssertTrue(pointer(.primaryDragged, at: 7))
            XCTAssertTrue(pointer(.primaryUp, at: 7))
            XCTAssertNil(window.pressedTextInput)
            XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
            editor.select(NSRange(location: 0, length: 0))
        }
        XCTAssertNil(window.textInput(at: CGPoint(x: 10, y: 5)))
        let cover = LoomHostView()
        cover.frame = outer.frame
        window.root.addSubview(cover)
        XCTAssertNil(window.textInput(at: place))
        cover.removeFromSuperview()
        slot.hitPolicy = .none
        XCTAssertNil(window.textInput(at: place))
        XCTAssertFalse(pointer(.primaryDown, at: 4))
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 0))
    }

    func testADragFromOutsideIsLeftToTheOthers() {
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        editor.select(NSRange(location: 1, length: 2))
        XCTAssertFalse(pointer(.primaryDragged, at: 5))
        XCTAssertFalse(pointer(.primaryUp, at: 5))
        XCTAssertEqual(editor.selection, NSRange(location: 1, length: 2))
    }

    private func dragSelection(_ modifiers: LoomModifierFlags = []) {
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        editor.select(NSRange(location: 0, length: 4))
        pointer(.primaryDown, at: 1, modifiers: modifiers)
        pointer(.primaryDragged, at: 5, modifiers: modifiers)
        pointer(.primaryDragged, at: 7, modifiers: modifiers)
    }

    func testTheModifierAtReleaseCopiesAndUndoKeepsTheOriginal() {
        dragSelection()
        pointer(.primaryUp, at: 7, modifiers: main)
        XCTAssertEqual(editor.string, "one twoone ")
        XCTAssertEqual(editor.selection, NSRange(location: 7, length: 4))
        XCTAssertNil(editor.dropCaretIndex)
        XCTAssertNil(editor.draggedRange)
        key("z", main)
        XCTAssertEqual(editor.string, "one two")
        XCTAssertEqual(editor.allowsAction("undo:"), false)
        key("z", [main, .shift])
        XCTAssertEqual(editor.string, "one twoone ")
    }

    func testCopyingWithinTheEditorKeepsAttachments() {
        let face = LoomTextInlineAttachment(identifier: "face", size: CGSize(width: 18, height: 18), text: "(face)")
        editor.insert("ab", replacing: NSRange(location: NSNotFound, length: 0))
        editor.insertAttachment(face)
        editor.select(NSRange(location: 1, length: 2))
        pointer(.primaryDown, at: 2)
        pointer(.primaryDragged, at: 0)
        pointer(.primaryUp, at: 0, modifiers: .option)
        XCTAssertEqual(editor.string, "b\u{fffc}ab\u{fffc}")
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 2))
        XCTAssertEqual(editor.plainString(in: editor.selection), "b(face)")
        XCTAssertIdentical(editor.attributedText.attribute(.attachment, at: 1, effectiveRange: nil) as? LoomTextInlineAttachment, face)
    }

    func testEscapeCancelsOnlyTheDragAndConsumesOnlyOneEscape() {
        dragSelection()
        var escapes = 0
        window.router.setKey(LoomKeyNames.code(of: "escape") ?? 0, with: view, priority: .modal, modifiers: nil) { _ in
            escapes += 1
            return .invoked
        }
        XCTAssertTrue(key("escape"))
        XCTAssertEqual(escapes, 0)
        XCTAssertFalse(window.isPressingText)
        XCTAssertNil(editor.dropCaretIndex)
        pointer(.primaryUp, at: 7)
        XCTAssertEqual(editor.string, "one two")
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 4))
        XCTAssertTrue(key("escape"))
        XCTAssertEqual(escapes, 1)
    }

    func testLosingFocusOrDetachingAbortsAnUnfinishedDrop() {
        dragSelection()
        window.makeFirstResponder(nil)
        XCTAssertFalse(window.isPressingText)
        XCTAssertNil(editor.dropCaretIndex)
        pointer(.primaryUp, at: 7)
        XCTAssertEqual(editor.string, "one two")
        XCTAssertNil(window.focusTarget)
        dragSelection()
        editor.detach()
        XCTAssertFalse(window.isPressingText)
        editor.attach(to: view)
        XCTAssertNil(editor.draggedRange)
        XCTAssertNil(editor.dropCaretIndex)
        pointer(.primaryDown, at: 7)
        pointer(.primaryUp, at: 7)
        XCTAssertEqual(editor.selection, NSRange(location: 7, length: 0))
    }

    func testTheWindowCancelsTheDropBeforeSendingASyntheticRelease() {
        dragSelection()
        XCTAssertTrue(window.isPressingText)
        XCTAssertTrue(window.cancelTextDrag())
        XCTAssertFalse(window.isPressingText)
        XCTAssertFalse(window.cancelTextDrag())
        XCTAssertEqual(editor.string, "one two")
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 4))
        XCTAssertNil(editor.dropCaretIndex)
    }

    func testTheHostGetsTheTextOfADragUntilItEnds() {
        var offers: [String] = []
        LoomTypesetEditor.dragsText = { offers.append($0) }
        dragSelection()
        XCTAssertEqual(offers, ["one "])
        XCTAssertTrue(window.cancelTextDrag())
        XCTAssertEqual(offers, ["one ", ""])
        dragSelection()
        pointer(.primaryUp, at: 7)
        XCTAssertEqual(offers, ["one ", "", "one ", ""])
        XCTAssertEqual(editor.string, "twoone ")
    }

    func testCopyChecksTheDestinationAndNeverRevivesReplacedText() {
        dragSelection()
        editor.shouldChangeText = { _, _ in false }
        pointer(.primaryUp, at: 7, modifiers: main)
        XCTAssertEqual(editor.string, "one two")
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 4))
        editor.shouldChangeText = nil
        dragSelection()
        editor.setAttributedText(NSAttributedString(string: "different"))
        pointer(.primaryUp, at: 7, modifiers: main)
        XCTAssertEqual(editor.string, "different")
        XCTAssertNil(editor.dropCaretIndex)
    }

    func testReleasingTheModifierBeforeTheButtonStillMovesAsOneUndoStep() {
        dragSelection(main)
        pointer(.primaryUp, at: 7)
        XCTAssertEqual(editor.string, "twoone ")
        XCTAssertEqual(editor.selection, NSRange(location: 3, length: 4))
        key("z", main)
        XCTAssertEqual(editor.string, "one two")
    }

    func testACompositionIsUnderlinedCancelledAndCommitted() throws {
        let place = NSRange(location: NSNotFound, length: 0)
        editor.insert("a", replacing: place)
        editor.mark("ni", selecting: NSRange(location: 2, length: 0), replacing: place)
        XCTAssertEqual(editor.markedRange, NSRange(location: 1, length: 2))
        XCTAssertEqual(drawn, "ani")
        XCTAssertEqual(layout?.fills.count, 1)
        XCTAssertEqual(try XCTUnwrap(editor.rect(for: editor.selection)).rect, editor.caretRect(at: 3))
        XCTAssertTrue(key("backspace"))
        XCTAssertEqual(editor.string, "a")
        editor.mark("ni", selecting: place, replacing: place)
        editor.insert("\u{4F60}", replacing: place)
        XCTAssertEqual(editor.string, "a\u{4F60}")
        editor.mark("h", selecting: place, replacing: place)
        window.makeFirstResponder(nil)
        XCTAssertEqual(editor.markedRange.location, NSNotFound)
        XCTAssertEqual(editor.string, "a\u{4F60}h")
    }

    #if !canImport(CoreText)
    func testEveryParagraphIsDrawnWithItsOwnText() throws {
        let text = "one two three\nsecond paragraph that is long enough to wrap\n\nשלום\nlast"
        editor.insert(text, replacing: NSRange(location: NSNotFound, length: 0))
        view.updateNow()
        let shown = try XCTUnwrap(layout)
        XCTAssertGreaterThan(shown.lines.count, 4)
        XCTAssertEqual(shown.pieces.sorted { $0.range.location < $1.range.location }.map(\.text).joined(), text.replacingOccurrences(of: "\n", with: ""))
        XCTAssertEqual(drawn?.filter { $0 != "\n" }, text.filter { $0 != "\n" })
        _ = editor.replace(NSRange(location: 0, length: 14), with: NSAttributedString(string: ""))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(layout).pieces.first?.text.hasPrefix("second"), true)
    }
    #endif

    func testTheSelectionCoversALetterExactlyWhenItIsSelectedWhereDirectionsMix() {
        for text in ["we met דוד ורות today", "שלום we met ורות", "שלום 2026 עולם abc", "abc שלום\ndef", "שלום abc\nעולם def"] {
            editor.setAttributedText(NSAttributedString(string: text, attributes: editor.typingAttributes))
            let letters = (0..<editor.length).filter { (text as NSString).character(at: $0) != 10 }.map { ($0, editor.lines.segments(of: NSRange(location: $0, length: 1))[0].bounds) }
            var wrong: [String] = []
            for start in 0..<editor.length {
                for end in start + 1...editor.length {
                    editor.select(NSRange(location: start, length: end - start))
                    for (unit, box) in letters where editor.pointInSelection(CGPoint(x: box.midX + editor.textInset.width, y: box.midY + editor.textOriginY)) != (start..<end).contains(unit) {
                        wrong.append("\(start)..<\(end) unit \(unit)")
                    }
                }
            }
            XCTAssertEqual(Array(wrong.prefix(5)), [], "\(text): \(wrong.count) wrong")
        }
    }

    func testTheSelectionOfLatinTextKeepsItsRectanglesWhereALineWraps() {
        let text = "one two three" + String(repeating: " ", count: 40) + "four five six seven eight nine ten eleven twelve thirteen"
        editor.setAttributedText(NSAttributedString(string: text, attributes: editor.typingAttributes))
        for start in 0..<editor.length {
            for end in start + 1...editor.length {
                editor.select(NSRange(location: start, length: end - start))
                let rects = editor.selectionRects().map { [$0.minX, $0.maxX, $0.minY] }.flatMap { $0 }
                let before = editor.lines.segments(of: editor.selection).flatMap { [$0.bounds.minX + editor.textInset.width, ($0.continues ? $0.line.maxX : $0.bounds.maxX) + editor.textInset.width, $0.line.minY + editor.textOriginY] }
                guard rects.count == before.count, zip(rects, before).allSatisfy({ abs($0 - $1) < 0.001 }) else { return XCTFail("\(start)..<\(end) \(rects) \(before)") }
            }
        }
    }

    func testAClickPutsTheCaretBesideTheLetterWhereDirectionsMeet() {
        for text in ["we met דוד ורות today", "שלום we met ורות", "שלום 2026 עולם abc", "abc שלום def", "one two three four five six שלום עולם seven eight nine ten טוב"] {
            editor.setAttributedText(NSAttributedString(string: text, attributes: editor.typingAttributes))
            for index in 0..<editor.length where (text as NSString).character(at: index) != 32 {
                let box = editor.lines.segments(of: NSRange(location: index, length: 1))[0].bounds.offsetBy(dx: editor.textInset.width, dy: editor.textOriginY)
                for x in [box.minX + box.width * 0.2, box.maxX - box.width * 0.2] {
                    let point = CGPoint(x: x, y: box.midY), found = editor.index(at: point), upstream = editor.hitIsUpstream(point, found)
                    let caret = editor.caretRectInContainer(at: found, upstream: upstream).offsetBy(dx: editor.textInset.width, dy: editor.textOriginY)
                    XCTAssertLessThanOrEqual(abs(caret.midX - x), box.width * 0.5 + 1, "\(text) \(index) \(x - box.minX)")
                    XCTAssertEqual(caret.midY, box.midY, accuracy: 2, "\(text) \(index) \(x - box.minX)")
                }
            }
        }
        editor.setAttributedText(NSAttributedString(string: "hello\n", attributes: editor.typingAttributes))
        let below = CGPoint(x: 150, y: editor.caretRect(at: 6).midY)
        XCTAssertEqual([editor.index(at: below), editor.hitIsUpstream(below, 6) ? 1 : 0], [6, 0])
    }

    func testTheViewShowsTextSelectionAndCaret() throws {
        XCTAssertNil(drawn)
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 0)])
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        XCTAssertEqual(drawn, "one two")
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 7)])
        XCTAssertEqual(shapes.map(\.backgroundColor), [view.theme.color(.token("accent"), default: "accent")])
        editor.select(NSRange(location: 0, length: 3))
        XCTAssertEqual(shapes.map(\.frame), editor.selectionRects())
        XCTAssertLessThan(try XCTUnwrap(view.subviews.firstIndex { $0 === shapes[0] }), try XCTUnwrap(view.subviews.firstIndex { $0 === page }))
        XCTAssertIdentical(window.root.hitTest(CGPoint(x: 25, y: 15)), view)
        (editor.selectionColor, editor.caretColor) = (.white, .black)
        XCTAssertEqual(shapes.map(\.backgroundColor), [.white])
        key("right")
        XCTAssertEqual(shapes.map(\.backgroundColor), [.black])
        editor.detach()
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertNil(view.documentTextInput)
    }

    func testABlinkMovesOnlyTheCaret() {
        editor.setAttributedText(NSAttributedString(string: "one two", attributes: editor.typingAttributes))
        var updates = 0
        page.onUpdate = { _ in updates += 1 }
        editor.blinkCaret()
        XCTAssertTrue(shapes.isEmpty)
        editor.blinkCaret()
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 7)])
        key("left")
        XCTAssertEqual(shapes.map(\.frame), [editor.caretRect(at: 6)])
        XCTAssertEqual(updates, 0)
        editor.insert("s", replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(updates, 1)
        XCTAssertEqual(drawn, "one twso")
    }

    func testAScrolledEditorShowsTheLinesInSight() {
        editor.scrollsWithinBounds = true
        editor.setAttributedText(NSAttributedString(string: (0..<40).map { "line \($0)" }.joined(separator: "\n"), attributes: editor.typingAttributes))
        XCTAssertGreaterThan(editor.scrollOffset, 0)
        XCTAssertEqual(page.frame.minY, -editor.scrollOffset - LoomAttributedTextDocument.inkInset.height, accuracy: 0.01)
        XCTAssertTrue(view.masksToBounds)
        XCTAssertLessThan(layout?.lines.count ?? .max, 12)
        XCTAssertEqual(layout?.origins.last?.y ?? 0, editor.typeset.used.maxY, accuracy: 8)
        key("a", main)
        XCTAssertLessThan(shapes.count, 12)
        let event = InputEventStub()
        (event.eventKind, event.eventWindow, event.locationInWindow, event.scrollingDeltaY) = (.scroll, window, CGPoint(x: 60, y: 40), 10_000)
        XCTAssertTrue(window.send(event))
        XCTAssertEqual(editor.scrollOffset, 0)
        XCTAssertEqual(shapes.first?.frame.minY, 0)
        XCTAssertLessThan(layout?.origins.first?.y ?? .infinity, 20)
    }

    func testAnAttachmentKeepsItsPlaceAndIsCopiedAsText() {
        var frames: [LoomTextAttachmentFrame] = [], copied = ""
        LoomTypesetEditor.copiesText = { copied = $0; return true }
        editor.onAttachmentFrames = { frames = $0 }
        editor.insert("a", replacing: NSRange(location: NSNotFound, length: 0))
        editor.insertAttachment(LoomTextInlineAttachment(identifier: "face", size: CGSize(width: 18, height: 18), baselineOffset: 4, text: "(face)"))
        XCTAssertEqual(frames.map(\.frame.size), [CGSize(width: 18, height: 18)])
        XCTAssertEqual(frames.first?.frame.minX ?? 0, editor.caretRect(at: 1).minX, accuracy: 0.01)
        XCTAssertEqual(editor.caretRect(at: 2).minX, editor.caretRect(at: 1).minX + 18, accuracy: 0.01)
        key("a", main)
        key("c", main)
        XCTAssertEqual(copied, "a(face)")
    }
}
#endif
