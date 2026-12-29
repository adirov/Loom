import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RaisedPlacementGeometryTests: XCTestCase {
    private let area = CGRect(x: 0, y: 0, width: 200, height: 300)
    private var runtime: LoomTestPage!

    override func setUpWithError() throws {
        runtime = try makeRuntime(strip: "ScrollView(.horizontal)")
    }

    private func makeRuntime(strip: String) throws -> LoomTestPage {
        LoomTestPage(document: try LoomCompiler.compile("""
        state page = 0
        ZStack {
            \(strip) {
                ScrollView(.horizontal) {
                    ZStack { Rect().id("pill") }.cornerRadius(12).clip().id("card")
                }.id("inner")
            }.id("strip")
        }.cornerRadius(6).clip().id("page")
        """))
    }

    private func element(_ id: String) throws -> Element {
        func find(in element: Element) -> Element? {
            if element.style.id == id { return element }
            for child in element.children {
                if let found = find(in: child) { return found }
            }
            return nil
        }
        return try XCTUnwrap(find(in: runtime.root))
    }

    private func place(at origin: CGPoint = .zero, area: CGRect? = nil, limit: CGRect?, inScroll: Bool = false, until scroll: String? = nil,
                       frames: [String: CGRect]) throws -> (placement: LoomRaisedPlacement, asked: [String]) {
        var asked: [String] = []
        let placement = LoomRaisedPlacement(of: try element("pill"), at: origin, area: area ?? self.area, limit: limit, inScroll: inScroll,
                                            until: try scroll.map(element)) {
            asked.append($0.style.id)
            return frames[$0.style.id]
        }
        return (placement, asked)
    }

    func testContentOutsideEveryClipCoversTheWholeArea() throws {
        let (placement, asked) = try place(at: CGPoint(x: 30, y: 40), limit: area, frames: [:])
        XCTAssertEqual(placement.clip, area)
        XCTAssertEqual(placement.visible, area)
        XCTAssertEqual(placement.bounds, CGRect(x: -30, y: -40, width: 200, height: 300))
        XCTAssertEqual(placement.cornerRadius, 0)
        XCTAssertFalse(placement.clipped)
        XCTAssertNil(placement.maskFrame)
        XCTAssertEqual(asked, ["card", "inner", "strip", "page"], "an ancestor drawn elsewhere is skipped")
    }

    func testTheNearestClipIsCutToTheAreaAndLimitsTheRadius() throws {
        let page = CGRect(x: 0, y: 0, width: 20, height: 20)
        let (placement, asked) = try place(at: CGPoint(x: 160, y: 12), limit: area, frames: ["card": CGRect(x: 150, y: 10, width: 100, height: 16), "page": page])
        XCTAssertEqual(placement.clip, CGRect(x: 150, y: 10, width: 50, height: 16))
        XCTAssertEqual(placement.bounds, CGRect(x: -10, y: -2, width: 50, height: 16))
        XCTAssertEqual(placement.cornerRadius, 8)
        XCTAssertTrue(placement.clipped)
        XCTAssertNil(placement.maskFrame)
        XCTAssertEqual(asked, ["card", "inner", "strip"], "a farther clip is not measured")

        let outer = try place(limit: area, frames: ["page": page]).placement
        XCTAssertEqual(outer.clip, page)
        XCTAssertEqual(outer.cornerRadius, 6)
    }

    func testHorizontalScrollersMaskOnlyWhatTheyCut() throws {
        let card = CGRect(x: -20, y: 0, width: 100, height: 40), origin = CGPoint(x: 5, y: 5)
        let cut = try place(at: origin, limit: area, frames: ["card": card, "inner": CGRect(x: 10, y: 0, width: 90, height: 50), "strip": CGRect(x: 0, y: 0, width: 60, height: 50)]).placement
        XCTAssertEqual(cut.clip, CGRect(x: 0, y: 0, width: 80, height: 40))
        XCTAssertEqual(cut.bounds, CGRect(x: -5, y: -5, width: 80, height: 40))
        XCTAssertEqual(cut.visible, CGRect(x: 10, y: 0, width: 50, height: 40))
        XCTAssertEqual(cut.maskFrame, CGRect(x: 5, y: -5, width: 50, height: 40))

        let whole = try place(at: origin, limit: area, frames: ["card": card, "strip": CGRect(x: 0, y: 0, width: 80, height: 40)]).placement
        XCTAssertEqual(whole.visible, whole.clip)
        XCTAssertNil(whole.maskFrame)

        let away = try place(at: origin, limit: area, frames: ["card": card, "strip": CGRect(x: 300, y: 0, width: 50, height: 50)]).placement
        XCTAssertEqual(away.clip, cut.clip)
        XCTAssertEqual(away.visible, .zero)
        XCTAssertEqual(away.maskFrame, CGRect(x: -5, y: -5, width: 0, height: 0))
    }

    func testAPagerIsNotAViewport() throws {
        runtime = try makeRuntime(strip: "Pager(selection: $page)")
        XCTAssertTrue(try element("strip").style.pager)
        let placement = try place(limit: area, frames: ["strip": CGRect(x: 0, y: 0, width: 60, height: 50)]).placement
        XCTAssertEqual(placement.visible, area)
        XCTAssertNil(placement.maskFrame)
    }

    func testAClipOutsideTheAreaLeavesNothing() throws {
        let placement = try place(at: CGPoint(x: 30, y: 40), limit: area, frames: ["card": CGRect(x: 500, y: 500, width: 10, height: 10)]).placement
        XCTAssertEqual(placement.clip, .zero)
        XCTAssertEqual(placement.visible, .zero)
        XCTAssertEqual(placement.bounds, CGRect(x: -30, y: -40, width: 0, height: 0))
        XCTAssertEqual(placement.cornerRadius, 0)
        XCTAssertTrue(placement.clipped)
    }

    func testContentInAScrollStopsAtItsFirstClip() throws {
        let document = CGRect(x: 0, y: 0, width: 100, height: 60)
        let raised = LoomMediaScrollGeometry.raisedBounds(documentBounds: document, containerBounds: area)
        let frames = ["card": CGRect(x: 0, y: 40, width: 100, height: 60), "strip": CGRect(x: 0, y: 0, width: 10, height: 10)]
        let above = try place(area: raised, limit: document, inScroll: true, frames: frames)
        XCTAssertEqual(above.placement.clip, CGRect(x: 0, y: 40, width: 100, height: 20))
        XCTAssertEqual(above.placement.cornerRadius, 10)
        XCTAssertNil(above.placement.maskFrame)
        XCTAssertEqual(above.asked, ["card"])

        let overMedia = try place(area: raised, limit: nil, inScroll: true, until: "strip", frames: frames).placement
        XCTAssertEqual(overMedia.clip, CGRect(x: 0, y: 40, width: 100, height: 60), "content over media may leave a short document")
        XCTAssertEqual(overMedia.cornerRadius, 12)
        XCTAssertEqual(overMedia.visible, overMedia.clip)
    }

    func testTheSearchForAClipEndsAtTheScroll() throws {
        let raised = CGRect(x: 0, y: 0, width: 100, height: 300)
        let (placement, asked) = try place(area: raised, limit: nil, inScroll: true, until: "strip", frames: ["page": area])
        XCTAssertEqual(placement.clip, raised)
        XCTAssertFalse(placement.clipped)
        XCTAssertEqual(asked, ["card"])
    }
}
