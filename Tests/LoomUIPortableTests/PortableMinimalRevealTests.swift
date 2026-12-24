#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableMinimalRevealTests: XCTestCase {
    private func rows(_ count: Int, _ changed: [Int: Double] = [:]) -> Value {
        let heights: [Int: Double] = [1: 52, 7: 50, 8: 48, 249: 60, 250: 52]
        return .list((0..<count).map { .record(["id": .int($0), "height": .double(changed[$0] ?? heights[$0] ?? 40)]) })
    }

    private func list(_ count: Int = 400) throws -> (LoomView, Element) {
        let source = """
        state items = []
        state other = 0
        ScrollView {
            List(spacing: 0) {
                for item in items key item.id {
                    Rect().fill("#3366cc").frame(height: item.height).fillWidth().id("r\\(item.id)")
                }
            }
        }
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["items": rows(count)],
                            frame: CGRect(x: 0, y: 0, width: 400, height: 300), trust: .app)
        return (view, try XCTUnwrap(view.firstScroll()))
    }

    private func settle(_ view: LoomView, line: UInt = #line) {
        for _ in 0..<4 {
            let turn = expectation(description: "turn")
            DispatchQueue.main.async { turn.fulfill() }
            wait(for: [turn], timeout: 20)
        }
        XCTAssertFalse(view.pendingRevealScheduled, line: line)
    }

    private func reveal(_ id: String, _ edge: String, _ previous: String? = nil, in view: LoomView, line: UInt = #line) {
        view.revealMinimalWhenReady(id: id, edge: edge, previous: previous)
        settle(view, line: line)
        XCTAssertNil(view.pendingReveal, line: line)
    }

    func testARevealWaitsForItsRowWhileTheListStays() throws {
        let (view, scroll) = try list(40)
        view.updateNow()
        view.revealMinimalWhenReady(id: "r250", edge: "bottom")
        view.updateNow()
        XCTAssertEqual(view.pendingReveal?.id, "r250")
        settle(view)
        view.runtime.set("other", .int(1))
        view.updateNow()
        XCTAssertEqual(view.pendingReveal?.id, "r250")
        view.scroll(scroll, toOffset: 900, animated: false)
        view.updateNow()
        settle(view)
        XCTAssertEqual(view.pendingReveal?.id, "r250")
        XCTAssertEqual(scroll.scrollOffset.y, 900)
        view.runtime.set("items", rows(400))
        view.updateNow()
        settle(view)
        XCTAssertNil(view.pendingReveal)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "r250"))).maxY, view.rect(of: scroll).maxY)
    }

    func testARevealExpiresWhenTheRowsChangeWithoutItsRow() throws {
        let (view, scroll) = try list(40)
        var ended = 0
        view.revealMinimalWhenReady(id: "r250", edge: "bottom") { ended += 1 }
        settle(view)
        XCTAssertEqual(ended, 0)
        view.runtime.set("items", rows(40, [1: 60]))
        view.updateNow()
        XCTAssertNil(view.pendingReveal)
        XCTAssertEqual(ended, 1)
        view.runtime.set("items", rows(400))
        view.updateNow()
        settle(view)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testARevealPutsItsRowAtTheEdgeItCameFrom() throws {
        let (view, scroll) = try list()
        for (start, id, edge, previous, offset) in [
            (30, "r8", "top", nil, 342), (400, "r8", "bottom", nil, 90), (0, "r8", "top", "r7", 292), (400, "r8", "bottom", "r9", 130),
            (0, "r8", "top", "r250", 290), (70, "r5", "top", nil, 70), (70, "r5", "bottom", nil, 70), (9000, "r0", "bottom", nil, 0)
        ] as [(CGFloat, String, String, String?, CGFloat)] {
            view.scroll(scroll, toOffset: start, animated: false)
            view.updateNow()
            reveal(id, edge, previous, in: view)
            XCTAssertEqual(scroll.scrollOffset.y, offset, "\(id) \(edge) \(previous ?? "")")
        }
        reveal("r399", "bottom", in: view)
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
    }

    func testARowFarAwayIsBuiltAndMeetsTheEdge() throws {
        for (edge, previous) in [("top", nil), ("bottom", nil), ("top", "r249")] as [(String, String?)] {
            let (view, scroll) = try list()
            XCTAssertNil(view.element(id: "r250"))
            reveal("r250", edge, previous, in: view)
            let row = view.rect(of: try XCTUnwrap(view.element(id: "r250"))), viewport = view.rect(of: scroll)
            XCTAssertEqual(edge == "top" ? row.minY - viewport.minY : viewport.maxY - row.maxY, previous == nil ? 0 : 60, "\(edge) \(previous ?? "")")
            XCTAssertTrue((view.surface as? LoomPlainSurface)?.session.keptElements.isEmpty == true)
        }
    }

    func testARevealPutsItsRowInTheMiddle() throws {
        let (view, scroll) = try list()
        for (id, offset) in [("r20", 700), ("r19", 660), ("r0", 0), ("r2", 0)] as [(String, CGFloat)] {
            XCTAssertTrue(view.reveal(id: id))
            XCTAssertEqual(scroll.scrollOffset.y, offset, id)
        }
        view.revealWhenReady(id: "r6")
        settle(view)
        XCTAssertNil(view.pendingReveal)
        XCTAssertEqual(scroll.scrollOffset.y, 122)
        for id in ["r250", "r40", "r249"] {
            XCTAssertNil(view.element(id: id))
            XCTAssertTrue(view.reveal(id: id))
            XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: id))).midY, view.rect(of: scroll).midY, accuracy: 0.5, id)
        }
        XCTAssertTrue(view.reveal(id: "r399"))
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
        XCTAssertFalse(view.reveal(id: "missing"))
        XCTAssertTrue((view.surface as? LoomPlainSurface)?.session.keptElements.isEmpty == true)
    }

    func testTheScrollOfARevealIsToldFromTheScrollOfTheUser() throws {
        let (view, scroll) = try list()
        var heard: [String] = []
        view.onScroll = { [weak view] _ in heard.append(view?.isPlacingMinimalReveal == true ? "reveal" : "user") }
        view.advanceScrolling()
        view.revealMinimalWhenReady(id: "r20", edge: "bottom") { heard.append("placed") }
        settle(view)
        XCTAssertEqual(heard, ["reveal", "placed"])
        view.scrollByUser(scroll, by: 40)
        view.advanceScrolling()
        XCTAssertEqual(heard, ["reveal", "placed", "user"])
    }

    func testAReleasedViewEndsItsReveal() throws {
        for waits in [false, true] {
            var ended = 0
            weak var released: LoomView?
            do {
                let (view, _) = try list(40)
                view.revealMinimalWhenReady(id: "r250", edge: "bottom") { ended += 1 }
                if waits { settle(view) }
                XCTAssertEqual(ended, 0)
                released = view
            }
            XCTAssertNil(released)
            XCTAssertEqual(ended, 1)
        }
    }

    func testAnotherScrollOrDocumentEndsAWaitingReveal() throws {
        let (view, scroll) = try list(40)
        let other = try LoomCompiler.compile("Rect()"), context = LoomUIContext(theme: .light, localize: { $0 })
        for (name, end) in [("user", { view.scrollByUser(scroll, by: 40) }), ("wheel", { view.userScrolled() }), ("reveal", { _ = view.reveal(id: "r3") }),
                            ("document", { view.update(context: context, document: other) })] as [(String, () -> Void)] {
            var ended = 0
            view.revealMinimalWhenReady(id: "r250", edge: "bottom") { ended += 1 }
            settle(view)
            XCTAssertEqual(ended, 0, name)
            end()
            XCTAssertNil(view.pendingReveal, name)
            XCTAssertEqual(ended, 1, name)
        }
    }
}
#endif
