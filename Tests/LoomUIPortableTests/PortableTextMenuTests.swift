#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class PortableTextMenuTests: XCTestCase {
    private final class Surface: LoomViewSurface {
        let session: LoomLayoutSession
        var inputCaptureHint: String?
        var textSelection: LoomSurfaceSelection?
        var textRules = LoomSurfaceTextRules()
        func wear(_ theme: LoomTheme) {}
        func text(of element: Element) -> String? { element.kind == .text ? element.style.text : nil }
        func textStyles(of element: Element) -> [LoomSurfaceTextStyle] {
            [LoomSurfaceTextStyle(NSRange(location: 0, length: 5), font: .systemFont(ofSize: 20), underline: true, strikethrough: false), LoomSurfaceTextStyle(NSRange(location: 6, length: 5), link: "loom:there")]
        }

        init(_ request: LoomViewSurfaceRequest) {
            session = LoomLayoutSession(document: request.document, state: request.state, measurer: LoomMeasurer(), environment: request.environment, libraries: request.context.libraries, trust: request.trust,
                                        maximumElements: request.context.maximumElements, visibleRowsOnly: false)
        }
    }

    private final class LoomMeasurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 50, height: 10) }
        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    private let makeSurface = LoomView.makeSurface
    override func setUp() { LoomView.makeSurface = { Surface($0) } }
    override func tearDown() { LoomView.makeSurface = makeSurface }

    private func view(_ context: LoomUIContext) throws -> (view: LoomView, text: Element) {
        let view = LoomView(document: try LoomCompiler.compile("Text(\"Hello there friend\").selectable().id(\"text\")"), context: context, frame: CGRect(x: 0, y: 0, width: 200, height: 50), trust: .app)
        return (view, try XCTUnwrap(view.element(id: "text")))
    }

    func testAViewTakesTheCopiersAndTheMenuOfItsContext() throws {
        var context = LoomUIContext(theme: .light, localize: { $0 }), copies: [String] = [], accepts = true
        context.textMenu = { _, _ in }
        context.copyText = { copies.append("plain " + $0); return true }
        context.copyAttributedText = { copies.append("rich " + $0.string); return accepts }
        let (view, text) = try view(context)
        XCTAssertNotNil(view.textMenu)
        XCTAssertNil(view.surface.textRules.copies)
        XCTAssertFalse(view.takesCopy("", ofSelection: true))
        view.setTextSelection(text, NSRange(location: 0, length: 11))
        XCTAssertTrue(view.takesCopy("", ofSelection: true))
        accepts = false
        XCTAssertTrue(view.takesCopy("word", ofSelection: false))
        XCTAssertEqual(copies, ["rich Hello there", "rich word", "plain word"])
        view.permitsTextSelection = { false }
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Text(\"Other\").selectable().id(\"text\")"))
        XCTAssertNil(view.textMenu)
        XCTAssertNil(view.copyText)
        XCTAssertNil(view.copyAttributedText)
        view.setTextSelection(view.element(id: "text"), NSRange(location: 0, length: 5))
        XCTAssertNil(view.selectedText)
        view.permitsTextSelection = nil
        view.setTextSelection(view.element(id: "text"), NSRange(location: 0, length: 5))
        XCTAssertEqual(view.selectedText, "Other")
    }

    func testTheAttributedSelectionCarriesFontsAndLinks() throws {
        let (view, text) = try view(LoomUIContext(theme: .light, localize: { $0 }))
        view.setTextSelection(text, NSRange(location: 3, length: 8))
        let copied = try XCTUnwrap(view.selectedAttributedText)
        XCTAssertEqual(copied.string, "lo there")
        XCTAssertEqual((copied.attribute(.font, at: 1, effectiveRange: nil) as? LoomFont)?.pointSize, 20)
        XCTAssertEqual(copied.attribute(.underlineStyle, at: 1, effectiveRange: nil) as? Int, 1)
        XCTAssertNil(copied.attribute(.font, at: 2, effectiveRange: nil))
        XCTAssertNil(copied.attribute(.link, at: 2, effectiveRange: nil))
        XCTAssertNotNil(copied.attribute(.link, at: 3, effectiveRange: nil))
    }
}
#endif
