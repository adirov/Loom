#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class RustHostedFieldCommandTests: DesktopStageTextTestCase {
    private let size = CGSize(width: 240, height: 40)

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustKeys, true) { Screen.rustKeys = $0 }
    }

    private func focus(_ view: LoomView, byTab: Bool = false) throws -> Screen {
        view.frame = CGRect(origin: .zero, size: size)
        view.updateNow()
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 0 }
        screen.frame(size, scale: 1, time: 1)
        if byTab { screen.key("tab", modifiers: 0) } else { screen.wantFocus("query", selectAll: false) }
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(screen.drawsRustPage, RustHostedPage.isOn, screen.fallbackReason ?? "")
        XCTAssertEqual(screen.isRustTyping, RustHostedPage.isOn)
        XCTAssertNotNil(screen.editorSession)
        return screen
    }

    private func compare(_ expected: [LoomFieldCommand], _ run: () throws -> [LoomFieldCommand], line: UInt = #line) throws {
        let rust = try run()
        XCTAssertEqual(rust, expected, line: line)
        if !RustHostedPage.rustOnly {
            RustHostedPage.isOn = false
            XCTAssertEqual(try run(), rust, line: line)
        }
    }

    func testBackspaceInAnEmptySearchLetsTheAppRemoveTheSender() throws {
        try compare([.deleteBackward, .deleteBackward, .submit, .cancel]) {
            let image = try XCTUnwrap(LoomPixelImage.made(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 0, 0]))
            let field = LoomSearchField(frame: CGRect(origin: .zero, size: size),
                                        style: .init(background: .clear, searchImage: image, clearImage: image, placeholder: "Search", textColor: .black, placeholderColor: .black))
            let view = try XCTUnwrap(field.searchEditorView as? LoomView)
            let screen = try focus(view)
            defer { screen.unfocus() }
            var heard: [LoomFieldCommand] = []
            field.hasTokens = true
            field.onEditCommand = { [weak field] command in
                heard.append(command)
                if command != .deleteBackward { return true }
                guard let field, field.query.isEmpty else { return false }
                field.hasTokens = false
                return true
            }
            screen.key("backspace", modifiers: 0)
            XCTAssertFalse(field.hasTokens)
            screen.type("ab")
            view.updateNow()
            XCTAssertEqual(field.query, "ab")
            screen.key("backspace", modifiers: 0)
            screen.key("enter", modifiers: 0)
            screen.key("escape", modifiers: 0)
            view.updateNow()
            XCTAssertEqual(field.query, "a")
            XCTAssertTrue(screen.editing)
            return heard
        }
    }

    func testOnlyCommandsTheAppPassesReachTheField() throws {
        try compare([.deleteBackward, .submit, .deleteBackward, .submit]) {
            let view = LoomView(document: try LoomCompiler.compile("""
            state query = ""
            state log = ""
            TextField("", text: $query).fillWidth().id("query").onRemove { log = log + "-" }.onTap { log = log + "+" }
            """), trust: .app)
            let screen = try focus(view, byTab: true)
            defer { view.onHostFieldCommand = nil; screen.unfocus() }
            var heard: [LoomFieldCommand] = []
            for takes in [true, false] {
                view.onHostFieldCommand = { heard.append($0); return takes }
                screen.key("backspace", modifiers: 0)
                screen.key("enter", modifiers: 0)
                XCTAssertEqual(view.runtime.value(of: "log"), .string(takes ? "" : "-+"))
            }
            screen.key("backspace", modifiers: 4)
            screen.key("backspace", modifiers: 2 | 16)
            return heard
        }
    }

    func testAPassedBackspaceDoesNotFollowTheFocusToAnotherField() throws {
        try compare([.deleteBackward]) {
            let view = LoomView(document: try LoomCompiler.compile("""
            state query = ""
            state draft = "abc"
            HStack {
                TextField("", text: $query).frame(width: 100, height: 30).id("query")
                TextField("", text: $draft).frame(width: 100, height: 30).id("draft")
            }
            """), trust: .app)
            let screen = try focus(view)
            defer { view.onHostFieldCommand = nil; screen.unfocus() }
            let draft = try XCTUnwrap(view.element(id: "draft"))
            var heard: [LoomFieldCommand] = []
            view.onHostFieldCommand = { command in
                heard.append(command)
                XCTAssertTrue(screen.focusInput(draft, selectAll: true))
                return false
            }
            screen.key("backspace", modifiers: 0)
            XCTAssertEqual(view.runtime.value(of: "draft"), .string("abc"))
            XCTAssertEqual(screen.fieldSelection, 0..<3)
            return heard
        }
    }

    func testMarkedTextKeepsBackspaceAndEscapeAndCommitsBeforeTheAppGetsReturn() throws {
        try compare([.submit]) {
            let view = LoomView(document: try LoomCompiler.compile("""
            state query = ""
            state log = ""
            on fieldKey(name) { log = log + name }
            TextField("", text: $query).limit(1).id("query")
            """), trust: .app)
            let screen = try focus(view)
            defer { view.onHostFieldCommand = nil; screen.unfocus() }
            var heard: [LoomFieldCommand] = []
            view.onHostFieldCommand = { command in
                XCTAssertFalse(screen.isComposingText)
                XCTAssertEqual(screen.runtime.value(of: "query"), .string("n"))
                heard.append(command)
                return true
            }
            screen.key("enter", modifiers: 0) { true }
            screen.key("backspace", modifiers: 0)
            let session = try XCTUnwrap(screen.editorSession)
            for key in ["backspace", "escape", "enter"] {
                screen.edit(1, session: session, range: nil, text: "ni", selected: 2..<2)
                XCTAssertTrue(screen.isComposingText)
                screen.key(key, modifiers: 0)
                XCTAssertFalse(screen.isComposingText)
            }
            XCTAssertEqual(view.runtime.value(of: "log"), .string("delete"))
            XCTAssertEqual(view.runtime.value(of: "query"), .string("n"))
            return heard
        }
    }
}
#endif
