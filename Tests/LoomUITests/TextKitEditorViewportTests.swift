import AppKit
import LoomCore
import LoomUI
import XCTest

final class TextKitEditorViewportTests: XCTestCase {
    private let notFound = NSRange(location: NSNotFound, length: 0)
    private let font = NSFont.systemFont(ofSize: 13)

    private final class WheelSink: NSView {
        var wheels = 0
        override func scrollWheel(with event: NSEvent) { wheels += 1 }
    }

    private func makeEditor(height: CGFloat = 40) -> (editor: LoomTextKitEditor, view: LoomView, sink: WheelSink, window: NSWindow) {
        let (editor, view, window) = textKitEditor(CGSize(width: 200, height: 200), font: font)
        let sink = WheelSink(frame: view.frame)
        window.contentView?.addSubview(sink)
        view.frame.size.height = height
        sink.addSubview(view)
        editor.scrollsWithinBounds = true
        editor.scrollBounceDuration = 0
        editor.layout()
        window.makeFirstResponder(view)
        return (editor, view, sink, window)
    }

    private func wheel(_ deltaY: Int32, phase: CGScrollPhase? = nil, momentum: CGMomentumScrollPhase? = nil, in window: NSWindow) throws -> NSEvent {
        let source = CGEventSource(stateID: .hidSystemState)
        let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: source, units: .pixel, wheelCount: 1, wheel1: deltaY, wheel2: 0, wheel3: 0))
        event.location = window.convertPoint(toScreen: CGPoint(x: 10, y: 190))
        event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
        if let phase { event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue)) }
        if let momentum { event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: Int64(momentum.rawValue)) }
        return try XCTUnwrap(NSEvent(cgEvent: event))
    }

    private func type(lines: Int, into view: LoomView) {
        for line in 0..<lines {
            if line > 0 { view.doCommand(by: #selector(NSResponder.insertNewline(_:))) }
            view.insertText("line \(line)", replacementRange: notFound)
        }
    }

    func testPageSelectionUsesTheVisibleLinesAndCanBeReversed() {
        let (editor, view, _, window) = makeEditor(height: 70)
        defer { window.orderOut(nil) }
        type(lines: 20, into: view)
        let end = editor.textStorage.length
        view.doCommand(by: NSSelectorFromString("pageUpAndModifySelection:"))
        XCTAssertGreaterThan(editor.selection.location, end / 2, "\(view.bounds) in \(view.visibleRect)")
        XCTAssertLessThan(editor.selection.location, end)
        let selected = (editor.string as NSString).substring(with: editor.selection)
        XCTAssertTrue((2...4).contains(selected.filter { $0 == "\n" }.count), selected)
        XCTAssertEqual(NSMaxRange(editor.selection), end)
        view.doCommand(by: NSSelectorFromString("pageDownAndModifySelection:"))
        XCTAssertEqual(editor.selection, NSRange(location: end, length: 0))
    }

    func testTypingPastTheBottomKeepsTheCaretVisibleAndShrinkingReanchors() {
        let (editor, view, _, _) = makeEditor()
        type(lines: 8, into: view)
        XCTAssertGreaterThan(editor.maximumScrollOffset, 0)
        XCTAssertEqual(editor.scrollOffset, editor.maximumScrollOffset, accuracy: 0.5)
        let caret = editor.caretRect(at: editor.selection.location)
        XCTAssertGreaterThanOrEqual(caret.minY, -0.5)
        XCTAssertLessThanOrEqual(caret.maxY, view.bounds.height + 0.5)
        XCTAssertEqual(editor.index(at: CGPoint(x: caret.midX, y: caret.midY)), editor.selection.location)

        view.doCommand(by: #selector(NSResponder.moveToBeginningOfDocument(_:)))
        XCTAssertEqual(editor.scrollOffset, 0)
        XCTAssertEqual(editor.caretRect(at: 0).minY, 0, accuracy: 0.5)

        view.doCommand(by: #selector(NSResponder.moveToEndOfDocument(_:)))
        view.frame.size.height = 70
        editor.layout()
        XCTAssertEqual(editor.scrollOffset, editor.maximumScrollOffset, accuracy: 0.5)
        editor.select(NSRange(location: 0, length: editor.textStorage.length))
        view.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
        XCTAssertEqual(editor.scrollOffset, 0)
    }

    func testTheWheelScrollsTheEditorAndPassesThroughWhenItCannotScroll() throws {
        let (editor, view, sink, window) = makeEditor()
        view.insertText("short", replacementRange: notFound)
        view.scrollWheel(with: try wheel(-10, phase: .began, in: window))
        view.scrollWheel(with: try wheel(-10, phase: .changed, in: window))
        XCTAssertEqual(sink.wheels, 2)
        XCTAssertEqual(editor.scrollOffset, 0)

        type(lines: 8, into: view)
        editor.scroll(to: 0)
        sink.wheels = 0
        view.scrollWheel(with: try wheel(-10, phase: .began, in: window))
        view.scrollWheel(with: try wheel(-10, phase: .changed, in: window))
        XCTAssertEqual(sink.wheels, 0)
        XCTAssertEqual(editor.scrollOffset, 20, accuracy: 0.5)
        view.scrollWheel(with: try wheel(-1000, phase: .changed, in: window))
        XCTAssertGreaterThan(editor.scrollOffset, editor.maximumScrollOffset)
        view.scrollWheel(with: try wheel(0, phase: .ended, in: window))
        XCTAssertEqual(editor.scrollOffset, editor.maximumScrollOffset, accuracy: 0.5)
        view.scrollWheel(with: try wheel(-30, momentum: .begin, in: window))
        view.scrollWheel(with: try wheel(-30, momentum: .continuous, in: window))
        XCTAssertEqual(editor.scrollOffset, editor.maximumScrollOffset, accuracy: 0.5)
        XCTAssertEqual(sink.wheels, 0)

        editor.scrollsWithinBounds = false
        view.scrollWheel(with: try wheel(-10, phase: .began, in: window))
        XCTAssertEqual(sink.wheels, 1)
    }

    func testDragSelectingBelowTheViewportScrollsIt() throws {
        let (editor, view, _, window) = makeEditor()
        type(lines: 8, into: view)
        editor.scroll(to: 0)
        let start = view.convert(CGPoint(x: 2, y: 4), to: nil)
        let below = view.convert(CGPoint(x: 20, y: 60), to: nil)
        view.mouseDown(with: try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: start, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        view.mouseDragged(with: try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDragged, location: below, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        view.mouseUp(with: try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: below, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        XCTAssertGreaterThan(editor.scrollOffset, 0)
        XCTAssertGreaterThan(editor.selection.length, 0)
    }
}
