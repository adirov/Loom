#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableChildDocumentTests: XCTestCase {
    private final class Measurer: TextMeasurer {
        var media: LoomNativeControlMeasure?
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
        func imageSize(_ element: Element) -> CGSize { .zero }
        func measureControl(_ element: Element, maxWidth: CGFloat) -> CGSize? { element.kind == .media ? media?(element, maxWidth) : nil }
    }

    private final class Surface: TestSurface, LoomViewSurface {
        private let measurer = Measurer()
        var measuresMedia: LoomNativeControlMeasure? {
            get { measurer.media }
            set { measurer.media = newValue }
        }

        init(_ request: LoomViewSurfaceRequest) { super.init(request, measurer: measurer) }
    }

    private let window = LoomViewWindow(size: CGSize(width: 300, height: 400))

    override func setUp() { LoomView.makeSurface = { Surface($0) } }
    override func tearDown() { LoomView.makeSurface = nil }

    private func card(_ trust: LoomTrust = .user) throws -> LoomChildDocument {
        LoomChildDocument(document: try LoomCompiler.compile("""
        state title = ""
        state taps = 0
        on bump(by) { taps += by }
        Rect().fillWidth().fillHeight().onTap { taps += 1 }
        """), trust: trust)
    }

    private func open(_ source: String, trust: LoomTrust = .app, _ documents: [String: LoomChildDocument]) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, trust: trust)
        window.root.addSubview(view)
        view.childDocuments = documents
        return view
    }

    private func openCard(trust: LoomTrust = .app, childTrust: LoomTrust = .user) throws -> LoomView {
        try open("""
        state name = "Alpha"
        state shown = true
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 200, height: 20)
            if shown { Media("wallet.card", state: ["title": name]).frame(width: 200, height: 80).id("card") }
        }
        """, trust: trust, ["wallet.card": card(childTrust)])
    }

    func testAChildDocumentIsPlacedAsAnElementWithItsOwnRuntimeAndState() throws {
        let view = try openCard()
        let child = try XCTUnwrap(view.childView(id: "card")), card = try XCTUnwrap(view.element(id: "card"))
        XCTAssertTrue(child.isDescendant(of: view))
        XCTAssertFalse(child.runtime === view.runtime)
        XCTAssertEqual(child.runtime.value(of: "title"), .string("Alpha"))
        XCTAssertEqual(child.frame.size, CGSize(width: 200, height: 80))
        XCTAssertEqual(child.convert(child.bounds, to: view), view.rect(of: card))
        view.runtime.set("name", .string("Beta"))
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.runtime.value(of: "title"), .string("Beta"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(5)]))
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(5))
        XCTAssertNil(view.childView(id: "missing"))
    }

    func testAChildNeverRunsAboveTheTrustItWasGivenOrItsParents() throws {
        XCTAssertEqual(try openCard(trust: .app, childTrust: .user).childView(id: "card")?.trust, .user)
        XCTAssertEqual(try openCard(trust: .user, childTrust: .app).childView(id: "card")?.trust, .user)
    }

    func testTheSameDocumentsKeepTheirChildAndANewOneReplacesIt() throws {
        let view = try openCard()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(5)]))
        let documents = view.childDocuments
        view.childDocuments = documents
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(5))
        view.childDocuments["wallet.card"] = try card()
        let next = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertFalse(next === child)
        XCTAssertFalse(child.isDescendant(of: view))
        XCTAssertTrue(next.isDescendant(of: view))
        XCTAssertEqual(next.runtime.value(of: "taps"), .int(0))
        XCTAssertEqual(next.runtime.value(of: "title"), .string("Alpha"))
    }

    func testAChildLeavesWithItsElementAndWithTheLastDocument() throws {
        let view = try openCard()
        let first = try XCTUnwrap(view.childView(id: "card"))
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNil(view.childView(id: "card"))
        XCTAssertFalse(first.isDescendant(of: view))
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        let second = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertFalse(second === first)
        view.childDocuments["wallet.card"] = nil
        XCTAssertNil(view.childView(id: "card"))
        XCTAssertFalse(second.isDescendant(of: view))
    }

    func testANewDocumentReplacesAChildThatWasMeasuredButNotShown() throws {
        func bar(_ height: Int) throws -> LoomChildDocument { LoomChildDocument(document: try LoomCompiler.compile("Rect().fillWidth().frame(height: \(height))")) }
        let view = try open("""
        state gap = 400
        ViewThatFits {
            HStack(spacing: 0) { Rect().frame(width: gap, height: 10); Media(gap == 0 ? "second" : "wallet.card").frame(width: 100).id("card") }
            Rect().frame(width: 10, height: 10)
        }
        """, ["wallet.card": bar(20), "second": bar(70)])
        XCTAssertNil(view.childView(id: "card"))
        XCTAssertEqual(view.pendingChildViews.count, 1)
        view.childDocuments["wallet.card"] = try bar(30)
        view.runtime.set("gap", .int(10))
        view.updateNow()
        let first = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertEqual(first.frame.size, CGSize(width: 100, height: 30))
        XCTAssertTrue(view.pendingChildViews.isEmpty)
        view.set("gap", .int(0)); view.updateNow()
        XCTAssertFalse(first.isDescendant(of: view))
        XCTAssertEqual(view.childView(id: "card")?.frame.height, 70)
    }

    func testANewThemeKeepsAChildAndItsStateAndReachesIt() throws {
        let view = try openCard()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(2)]))
        XCTAssertFalse(child.theme.isDark)
        view.theme = .dark
        XCTAssertTrue(child.theme.isDark)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
        XCTAssertFalse(child.theme.isDark)
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(2))
    }

    func testAChildWithoutAHeightIsAsTallAsItsDocument() throws {
        let view = try open("""
        state tall = false
        VStack(alignment: .leading, spacing: 0) {
            Media("wallet.card", state: ["tall": tall]).fillWidth().id("card")
            Rect().frame(width: 10, height: 10).id("below")
        }
        """, ["wallet.card": LoomChildDocument(document: try LoomCompiler.compile("""
        state tall = false
        Rect().fillWidth().frame(height: tall ? 120 : 30)
        """))])
        let child = try XCTUnwrap(view.childView(id: "card")), below = try XCTUnwrap(view.element(id: "below"))
        XCTAssertEqual(child.frame.size, CGSize(width: 300, height: 30))
        XCTAssertEqual(view.rect(of: below).minY, child.convert(child.bounds, to: view).maxY)
        XCTAssertTrue(view.pendingChildViews.isEmpty)
        view.runtime.set("tall", .bool(true))
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.frame.size, CGSize(width: 300, height: 120))
        XCTAssertEqual(view.rect(of: below).minY, child.convert(child.bounds, to: view).maxY)
    }

    func testThePagePlacesAChildThroughItsAncestorMatrix() throws {
        let view = try open("""
        state dx = 30
        VStack { Media("card").frame(width: 100, height: 60) }.transform(matrix: [1, 0, 0, 1, dx, 0])
        """, [:])
        let host = LoomHostView()
        view.media = { _, _ in LoomHostedControl(host, transforms: true) }
        XCTAssertEqual(host.shownFrame.minX - host.frame.minX, 30)
        view.set("dx", .int(40)); view.updateNow()
        XCTAssertEqual(host.shownFrame.minX - host.frame.minX, 40)
        view.set("dx", .int(0)); view.updateNow()
        XCTAssertEqual(host.shownFrame, host.frame)
    }

    func testRepeatedChildrenStayWithTheirKeysWhileTheComposerWaitsForItsSibling() throws {
        let view = try open("""
        state swap = false
        ZStack { for k in (swap ? [2, 1] : [1, 2]) key k { Media("card").id("same").frame(width: 80, height: 60) }
            Media("composer:field").frame(width: 90, height: 24) }.frame(width: 120, height: 100).clip()
        """, [:])
        let editor = LoomHostView()
        var cards: [LoomHostView] = [], ready = false
        view.media = { e, _ in
            if e.style.image == "composer:field" { return LoomViewSlot(editor) }
            guard ready else { return nil }
            let child = LoomHostView(); cards.append(child); return LoomViewSlot(child)
        }
        XCTAssertEqual(editor.frame, CGRect(x: 105, y: 188, width: 90, height: 24))
        let slots = try XCTUnwrap(view.slots), mounted = view.pageSlots.elements
        XCTAssertEqual(mounted.map { slots.host(of: $0) != nil }, [false, false, true])
        ready = true; view.updateNow(); XCTAssertEqual(cards.count, 2)
        XCTAssertEqual(mounted.map { slots.host(of: $0) != nil }, [true, true, true])
        view.set("swap", .bool(true)); view.updateNow()
        XCTAssertEqual(view.subviews.filter { $0 !== editor }, Array(cards.reversed()))
        XCTAssertTrue(editor.superview === view)
    }

    func testChildDocumentsAndTheMediaOfTheHostShareAView() throws {
        let hosted = LoomHostView()
        let view = try open("""
        VStack(alignment: .leading, spacing: 0) {
            Media("wallet.card").frame(width: 200, height: 80).id("card")
            Media("slot").id("slot")
        }
        """, [:])
        view.media = { element, _ in element.style.image == "slot" ? LoomViewSlot(hosted) : nil }
        view.mediaMeasure = { _, _ in CGSize(width: 40, height: 20) }
        XCTAssertNil(view.childView(id: "card"))
        view.childDocuments["wallet.card"] = try card()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.isDescendant(of: view))
        XCTAssertTrue(hosted.isDescendant(of: view))
        XCTAssertEqual(hosted.frame.size, CGSize(width: 40, height: 20))
        XCTAssertNil(view.childView(id: "slot"))
        view.childDocuments["wallet.card"] = try card()
        XCTAssertTrue(hosted.isDescendant(of: view))
        XCTAssertFalse(child.isDescendant(of: view))
        view.media = { _, _ in LoomViewSlot(LoomHostView()) }
        XCTAssertNotNil(view.childView(id: "card"), "A child document comes before the media of the host")
    }

    func testAViewInAChildTakesThePointerOutsideOfItOnlyWhenTheChildDrawsThere() throws {
        for outside in [false, true] {
            var document = try card()
            document.drawsOutsideFrame = outside
            let view = try open("VStack(alignment: .leading, spacing: 0) { Media(\"wallet.card\").frame(width: 200, height: 80).id(\"card\"); Spacer() }", ["wallet.card": document])
            let child = try XCTUnwrap(view.childView(id: "card")), button = LoomHostView()
            button.frame = CGRect(x: 0, y: 90, width: 40, height: 20)
            child.addSubview(button)
            let place = button.convert(button.bounds, to: nil)
            XCTAssertEqual(window.root.hitTest(CGPoint(x: place.midX, y: place.midY)) === button, outside)
            view.removeFromSuperview()
        }
    }

    func testAPressInsideAChildIsForTheChild() throws {
        let view = try openCard(), child = try XCTUnwrap(view.childView(id: "card"))
        let frame = child.convert(child.bounds, to: nil)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: frame.midX, y: frame.midY)) === child)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: frame.midX, y: frame.maxY + 5)) === view)
    }
}
#endif
