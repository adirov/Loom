import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class SearchFieldAndTextFindSharedTests: XCTestCase {
    private func solidImage() throws -> LoomPixelImage {
        let context = try XCTUnwrap(LoomRasterSpace.context(width: 2, height: 2))
        return try XCTUnwrap(context.makeImage())
    }

    private func makeField(frame: CGRect = CGRect(x: 0, y: 0, width: 220, height: 32)) throws -> LoomSearchField {
        let image = try solidImage()
        let style = LoomSearchField.Style(
            background: LoomTheme.rgb(0x112233),
            searchImage: image,
            clearImage: image,
            placeholder: "Find",
            textColor: LoomTheme.rgb(0x445566),
            placeholderColor: LoomTheme.rgb(0x778899),
            cornerRadius: 12
        )
        return LoomSearchField(frame: frame, style: style, editorOnly: true)
    }

    private func chromeDocument() throws -> Document {
        try LoomCompiler.compile("""
        state chrome = null
        state resizes = []
        state pointers = []
        on searchChrome(value, animated) { chrome = value }
        on searchResize(animated) { resizes = resizes + [animated] }
        on searchPointerDown(x, y) { pointers = pointers + [["down", x, y]] }
        on searchPointerUp(x, y) { pointers = pointers + [["up", x, y]] }
        Media("search.editor").fillWidth().fillHeight().id("editor")
        """)
    }

    func testSearchHexFormatsOpaqueAlphaAndClearColors() {
        XCTAssertEqual(LoomSearchField.searchHex(LoomTheme.rgb(0x112233)), "#112233ff")
        XCTAssertEqual(LoomSearchField.searchHex(LoomTheme.faded(LoomTheme.rgb(0xAA05FF), to: 0.5)), "#aa05ff80")
        XCTAssertEqual(LoomSearchField.searchHex(LoomTheme.light.color(nil, default: "clear")), "#00000000")
    }

    func testSearchFieldPresentationLifecyclePolicyAndResize() throws {
        let field = try makeField()
        let document = try chromeDocument()
        let first = field.makeLoomPresentation(document: document)
        XCTAssertTrue(field.makeLoomPresentation(document: document) === first)

        guard case let .record(initialChrome)? = first.runtime.value(of: "chrome") else {
            return XCTFail("expected initial searchChrome record")
        }
        XCTAssertEqual(initialChrome["background"], .string("#112233ff"))
        XCTAssertEqual(initialChrome["spinnerColor"], .string("#445566ff"))
        XCTAssertEqual(initialChrome["radius"], .double(12))
        XCTAssertEqual(initialChrome["focused"], .bool(false))

        var states: [(LoomSearchField.State, String?, Bool)] = []
        var snapshots: [LoomSearchField.Snapshot] = []
        field.onState = { states.append(($0, $1, $2)) }
        field.onSnapshot = { snapshots.append($0) }

        field.focus(animated: false)
        XCTAssertEqual(field.state, .focus)
        XCTAssertEqual(states.count, 1)
        XCTAssertEqual(states.last?.0, .focus)
        XCTAssertEqual(states.last?.1, "")

        field.setString("alpha\nbeta")
        XCTAssertEqual(field.query, "alpha beta")
        field.setString("one\r\ntwo")
        XCTAssertEqual(field.query, "one two")
        XCTAssertFalse(field.isEmpty)

        var customCancelled = 0
        field.onCancel = { customCancelled += 1 }
        field.requestCancel()
        XCTAssertEqual(customCancelled, 1)
        XCTAssertEqual(field.state, .focus)
        field.onCancel = nil

        field.cancelSearch()
        XCTAssertEqual(field.query, "")
        XCTAssertEqual(field.state, .focus)
        field.cancelSearch()
        XCTAssertEqual(field.state, .none)

        field.setSize(CGSize(width: 280, height: 32), animated: true)
        XCTAssertEqual(first.frame.size, CGSize(width: 280, height: 32))
        XCTAssertEqual(first.runtime.value(of: "resizes"), .list([.bool(true)]))

        let policy = try LoomCompiler.compile("""
        state allowsReplacement = false
        state editorAction = null
        on searchValidateReplacement(atStart, isBlank, isNewline, isEmpty) {
            allowsReplacement = !isNewline
        }
        on searchEditorEvent(name, focused, hasText, hasTokens, responder) {
            editorAction = ["name": "activate", "animated": false]
        }
        Rect()
        """)
        field.installEditorPolicy(policy)
        XCTAssertTrue(field.validateReplacement("x", in: NSRange(location: 0, length: 0), isEmpty: true))
        XCTAssertFalse(field.validateReplacement("\n", in: NSRange(location: 0, length: 0), isEmpty: true))
        field.answerEditor(.pointer)
        XCTAssertEqual(field.state, .focus)
        XCTAssertFalse(snapshots.isEmpty)
    }

    func testProjectionThemeStripsLiveHooksAndFindInvalidationApis() throws {
        var base = LoomTheme.light
        var prefetched = false
        var wallpaperRead = false
        base.prefetchImages = { _ in prefetched = true }
        base.wallpaperProvider = { wallpaperRead = true; return (.color(LoomTheme.rgb(0x111111)), 1) }
        base.hostTextContentFilter = LoomHostTextContentFilter(id: "filter") { _, _, _, _ in }

        let document = try LoomCompiler.compile("VStack { Text(\"alpha\") }")
        let view = LoomView(document: document, context: LoomUIContext(theme: base, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        view.updateNow()

        let projected = view.projectionTheme(images: { _ in nil })
        XCTAssertNil(projected.prefetchImages)
        XCTAssertNil(projected.wallpaperProvider)
        XCTAssertNil(projected.hostTextContentFilter)
        XCTAssertNotNil(projected.images)
        XCTAssertFalse(prefetched)
        XCTAssertFalse(wallpaperRead)

        let clear = LoomTheme.light.color(nil, default: "accent")
        XCTAssertTrue(view.setFindHighlights([], selected: nil, color: clear, selectedColor: clear))

        let first = view.renderedTextSnapshot()
        XCTAssertTrue(view.isCurrent(first))
        view.renderedRowsDidChange()
        XCTAssertFalse(view.isCurrent(first))

        let second = view.renderedTextSnapshot()
        let beforeVisibility = view.textVisibilityGeneration
        XCTAssertTrue(view.isCurrent(second))
        view.spoilersDidChange()
        XCTAssertEqual(view.textVisibilityGeneration, beforeVisibility &+ 1)
        XCTAssertFalse(view.isCurrent(second))
    }

    func testWalkMatchingElementsSkipsMismatchedNodesAndCounts() throws {
        let document = try LoomCompiler.compile("""
        state alt = false
        VStack {
            Text("a").id("a")
            if alt { Text("b").id("b") } else { Text("c").id("c") }
        }
        """)
        let live = LoomTestPage(document: document, initialState: ["alt": .bool(false)], trust: .app)
        let projected = LoomTestPage(document: document, initialState: ["alt": .bool(true)], trust: .app)
        var matched: [String] = []
        LoomView.walkMatchingElements(live: live.root, projected: projected.root) { source, _ in
            if !source.style.id.isEmpty { matched.append(source.style.id) }
        }
        XCTAssertEqual(matched, ["a"])
    }
}
