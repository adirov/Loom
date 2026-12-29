import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

private final class Window: AssistantContextWindow, LoomHostWindow, AssistantContextProviding {
    var frame = CGRect(x: 100, y: 200, width: 400, height: 300)
    var windowNumber = 1
    var backingScaleFactor: CGFloat = 2
    var isKeyWindow = true
    var focusTarget: LoomFocusTarget?
    var contextRoot: AssistantContextView?
    var contextOwners: [AnyObject?] = []
    var answer: String?

    func convertPoint(toScreen point: CGPoint) -> CGPoint { CGPoint(x: point.x + frame.minX, y: point.y + frame.minY) }
    func convertPoint(fromScreen point: CGPoint) -> CGPoint { CGPoint(x: point.x - frame.minX, y: point.y - frame.minY) }
    func makeKeyAndOrderFront(_ sender: Any?) {}
    func assistantContextTarget(atWindowPoint point: CGPoint) -> AssistantDropTarget? { answer.map(target) }
}

private final class Provider: AssistantContextProviding {
    let id: String
    var asked = 0
    init(_ id: String) { self.id = id }
    func assistantContextTarget(atWindowPoint point: CGPoint) -> AssistantDropTarget? {
        asked += 1
        return id.isEmpty ? nil : target(id)
    }
}

private class View: AssistantContextView, LoomFocusHost {
    var frame: CGRect
    var bounds: CGRect { CGRect(origin: .zero, size: frame.size) }
    var isHidden = false
    var alphaValue: CGFloat = 1
    var hidesContextText = false
    var contextText: String?
    var attachedContext: AssistantContextProviding?
    var controllerContext: AssistantContextProviding?
    var hit: View?
    var frameWindow: LoomHostWindow?
    var isHiddenOrHasHiddenAncestor = false
    private(set) weak var parent: View?
    private(set) var children: [View] = []

    init(_ children: [View] = [], text: String? = nil, at frame: CGRect = CGRect(x: 0, y: 0, width: 400, height: 300)) {
        self.frame = frame
        contextText = text
        self.children = children
        for child in children { child.parent = self }
    }

    var childHosts: [LoomHost] { children }
    var contextParent: AssistantContextView? { parent }
    var contextChildren: [AssistantContextView] { children }
    var origin: CGPoint { parent.map { CGPoint(x: $0.origin.x + frame.minX, y: $0.origin.y + frame.minY) } ?? frame.origin }
    func removeFromSuperview() {}
    func isInside(_ host: LoomHost) -> Bool { host === self || parent?.isInside(host) == true }
    func contextView(atWindowPoint point: CGPoint) -> AssistantContextView? { hit }
    func contextPoint(fromWindow point: CGPoint) -> CGPoint { CGPoint(x: point.x - origin.x, y: point.y - origin.y) }
    func contextBounds(in root: AssistantContextView) -> CGRect { CGRect(origin: origin, size: frame.size) }
}

private final class ProvidingView: View, AssistantContextProviding {
    var id: String?
    func assistantContextTarget(atWindowPoint point: CGPoint) -> AssistantDropTarget? { id.map(target) }
}

private func target(_ id: String) -> AssistantDropTarget {
    AssistantDropTarget(id: id, zone: .chat, chipLabel: id, title: id, highlightRectInWindow: .zero, view: nil, contextSummary: { nil })
}

final class AssistantDropTargetTests: XCTestCase {
    private let point = CGPoint(x: 50, y: 50)

    private func found(_ window: Window) -> String? { AssistantContextPolicy.target(in: window, at: point)?.id }

    func testTheViewUnderThePointerAnswersBeforeItsControllerAndItsParents() {
        let leaf = ProvidingView()
        let attached = Provider("attached"), controller = Provider("controller"), above = Provider("above")
        let parent = View([leaf])
        let window = Window()
        window.contextRoot = View([parent])
        (window.contextRoot as? View)?.hit = leaf
        leaf.id = "view"
        leaf.attachedContext = attached
        leaf.controllerContext = controller
        parent.attachedContext = above

        XCTAssertEqual(found(window), "view")
        XCTAssertEqual(attached.asked, 0)
        leaf.id = nil
        XCTAssertEqual(found(window), "attached")
        leaf.attachedContext = Provider("")
        XCTAssertEqual(found(window), "controller")
        XCTAssertEqual(above.asked, 0)
        leaf.controllerContext = nil
        XCTAssertEqual(found(window), "above")
    }

    func testTheFrontmostShownViewAnswersWhenThePointerHitsNothing() {
        let back = View(), front = View(), nested = View()
        let holder = View([front, nested])
        let root = View([back, holder])
        let window = Window()
        window.contextRoot = root
        for (view, id) in [(root, "root"), (back, "back"), (front, "front"), (nested, "nested")] { view.attachedContext = Provider(id) }

        XCTAssertEqual(found(window), "nested")
        nested.isHidden = true
        XCTAssertEqual(found(window), "front")
        front.alphaValue = 0.01
        XCTAssertEqual(found(window), "back")
        back.frame.origin.x = 60
        XCTAssertEqual(found(window), "root")
        root.isHidden = true
        XCTAssertNil(found(window))
    }

    func testAControllerIsAskedOnlyForTheViewUnderThePointer() {
        let root = View(), window = Window()
        root.controllerContext = Provider("controller")
        window.contextRoot = root
        XCTAssertNil(found(window))
        root.hit = root
        XCTAssertEqual(found(window), "controller")
    }

    func testTheWindowAndItsControllersAnswerLastInTheirOrder() {
        let root = ProvidingView()
        root.isHidden = true
        root.id = "content"
        let window = Window()
        window.contextRoot = root
        window.answer = "window"
        window.contextOwners = [Provider("window controller"), Provider("content controller")]

        XCTAssertEqual(found(window), "window")
        window.answer = nil
        XCTAssertEqual(found(window), "window controller")
        window.contextOwners[0] = nil
        XCTAssertEqual(found(window), "content controller")
        window.contextOwners = [nil, NSObject()]
        XCTAssertEqual(found(window), "content")
        window.contextRoot = nil
        XCTAssertNil(found(window))
    }

    func testOnlyTextThatIsShownAndNotSecretIsRead() {
        let hidden = View(text: "hidden"), clear = View(text: "clear"), skipped = View([View(text: "under skipped")], text: "skipped")
        let secret = View([View(text: "inside secret")], text: "secret")
        let outside = View(text: "outside", at: CGRect(x: 420, y: 0, width: 10, height: 10))
        let root = View([View(text: " first "), hidden, clear, skipped, secret, outside, View([View(text: "nested")]), View(text: "first"), View(text: "last")])
        hidden.isHidden = true
        clear.alphaValue = 0
        secret.hidesContextText = true

        XCTAssertEqual(AssistantContextPolicy.visibleTexts(in: root, skipping: [skipped], limit: 10), ["first", "nested", "last"])
        XCTAssertEqual(AssistantContextPolicy.visibleTexts(in: root, skipping: [skipped], limit: 2), ["first", "nested"])
        outside.frame.origin.x = 399
        XCTAssertEqual(AssistantContextPolicy.visibleTexts(in: root, skipping: [skipped], limit: 10), ["first", "outside", "nested", "last"])
    }

    func testOnlyADocumentOfTheAppSharesTheTextThatItNames() throws {
        let shared = try LoomCompiler.compile("meta agentVisibleTextState = \"note\"\nstate note = \"Draft\"\nText($note)")
        XCTAssertEqual(AssistantContextPolicy.sharedText(of: try XCTUnwrap(LoomHeadlessPage.open(document: shared, trust: .app)), trust: .app), "Draft")
        XCTAssertNil(AssistantContextPolicy.sharedText(of: try XCTUnwrap(LoomHeadlessPage.open(document: shared, trust: .user)), trust: .user))
        let silent = try LoomCompiler.compile("state note = \"Draft\"\nText($note)")
        XCTAssertNil(AssistantContextPolicy.sharedText(of: try XCTUnwrap(LoomHeadlessPage.open(document: silent, trust: .app)), trust: .app))
    }

    func testATargetFindsItsWindowAndTheScreenRectOfItsHighlight() {
        let window = Window(), other = Window()
        let view = View()
        view.frameWindow = window
        func make(_ rect: CGRect, _ explicit: LoomHostWindow? = nil) -> AssistantDropTarget {
            AssistantDropTarget(id: "a", zone: .editor, chipLabel: "main", title: "Main", highlightRectInWindow: rect, view: view, window: explicit, contextSummary: { "text" })
        }
        let drop = make(CGRect(x: 10, y: 20, width: 30, height: 40))
        XCTAssertTrue(drop.host === view)
        XCTAssertTrue(drop.hostWindow === window)
        XCTAssertEqual(drop.highlightRectInScreen, CGRect(x: 110, y: 220, width: 30, height: 40))
        XCTAssertEqual(drop.symbol, "doc.text")
        XCTAssertEqual(drop.chipTitle, "Working with: main")
        XCTAssertTrue(make(.zero, other).hostWindow === other)
        XCTAssertNil(make(.zero, other).highlightRectInScreen)
        XCTAssertNil(target("b").highlightRectInScreen)
        XCTAssertNil(Provider("c").assistantDefaultContextTarget())
    }
}
