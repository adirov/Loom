import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DocumentTokensTests: XCTestCase {
    private let source = """
    meta tokens = ["listGray": "secondary", "highlight": "background@0.25", "accent": "red", "broken": "nope@"]
    VStack(spacing: 0) {
        Rect().frame(width: 20, height: 20).fill(.listGray).id("gray")
        Rect().frame(width: 20, height: 20).fill(.highlight).id("highlight")
        Rect().frame(width: 20, height: 20).fill(.accent).id("accent")
    }
    """

    private func view(_ text: String, theme: LoomTheme) throws -> LoomView {
        return try rendered(text, width: 100, height: 100, theme: theme, encoded: true)
    }

    func testDocumentTokensOverrideTheThemeForThisViewAndFollowThemeChanges() throws {
        let view = try view(source, theme: .light)
        XCTAssertEqual(try fill(view, "gray"), LoomTheme.light.colorOrNil(.token("secondary")))
        XCTAssertEqual(try fill(view, "highlight"), LoomTheme.light.colorOrNil(ColorRef(string: "background@0.25")))
        XCTAssertEqual(try fill(view, "accent"), LoomTheme.light.colorOrNil(.token("red")))
        XCTAssertNil(view.theme.colors["listGray"])
        XCTAssertEqual(view.theme.colors["accent"], LoomTheme.light.colors["accent"])
        XCTAssertNil(view.theme.applyingDocumentTokens(view.runtime.document.meta).colors["broken"])

        view.theme = .dark
        view.updateNow()
        XCTAssertEqual(try fill(view, "gray"), LoomTheme.dark.colorOrNil(.token("secondary")))
        XCTAssertEqual(try fill(view, "highlight"), LoomTheme.dark.colorOrNil(ColorRef(string: "background@0.25")))
        XCTAssertEqual(try fill(view, "accent"), LoomTheme.dark.colorOrNil(.token("red")))
        XCTAssertEqual(view.theme.colors["accent"], LoomTheme.dark.colors["accent"])
    }

    func testValuesResolveAgainstTheHostThemeNotEachOther() throws {
        let view = try view("""
        meta tokens = ["secondary": "red", "listGray": "secondary"]
        Rect().frame(width: 20, height: 20).fill(.listGray).id("gray")
        """, theme: .light)
        XCTAssertEqual(try fill(view, "gray"), LoomTheme.light.colorOrNil(.token("secondary")))
    }

    func testDocumentsWithoutTokensKeepTheHostTheme() throws {
        let view = try view("Rect().frame(width: 20, height: 20).fill(.accent).id(\"accent\")", theme: .light)
        XCTAssertEqual(try fill(view, "accent"), LoomTheme.light.colorOrNil(.token("accent")))
        XCTAssertEqual(view.theme.identity, LoomTheme.light.identity)
    }

    func testLayerHostAppliesDocumentTokens() throws {
        let doc = try LoomCompiler.compile(source)
        let host = LoomLayerHost(document: try Document(data: doc.encoded()), theme: .dark, size: CGSize(width: 100, height: 100))
        XCTAssertNil(host.theme.colors["listGray"])
        host.theme = .light
        XCTAssertNil(host.theme.colors["listGray"])
    }

    private final class ThemeProbe: EmptyControl {
        var caret: CGColor?
        override func update(_ element: Element, theme: LoomTheme, animated: Bool) { caret = theme.colors["fieldCaret"] }
    }

    func testNativeControlsAndPressColoursReadTheDocumentTokens() throws {
        var made: [ThemeProbe] = []
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.nativeControls = [.toggle]
        context.makeNativeControl = { _, _ in
            let probe = ThemeProbe()
            made.append(probe)
            return probe
        }
        let document = try Document(data: LoomCompiler.compile("""
        meta tokens = ["fieldCaret": "red", "highlight": "green"]
        VStack {
            Toggle(value: false).id("toggle")
            Rect().frame(width: 40, height: 40).fill(.card).pressColor(.highlight).onTap {}.id("row")
        }
        """).encoded())
        let view = LoomView(document: document, context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let window = makeWindow(view)
        addTeardownBlock { window.close() }
        view.updateNow()
        XCTAssertEqual(made.first?.caret, LoomTheme.light.colorOrNil(.token("red")))
        let row = try XCTUnwrap(view.element(id: "row"))
        XCTAssertEqual(view.renderer.stateBackground(row, pressed: true, hovered: false), LoomTheme.light.colorOrNil(.token("green")))
        view.theme = .dark
        view.updateNow()
        XCTAssertEqual(made.last?.caret, LoomTheme.dark.colorOrNil(.token("red")))
        XCTAssertEqual(view.renderer.stateBackground(row, pressed: true, hovered: false), LoomTheme.dark.colorOrNil(.token("green")))
    }
}
