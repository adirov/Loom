import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class StickyHeaderTests: LoomUITestCase {
    static let source = """
    state items = []
    ScrollView {
        List(spacing: 0) {
            for item in items key item.id {
                Rect().fill(item.c).frame(height: item.h).fillWidth().sticky(item.header).id("h\\(item.id)")
            }
        }
    }
    """

    static func rows(sections: Int, fixed: Bool = false) -> Value {
        var out: [Value] = []
        for s in 0..<sections {
            out.append(.record(["id": .int(1_000_000 + s), "c": .string("#336699"), "h": .double(30), "header": fixed ? .string("fixed") : .bool(true)]))
            for r in 0..<5 { out.append(.record(["id": .int(s * 100 + r), "c": .string("#cccccc"), "h": .double(44), "header": .bool(false)])) }
        }
        return .list(out)
    }

    func make(_ items: Value, source: String = StickyHeaderTests.source) throws -> LoomView {
        let view = try loomView(source, width: 400, height: 600, encoded: true)
        keepWindow(view, style: [.titled])
        view.runtime.set("items", items)
        view.updateNow(); project(view)
        return view
    }

    private func project(_ view: LoomView) {
        view.rustPage?.flushPendingSync()
        if view.rustPage?.liveSlide().distance == 0 { XCTAssertTrue(view.runtime.pageSession?.adoptFrames(view.runtime, placed: true) == true) }
    }

    func scroll(_ view: LoomView, to y: CGFloat) {
        let s = view.firstScroll()!; view.scroll(s, by: y - s.scrollOffset.y); project(view)
    }

    private func raised(_ layer: CALayer) -> Bool { layer.superlayer?.sublayers?.last === layer }
    private func headerLayer(_ view: LoomView, row: Int) -> CALayer? {
        guard let r = view.runtime.lazyForEaches.first?.lazyRows?[row], let id = view.runtime.rowKey(of: r)?.asInt else { return nil }
        return view.attachmentLayers(id: "h\(id)").first
    }

    func testStickyIndexAndPinning() throws {
        let view = try make(Self.rows(sections: 12))
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertEqual(try view.runtime.headers(fe).sticky, Array(stride(from: 0, to: 72, by: 6)))
        scroll(view, to: 100)
        let pinned = try XCTUnwrap(fe.pinnedHeader)
        XCTAssertTrue(pinned.row === fe.lazyRows?[0])
        XCTAssertEqual(pinned.dy, 100)
        let l = try XCTUnwrap(headerLayer(view, row: 0))
        XCTAssertEqual(l.frame.minY, 100)
        XCTAssertTrue(raised(l))
        scroll(view, to: 235)
        XCTAssertEqual(headerLayer(view, row: 0)?.frame.minY, 220, "pushed off by the next header")
        scroll(view, to: 260)
        XCTAssertTrue(fe.pinnedHeader?.row === fe.lazyRows?[6])
        XCTAssertEqual(headerLayer(view, row: 6)?.frame.minY, 260)
        XCTAssertFalse(headerLayer(view, row: 0).map(raised) ?? false)
        scroll(view, to: 0)
        XCTAssertNil(fe.pinnedHeader)
        XCTAssertEqual(headerLayer(view, row: 0)?.frame.minY, 0)
    }

    func testFixedHeadersAreNotPushed() throws {
        let view = try make(Self.rows(sections: 12, fixed: true))
        scroll(view, to: 235)
        XCTAssertEqual(headerLayer(view, row: 0)?.frame.minY, 235)
    }

    func testFarHeaderIsRealisedAndKept() throws {
        let view = try make(Self.rows(sections: 2_000))
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        scroll(view, to: try XCTUnwrap(fe.rowOffsets.dropFirst(9_000).first) + 120)
        scroll(view, to: try XCTUnwrap(fe.rowOffsets.dropFirst(9_000).first) + 120)
        XCTAssertTrue(fe.pinnedHeader?.row === fe.lazyRows?[9_000])
        let l = try XCTUnwrap(headerLayer(view, row: 9_000))
        XCTAssertEqual(l.convert(l.bounds, to: view.layer).minY, 0)
        XCTAssertNotNil(l.superlayer)
    }

    func testHitTestingFindsThePinnedHeader() throws {
        let view = try make(Self.rows(sections: 12))
        scroll(view, to: 100)
        let hit = view.hit(view.runtime.root, CGPoint(x: 10, y: 10), { $0.kind == .rect })
        XCTAssertTrue(hit?.0 === view.runtime.lazyForEaches.first?.lazyRows?[0]?.children.first)
    }

    func testEditsPatchTheStickyIndex() throws {
        let view = try make(Self.rows(sections: 12))
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        guard case var .list(items) = Self.rows(sections: 12) else { return XCTFail() }
        items.insert(.record(["id": .int(-1), "c": .string("#000000"), "h": .double(30), "header": .bool(true)]), at: 3)
        items.remove(at: 13)
        view.runtime.set("items", .list(items))
        view.updateNow(); project(view)
        var expected: [Int] = []
        for (i, v) in items.enumerated() { if case let .record(r) = v, r["header"]?.isTruthy == true { expected.append(i) } }
        XCTAssertEqual(try view.runtime.headers(fe).sticky, expected)
    }

    private static let mixed = """
    state items = []
    ScrollView {
        List(spacing: 0) {
            for item in items key item.id {
                if item.header { Rect().fill("#336699").frame(height: 30).fillWidth().sticky().id("h\\(item.id)") }
                Rect().fill(item.c).frame(height: 44).fillWidth().id("b\\(item.id)").onTap { emit("row", item.id) }
            }
        }
    }
    """

    private func views(_ view: LoomView, row: Int) throws -> [(top: CGFloat, raised: Bool, layer: CALayer?)] {
        let element = try XCTUnwrap(view.runtime.lazyForEaches.first?.lazyRows?[row]), id = try XCTUnwrap(view.runtime.rowKey(of: element)?.asInt)
        return try ["h", "b"].map {
            let name = "\($0)\(id)", layer = view.attachmentLayers(id: name).first
            let rect = try XCTUnwrap(view.rustPage?.rect(of: name, skipHidden: false))
            if let layer { XCTAssertEqual(rect, layer.convert(layer.bounds, to: view.layer)) }
            return (rect.minY + view.firstScroll()!.scrollOffset.y, layer.map(raised) ?? false, layer)
        }
    }

    func testOnlyTheHeaderOfAMixedRowIsPinned() throws {
        let view = try make(Self.rows(sections: 12), source: Self.mixed)
        for (y, header, row) in [(0, 0, 30), (20, 20, 30), (100, 100, 30), (270, 264, 30), (0, 0, 30)] as [(CGFloat, CGFloat, CGFloat)] {
            scroll(view, to: y)
            let layers = try views(view, row: 0)
            XCTAssertEqual(layers.map(\.top), [header, row], "\(y)")
            XCTAssertEqual(layers.map(\.raised), [y != 0, false], "\(y)")
        }
        scroll(view, to: 300)
        XCTAssertEqual(try views(view, row: 6).map(\.top), [300, 324])
        XCTAssertTrue(try views(view, row: 0).allSatisfy { !$0.raised })
    }

    func testAnAnimatedUpdateLeavesThePinnedHeaderOfAMixedRowAtRest() throws {
        let view = try make(Self.rows(sections: 12), source: Self.mixed)
        view.structuralAnimation = 0.2
        scroll(view, to: 100)
        guard case var .list(items) = Self.rows(sections: 12) else { return XCTFail() }
        items.insert(.record(["id": .int(-5), "c": .string("#000000"), "h": .double(44), "header": .bool(false)]), at: 4)
        view.runtime.set("items", .list(items))
        view.updateNow(); project(view)
        let layers = try views(view, row: 0)
        XCTAssertEqual(try XCTUnwrap(layers.first).top, view.firstScroll()!.scrollOffset.y)
        XCTAssertEqual(try layers.map { try XCTUnwrap($0.layer).animationKeys() ?? [] }, [[], []])
    }

    func testAnimatedUpdateKeepsThePinnedHeader() throws {
        let view = try make(Self.rows(sections: 12))
        view.structuralAnimation = 0.2
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        scroll(view, to: 100)
        guard case var .list(items) = Self.rows(sections: 12) else { return XCTFail() }
        items.insert(.record(["id": .int(-5), "c": .string("#000000"), "h": .double(44), "header": .bool(false)]), at: 4)
        view.runtime.set("items", .list(items))
        view.updateNow(); project(view)
        XCTAssertTrue(fe.pinnedHeader?.row === fe.lazyRows?[0])
        XCTAssertEqual(headerLayer(view, row: 0)?.frame.minY, view.firstScroll()!.scrollOffset.y)
        XCTAssertTrue(raised(try XCTUnwrap(headerLayer(view, row: 0))))
    }

    func testStickyInsideAConditionalBranch() throws {
        let source = """
        state items = []
        ScrollView {
            List(spacing: 0) {
                for item in items key item.id {
                    if item.header {
                        Rect().fill(item.c).frame(height: item.h).fillWidth().sticky().id("h\\(item.id)")
                    } else {
                        Rect().fill(item.c).frame(height: item.h).fillWidth()
                    }
                }
            }
        }
        """
        let view = try make(Self.rows(sections: 12), source: source)
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertEqual(try view.runtime.headers(fe).sticky, Array(stride(from: 0, to: 72, by: 6)))
        scroll(view, to: 235)
        _ = try XCTUnwrap(fe.lazyRows?[0])
        let l = try XCTUnwrap(headerLayer(view, row: 0))
        XCTAssertEqual(l.frame.minY, 220)
        XCTAssertTrue(raised(l))
    }

    func testTheHeaderOfTheNextListPushesThePinnedHeader() throws {
        let source = try Self.fixture("row-pin-next-list")
        let view = try rendered(source, width: 300, height: 400)
        func top(_ id: String) -> CGFloat? { view.rustPage?.rect(of: id, skipHidden: false)?.minY }
        scroll(view, to: 400)
        XCTAssertEqual(top("a0"), 0)
        scroll(view, to: 780)
        XCTAssertEqual(top("b0"), 20)
        XCTAssertEqual(top("a0"), -20)
        scroll(view, to: 900)
        XCTAssertEqual(top("b0"), 0)
        let first = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertNil(view.attachmentLayers(id: "a0").first)
        XCTAssertNil(first.pinnedHeader)
        XCTAssertLessThan(first.frame.minY + (try XCTUnwrap(first.rowOffsets.first)) - view.firstScroll()!.scrollOffset.y, -40)
    }
}
