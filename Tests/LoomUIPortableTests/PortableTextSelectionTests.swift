#if LOOM_PORTABLE && !canImport(CoreText)
import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableTextSelectionTests: XCTestCase {
    private final class Shaper: LoomTextShaper {
        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            text.utf16.indices.enumerated().map { LoomGlyphCluster(range: NSRange(location: $0.offset, length: 1), advance: 10) }
        }
    }

    private final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    private final class Surface: LoomViewSurface {
        let session: LoomLayoutSession
        var inputCaptureHint: String?
        var textFieldInset: CGFloat = 8

        init(_ request: LoomViewSurfaceRequest) {
            session = LoomLayoutSession(document: request.document, state: request.state, measurer: Measurer(), environment: request.environment,
                                        libraries: request.context.libraries, trust: request.trust)
        }

        func wear(_ theme: LoomTheme) {}
        func focusInput(_ element: Element) -> Bool { false }
        func showInputCaptureHint() {}
        func releasePointerLock() {}
        func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool { false }
        func snapshot(scale: CGFloat) -> LoomPixelImage? { nil }
    }

    private static let string = "one two three", source = """
    state body = []
    VStack(alignment: .leading, spacing: 0) {
        Text(spans: body).selectable().frame(width: 200, height: 40, alignment: .topLeading).id("body")
        Rect().frame(width: 200, height: 20).onTap { emit("tapped") }.id("button")
    }
    """

    private let registry = LoomHostText(limit: 8, keepsTextForRegistration: true), window = LoomViewWindow(size: CGSize(width: 300, height: 200))
    private let font = LoomFont.systemFont(ofSize: 10)
    private var view: LoomView!
    private var body: Element { view.element(id: "body")! }

    override func setUpWithError() throws {
        LoomTextShapers.current = Shaper()
        LoomView.makeSurface = { Surface($0) }
        view = LoomView(document: try LoomCompiler.compile(Self.source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["body": try spans(Self.string)],
                        frame: CGRect(x: 20, y: 30, width: 200, height: 60), trust: .app, hostTextRegistry: registry)
        window.root.addSubview(view)
        view.updateNow()
        XCTAssertEqual(view.textBox(body)?.string, Self.string as NSString)
    }

    override func tearDown() {
        LoomView.makeSurface = nil
        LoomTextShapers.reset()
    }

    private func spans(_ text: String) throws -> Value {
        let label = LoomCoreTextBackend.Label(spans: [.init(text, font: font, color: .black)])
        let layout = try XCTUnwrap(label.layout(width: 80)).withLinks([(NSRange(location: 4, length: 3), "loom:two")], paletteIdentity: LoomTheme.light.identity)
        return LoomHostText.spans(id: "text", generation: registry.register("text", layout), text: text)
    }

    private func point(_ x: CGFloat, line: Int = 0) throws -> CGPoint {
        let box = try XCTUnwrap(view.textBox(body)), origin = LoomTextSelectionRules.origin(of: box.size, in: body)
        return CGPoint(x: origin.x + x, y: origin.y + box.origins[line].y - 2)
    }

    private func select(from start: CGPoint, to end: CGPoint, clicks: Int = 1) {
        _ = view.pressText(at: start, clicks: clicks, extending: false, reachesText: true) { nil }
        _ = view.dragText(to: end, clicks: clicks)
        _ = view.releaseText(at: end, clicks: clicks, extending: false, over: nil)
    }

    func testADragSelectsAcrossLinesAndAClickEndsIt() throws {
        select(from: try point(11), to: try point(29, line: 1))
        let range = try XCTUnwrap(view.selectedTextRange)
        XCTAssertEqual(view.selectedText, (Self.string as NSString).substring(with: range))
        XCTAssertEqual(range, NSRange(location: 1, length: 10))
        XCTAssertTrue(view.hasTextSelection(in: body))
        XCTAssertEqual(view.shownTextSelection?.rects.count, 2)
        XCTAssertTrue(window.focusTarget === view)
        select(from: try point(11), to: try point(11))
        XCTAssertNil(view.selectedTextRange)
        XCTAssertFalse(view.hasTextSelection(in: body))
    }

    func testTwoClicksTakeAWordAndThreeAParagraphAndShiftExtends() throws {
        select(from: try point(12), to: try point(12), clicks: 2)
        XCTAssertEqual(view.selectedText, "one")
        XCTAssertTrue(view.pressText(at: try point(65), clicks: 1, extending: true, reachesText: true) { nil })
        XCTAssertTrue(view.releaseText(at: try point(65), clicks: 1, extending: true, over: nil))
        XCTAssertEqual(view.selectedTextRange?.location, 0)
        XCTAssertGreaterThan(try XCTUnwrap(view.selectedTextRange).length, 3)
        select(from: try point(12), to: try point(12), clicks: 3)
        XCTAssertEqual(view.selectedText, Self.string)
    }

    func testAProhibitedSelectionNeverStartsAndAnExistingOneEnds() throws {
        view.setTextSelection(body, NSRange(location: 0, length: 3))
        XCTAssertEqual(view.selectedText, "one")
        select(from: try point(11), to: try point(39))
        XCTAssertNotNil(view.selectedText)
        view.permitsTextSelection = { false }
        XCTAssertNil(view.selectedText)
        select(from: try point(11), to: try point(39))
        view.setTextSelection(body, NSRange(location: 0, length: 3))
        view.permitsTextSelection = nil
        XCTAssertNil(view.selectedText)
        view.setTextSelection(body, NSRange(location: 10, length: 9))
        XCTAssertNil(view.selectedText)
    }

    func testChangedTextAndLostFocusAndAClosedWindowEndTheSelection() throws {
        let whole = NSRange(location: 0, length: 3)
        view.setTextSelection(body, whole)
        XCTAssertEqual(view.selectedText, "one")
        view.runtime.set("body", try spans("another text"))
        view.updateNow()
        XCTAssertNil(view.selectedTextRange)
        window.makeFirstResponder(view)
        view.setTextSelection(body, whole)
        XCTAssertEqual(view.selectedText, "ano")
        window.makeFirstResponder(nil)
        XCTAssertNil(view.selectedTextRange)
        view.setTextSelection(body, whole)
        XCTAssertEqual(view.selectedText, "ano")
        view.removeFromSuperview()
        XCTAssertNil(view.selectedTextRange)
    }

    func testCopyKeepsFontAndLinksAndTheCopiersComeFirst() throws {
        view.setTextSelection(body, NSRange(location: 2, length: 7))
        var written: [String] = [], attributed: [NSAttributedString] = [], plain: [String] = []
        XCTAssertTrue(view.copyTextSelection { written.append($0) })
        view.copyText = { plain.append($0); return true }
        XCTAssertTrue(view.copyTextSelection { written.append($0) })
        view.copyAttributedText = { attributed.append($0); return true }
        XCTAssertTrue(view.copyTextSelection { written.append($0) })
        XCTAssertEqual(written, ["e two t"])
        XCTAssertEqual(plain, ["e two t"])
        let copy = try XCTUnwrap(attributed.first)
        XCTAssertEqual(copy.string, "e two t")
        XCTAssertEqual(copy.attribute(.font, at: 0, effectiveRange: nil) as? LoomFont, font)
        XCTAssertEqual((0..<7).map { copy.attribute(.link, at: $0, effectiveRange: nil) as? String }, [nil, nil, "loom:two", "loom:two", "loom:two", nil, nil])
        view.clearTextSelection()
        XCTAssertFalse(view.copyTextSelection { _ in XCTFail() })
    }

    func testTheMenuOfTheAppGetsTheWordUnderThePointer() throws {
        var menus: [LoomTextMenu] = []
        view.textMenu = { _, menu in menus.append(menu) }
        view.menuEvent = HostEvent(.secondaryDown, in: window)
        XCTAssertTrue(view.offersTextMenu(body))
        XCTAssertTrue(view.openTextMenu(body, at: try point(45)))
        XCTAssertEqual(menus.first?.text, "two")
        XCTAssertEqual(menus.first?.link, "loom:two")
        view.setTextSelection(body, NSRange(location: 0, length: 5))
        view.menuEvent = HostEvent(.secondaryDown, in: window)
        XCTAssertTrue(view.openTextMenu(body, at: try point(15)))
        XCTAssertEqual(menus.last?.text, "one t")
        XCTAssertEqual(menus.last?.selectionRange, NSRange(location: 0, length: 5))
        XCTAssertNil(menus.last?.link)
    }

    func testANativeParagraphKnowsItsLinksAndWords() throws {
        XCTAssertNil(view.nativeParagraphLink(at: try point(45)))
        XCTAssertNil(view.nativeParagraphWordRange(at: try point(15)))
        view.nativeParagraphText = LoomCoreTextBackend.Label(Self.string, font: font)
        XCTAssertEqual(view.nativeParagraphLink(at: try point(45))?.target, "loom:two")
        XCTAssertNil(view.nativeParagraphLink(at: try point(15)))
        XCTAssertEqual(view.nativeParagraphWordRange(at: try point(15)), NSRange(location: 0, length: 3))
        window.makeFirstResponder(view)
        XCTAssertFalse(view.pressText(at: CGPoint(x: 5, y: 50), clicks: 1, extending: false, reachesText: true) { nil })
        XCTAssertNil(window.focusTarget)
    }

    func testAPressOnAControlKeepsTheSelectionWhenTheAppSaysSo() throws {
        let button = try XCTUnwrap(view.element(id: "button"))
        view.setTextSelection(body, NSRange(location: 0, length: 3))
        view.preservesTextSelectionOnPress = { _, target in target === button }
        XCTAssertFalse(view.pressText(at: CGPoint(x: 5, y: 50), clicks: 1, extending: false, reachesText: false) { button })
        XCTAssertEqual(view.selectedText, "one")
        XCTAssertFalse(view.releaseText(at: CGPoint(x: 5, y: 50), clicks: 1, extending: false, over: button))
        view.preservesTextSelectionOnPress = nil
        XCTAssertFalse(view.pressText(at: CGPoint(x: 5, y: 50), clicks: 1, extending: false, reachesText: false) { button })
        XCTAssertNil(view.selectedText)
    }

    func testColoursComeFromTheThemeOrTheApp() {
        view.setTextSelection(body, NSRange(location: 0, length: 3))
        XCTAssertNotNil(view.shownTextSelection)
        XCTAssertEqual(view.shownTextSelection?.color, view.theme.colorOrNil(.token("selection")) ?? view.theme.color(.token("accent"), default: "accent").copy(alpha: 0.3))
        view.textSelectionColor = { _ in .black }
        XCTAssertEqual(view.shownTextSelection?.color, .black)
    }

    func testConcealedTextIsFoundUntilItIsRevealed() throws {
        let label = LoomCoreTextBackend.Label(Self.string, font: font), laid = try XCTUnwrap(label.layout(width: 80))
        let hidden = try XCTUnwrap(label.hostLayout(lines: laid.lines, origins: laid.origins, size: laid.size, lineHeight: laid.lineHeight, paletteIdentity: LoomTheme.light.identity,
                                                    spoilers: [(NSRange(location: 0, length: 3), CGRect(x: 0, y: 0, width: 30, height: laid.lineHeight))]))
        XCTAssertFalse(view.concealsSpoiler(at: try point(15)))
        view.runtime.set("body", LoomHostText.spans(id: "text", generation: registry.register("text", hidden), text: Self.string))
        view.updateNow()
        XCTAssertTrue(view.concealsSpoiler(at: try point(15)))
        XCTAssertFalse(view.concealsSpoiler(at: try point(55)))
    }
}
#endif
