import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class TextKitEditorInvalidationTests: XCTestCase {
    func testCaretBlinkDoesNotRedrawTheField() throws {
        let (editor, view, window) = textKitEditor(CGSize(width: 300, height: 120))
        XCTAssertTrue(window.makeFirstResponder(view))
        view.insertText("hello", replacementRange: NSRange(location: NSNotFound, length: 0))
        editor.caretBlinkInterval = 0.5
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        let root = try XCTUnwrap(view.layer), passes = view.renderPasses
        let redraws = RedrawCounter(root), paints = view.contextPaintCount
        let end = Date().addingTimeInterval(3)
        while Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            redraws.sample(root)
        }
        XCTAssertEqual(redraws.count + view.contextPaintCount - paints, 0)
        XCTAssertEqual(view.renderPasses, passes)
        XCTAssertNil(editor.blinkTimer)
        let caret = try XCTUnwrap(root.sublayers?.first { $0.animation(forKey: "blink") != nil })
        XCTAssertEqual(caret.frame, editor.caretRect(at: 5))
        let blink = try XCTUnwrap(caret.animation(forKey: "blink") as? CAKeyframeAnimation)
        XCTAssertEqual(blink.duration, 1)
        XCTAssertEqual(blink.repeatCount, .infinity)
        XCTAssertEqual(blink.keyPath, "opacity")
        XCTAssertEqual(blink.values as? [Int], [1, 0])
        XCTAssertEqual(blink.calculationMode, .discrete)
        editor.select(NSRange(location: 0, length: 1))
        XCTAssertNil(caret.superlayer)
    }

    func testCaretBlinkAndCaretMovesInvalidateOnlyTheCaret() throws {
        let (editor, view, window) = textKitEditor(CGSize(width: 300, height: 120))
        window.makeFirstResponder(view)
        view.insertText("hello world", replacementRange: NSRange(location: NSNotFound, length: 0))
        let far = NSRect(x: 250, y: 90, width: 20, height: 20)

        editor.blinkCaret()
        var dirty = try XCTUnwrap(editor.invalidatedArea)
        XCTAssertTrue(dirty.contains(editor.caretRect(at: 11)))
        XCTAssertFalse(dirty.intersects(editor.caretRect(at: 0)))
        XCTAssertLessThan(dirty.width, 10)
        XCTAssertTrue(view.needsDisplay)

        view.doCommand(by: #selector(NSResponder.moveToBeginningOfDocument(_:)))
        dirty = try XCTUnwrap(editor.invalidatedArea)
        XCTAssertTrue(dirty.contains(editor.caretRect(at: 0)))
        XCTAssertTrue(dirty.contains(editor.caretRect(at: 11)))
        XCTAssertFalse(dirty.intersects(far))

        editor.select(NSRange(location: 0, length: 5))
        dirty = try XCTUnwrap(editor.invalidatedArea)
        XCTAssertTrue(dirty.contains(try XCTUnwrap(editor.rect(for: NSRange(location: 0, length: 5))).rect))

        view.insertText("x", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertNil(editor.invalidatedArea)
    }
}

final class RedrawCounter {
    private var contents: [ObjectIdentifier: AnyObject?] = [:]
    private var pending = Set<ObjectIdentifier>()
    private(set) var count = 0
    init(_ layer: CALayer) { sample(layer); count = 0 }
    func sample(_ layer: CALayer) {
        let key = ObjectIdentifier(layer), image = layer.contents as AnyObject?
        let previous = contents.updateValue(image, forKey: key) ?? nil
        let needsDisplay = layer.needsDisplay()
        if !needsDisplay { pending.remove(key) }
        let invalidated = needsDisplay && pending.insert(key).inserted
        if invalidated || previous !== image { count += 1 }
        layer.sublayers?.forEach { sample($0) }
        if let mask = layer.mask { sample(mask) }
    }
}
