import AppKit
import Foundation
import LoomCompiler
@testable import LoomCore
import LoomUI
import XCTest
@testable import LoomTools

final class EditorJournalTests: XCTestCase {
    func testJournalKeepsExistingTextStorageWhenAddingAnEntry() throws {
        let editor = try LoomEditorView(editorConfiguration("Trace", #"Text("Trace")"#, compiles: false))
        let window = makeWindow(editor, deferred: true)
        defer { window.close() }
        editor.journal = LoomJournal(limit: 1000)
        let text = String(repeating: "sensor status: stable 🧭 / ", count: 12)
        for i in 0..<400 {
            editor.journal.diagnostics.record("event", "channel\(i)", value: .string(text))
        }
        editor.showJournal()
        let previous = editor.journalText
        let previousLength = previous.utf16.count
        XCTAssertGreaterThan(previousLength, 100_000)
        let storage = try XCTUnwrap(editor.journalView.textStorage)
        let selected = NSRange(location: 8, length: 5)
        editor.journalView.setSelectedRange(selected)
        editor.layoutSubtreeIfNeeded()
        let scroll = try XCTUnwrap(editor.journalView.enclosingScrollView)
        let beforeScroll = scroll.documentVisibleRect.maxY
        let font = try XCTUnwrap(storage.attribute(.font, at: 5, effectiveRange: nil) as? NSFont)
        let priorBackground = editor.journalView.backgroundColor
        let observer = TextEditObserver()
        storage.delegate = observer
        if #available(macOS 10.14, *) {
            let wasDark = editor.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            editor.appearance = NSAppearance(named: wasDark ? .aqua : .darkAqua)
            editor.layoutSubtreeIfNeeded()
            XCTAssertNotEqual(editor.journalView.backgroundColor, priorBackground)
        }
        XCTAssertTrue(observer.characterEdits.isEmpty)
        let suffix = #"\#("\n")event  latest → "🧭""#
        editor.journal.diagnostics.record("event", "latest", value: .string("🧭"))
        editor.showJournal()
        XCTAssertEqual(editor.journalText, previous + suffix)
        let finalParagraph = NSMaxRange((previous as NSString).range(of: "\n", options: .backwards))
        XCTAssertEqual(observer.characterEdits.count, 1)
        let changed = try XCTUnwrap(observer.characterEdits.first)
        XCTAssertGreaterThanOrEqual(changed.location, finalParagraph)
        XCTAssertEqual(NSMaxRange(changed), previousLength + suffix.utf16.count)
        XCTAssertEqual(editor.journalView.selectedRange(), selected)
        XCTAssertGreaterThanOrEqual(scroll.documentVisibleRect.maxY, beforeScroll)
        XCTAssertEqual(storage.attribute(.font, at: 5, effectiveRange: nil) as? NSFont, font)
        XCTAssertEqual(storage.attribute(.font, at: previousLength + 1, effectiveRange: nil) as? NSFont, font)
        editor.showJournal()
        XCTAssertEqual(observer.characterEdits.count, 1)
    }

    private final class TextEditObserver: NSObject, NSTextStorageDelegate {
        var characterEdits: [NSRange] = []

        func textStorage(_ textStorage: NSTextStorage, didProcessEditing mask: NSTextStorageEditActions,
                         range: NSRange, changeInLength delta: Int) {
            if mask.contains(.editedCharacters) { characterEdits.append(range) }
        }
    }

    func testReplacingThePrintScopeWithoutNewTraceEntriesUpdatesExactText() throws {
        let editor = try LoomEditorView(editorConfiguration("Trace", #"Text("Trace")"#, compiles: false))
        let source = """
        import journal
        on log(payload) { journal.print(payload) }
        Text("Trace")
        """
        func scope(with value: String) throws -> LoomDocumentScope {
            let scope = LoomDocumentScope()
            let libraries = scope.libraries()
            let doc = try LoomCompiler.compile(source, libraries: libraries)
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, libraries: libraries, trust: .user))
            XCTAssertTrue(scope.attach(runtime))
            XCTAssertTrue(runtime.handle("log", [.string(value)]))
            return scope
        }

        editor.journal.diagnostics.record("event", "saved")
        let precomposed = "Caf\u{00e9}"
        let decomposed = "Cafe\u{0301}"
        XCTAssertEqual(precomposed, decomposed)
        editor.config.documentScope = try scope(with: precomposed)
        editor.showJournal()
        XCTAssertTrue(editor.journalText.utf8.elementsEqual("event  saved\nprint  Café".utf8))
        editor.config.documentScope = try scope(with: decomposed)
        editor.showJournal()
        XCTAssertTrue(editor.journalText.utf8.elementsEqual(("event  saved\nprint  " + decomposed).utf8))
        editor.config.documentScope = nil
        editor.showJournal()
        XCTAssertEqual(editor.journalText, "event  saved")
    }

    func testAPreviewPaneKeepsItsDocumentScopeAcrossSourceChanges() throws {
        _ = NSApplication.shared
        LoomCompilation.useInProcessCompiler()
        let scope = LoomDocumentScope()
        var config = LoomEditorConfiguration(title: "Pane", source: #"Text("One")"#,
                                             context: LoomUIContext(theme: .light, localize: { $0 }))
        config.documentScope = scope
        let pane = LoomPreviewPane(configuration: config)
        defer { pane.release() }
        func show(_ source: String) throws {
            pane.apply(.success(try EditorCompilation(source, prelude: nil, libraries: config.context.libraries,
                                                      trust: config.trust, modules: nil, sourceID: nil)))
        }
        try show(#"Text("One")"#)
        XCTAssertTrue(try XCTUnwrap(pane.preview).runtime.documentScope === scope)
        try show(#"Text("Two")"#)
        XCTAssertTrue(try XCTUnwrap(pane.preview).runtime.documentScope === scope)
    }

    func testJournalTailKeepsOrderAfterEvictionAndReplacement() throws {
        let editor = try LoomEditorView(editorConfiguration("Example", #"Text("Example")"#, compiles: false))
        editor.journal = LoomJournal(limit: 520)

        for i in 0..<500 { editor.journal.diagnostics.record("event", "entry\(i)") }
        editor.showJournal()
        let original = (0..<500).map { "event  entry\($0)" }.joined(separator: "\n")
        XCTAssertEqual(editor.journalText, original)
        editor.showJournal()
        XCTAssertEqual(editor.journalText, original)

        editor.journal.diagnostics.record("event", "entry500")
        editor.showJournal()
        XCTAssertEqual(editor.journalText, (1...500).map { "event  entry\($0)" }.joined(separator: "\n"))

        for i in 501..<521 { editor.journal.diagnostics.record("event", "entry\(i)") }
        editor.showJournal()
        XCTAssertEqual(editor.journalText, (130..<521).map { "event  entry\($0)" }.joined(separator: "\n"))

        editor.journal = LoomJournal(limit: 3)
        editor.journal.diagnostics.record("event", "replacement", arguments: [.int(3)], value: .string("Example"))
        editor.showJournal()
        XCTAssertEqual(editor.journalText, #"event  replacement(3) → "Example""#)

        editor.journal = LoomJournal(limit: 3)
        editor.showJournal()
        XCTAssertTrue(editor.journalText.isEmpty)
        editor.journal.diagnostics.record("event", "restart")
        editor.showJournal()
        XCTAssertEqual(editor.journalText, "event  restart")
    }
}
