import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class InteractionHostTests: XCTestCase {
    private final class Proxy: LoomInteractionProxy {
        var isHeld = false
        var capturesSnapshot = true
        var frame = CGRect.zero
        var radius: CGFloat = 0
        var detached = 0
        func place(_ frame: CGRect, cornerRadius: CGFloat) { (self.frame, radius) = (frame, cornerRadius) }
        func detach() { detached += 1 }
    }

    private final class Host: LoomInteractionHost {
        let runtime: LoomTestPage
        let interactionBounds = CGRect(x: 0, y: 0, width: 200, height: 200)
        let interactionScale: CGFloat = 2
        var interactionProxies: [String: Proxy] = [:]
        var interactionHidden: Set<String> = []
        var frames: [String: CGRect] = [:]
        var concealed: [String] = []
        var pictures: [String: LoomInteractionPicture<LoomPixelImage>] = [:]
        var drawn: [String] = []
        var changes = 0

        init(_ source: String) throws {
            runtime = LoomTestPage(document: try LoomCompiler.compile(source, trust: .app), trust: .app)
        }

        var interactionRoot: Element { runtime.root }
        func interactionElement(_ id: String) -> Element? { runtime.element(id) }
        func interactionFrame(_ element: Element) -> CGRect { frames[element.style.id] ?? CGRect(x: 10, y: 10, width: 40, height: 20) }
        func interactionRadius(_ element: Element) -> CGFloat { 6 }
        func makeInteractionProxy(_ id: String) -> Proxy { Proxy() }
        func attachInteractionProxy(_ proxy: Proxy) {}
        func concealElement(_ element: Element, _ hidden: Bool) { concealed.append("\(element.style.id) \(hidden)") }
        func interactionPicture(of element: Element) -> LoomInteractionPicture<LoomPixelImage> { pictures[element.style.id] ?? .drawn }
        func drawnPicture(of element: Element, on canvas: LoomInteractionCanvas) -> LoomPixelImage? {
            drawn.append("\(element.style.id) \(canvas.width) \(canvas.height)")
            return LoomBitmap.image([UInt8](repeating: 255, count: canvas.width * canvas.height * 4), width: canvas.width, height: canvas.height, bytesPerRow: canvas.width * 4, space: LoomRasterSpace.sRGB)
        }
        func interactionDidChange() { changes += 1 }
    }

    private let page = """
    state shown = true
    VStack {
        if shown { Rect().frame(width: 40, height: 20).id("a") }
        Rect().frame(width: 40, height: 20).id("b")
    }
    """

    func testASnapshotUsesTheHostScaleUnlessTheElementProvidesItsPicture() throws {
        let host = try Host(page)
        XCTAssertNil(host.interactionSnapshot(id: "missing"))
        let image = try XCTUnwrap(host.interactionSnapshot(id: "a"))
        host.pictures["a"] = .contents(image)
        XCTAssertTrue(host.interactionSnapshot(id: "a") === image)
        host.pictures["a"] = .supplied(nil)
        XCTAssertNil(host.interactionSnapshot(id: "a"))
        XCTAssertEqual(host.drawn, ["a 80 40"])
    }

    func testAProtectedAncestorStopsTheSnapshotBeforeDrawing() throws {
        let host = try Host(page + ".preventsCapture()")
        XCTAssertNil(host.interactionSnapshot(id: "a"))
        XCTAssertTrue(host.drawn.isEmpty)
    }

    func testAProxyIsReusedAndFollowsItsElement() throws {
        let host = try Host(page)
        let first = try XCTUnwrap(host.interactionProxy(id: "a", capturesSnapshot: true))
        XCTAssertEqual(first.frame, CGRect(x: 10, y: 10, width: 40, height: 20))
        XCTAssertEqual(first.radius, 6)
        host.frames["a"] = CGRect(x: 0, y: 0, width: 80, height: 50)
        XCTAssertTrue(host.interactionProxy(id: "a", capturesSnapshot: false) === first)
        XCTAssertEqual(first.frame, CGRect(x: 0, y: 0, width: 80, height: 50))
        XCTAssertFalse(first.capturesSnapshot)
    }

    func testAProxyOutsideTheViewGoesUnlessItIsInUse() throws {
        let host = try Host(page)
        let proxy = try XCTUnwrap(host.interactionProxy(id: "a", capturesSnapshot: true))
        host.frames["a"] = CGRect(x: 500, y: 0, width: 40, height: 20)
        proxy.isHeld = true
        XCTAssertNil(host.interactionProxy(id: "a", capturesSnapshot: true))
        XCTAssertEqual(proxy.detached, 0)
        proxy.isHeld = false
        XCTAssertNil(host.interactionProxy(id: "a", capturesSnapshot: true))
        XCTAssertEqual(proxy.detached, 1)
        XCTAssertTrue(host.interactionProxies.isEmpty)
    }

    func testANewProxyClearsThoseWhoseElementsAreGone() throws {
        let host = try Host(page)
        let gone = try XCTUnwrap(host.interactionProxy(id: "a", capturesSnapshot: true))
        host.runtime.set("shown", .bool(false))
        host.runtime.flush()
        XCTAssertNotNil(host.interactionProxy(id: "b", capturesSnapshot: true))
        XCTAssertEqual(gone.detached, 1)
        XCTAssertEqual(Array(host.interactionProxies.keys), ["b"])
    }

    func testHoldingHidesTheElementAndReleasingDropsTheProxyToo() throws {
        let host = try Host(page)
        let proxy = try XCTUnwrap(host.interactionProxy(id: "a", capturesSnapshot: true))
        host.holdInteraction(true, id: "a")
        host.applyInteractionHidden()
        XCTAssertEqual(host.concealed, ["a true", "a true"])
        host.dropInteractionProxy(id: "a")
        XCTAssertEqual(proxy.detached, 0)
        host.releaseInteraction(id: "a")
        XCTAssertEqual(host.concealed.last, "a false")
        XCTAssertEqual(proxy.detached, 1)
        XCTAssertTrue(host.interactionHidden.isEmpty)
        XCTAssertEqual(host.changes, 2)
        host.holdInteraction(true, id: "missing")
        XCTAssertEqual(host.interactionHidden, ["missing"])
        XCTAssertEqual(host.concealed.count, 3)
    }
}
