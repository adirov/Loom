import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HorizontalListTests: XCTestCase {
    static let source = """
    state items = []
    ScrollView(.horizontal) {
        List(.horizontal, spacing: 4) {
            for item in items key item.id {
                Rect().fill("#336699").frame(width: item.w).fillHeight().id("col\\(item.id)")
            }
        }
    }.frame(width: 400, height: 80)
    """

    static func items(_ n: Int, width: (Int) -> Double = { _ in 60 }) -> Value {
        .list((0..<n).map { .record(["id": .int($0), "w": .double(width($0))]) })
    }

    func make(_ items: Value, rightToLeft: Bool = false) throws -> (LoomView, NSWindow) {
        let view = try loomView(Self.source, width: 400, height: 80, encoded: true)
        let window = makeWindow(view, style: [.titled])
        if rightToLeft { view.userInterfaceLayoutDirection = .rightToLeft }
        view.runtime.set("items", items)
        view.updateNow()
        return (view, window)
    }

    private func columns(_ view: LoomView) throws -> Element {
        view.rustPage?.flushPendingSync()
        XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true))
        return try XCTUnwrap(view.runtime.lazyForEaches.first)
    }

    private func strip(_ view: LoomView) throws -> Element { try XCTUnwrap(view.rustPage?.liveScrolls.first { $0.kind == .hscroll }) }

    func testCompilesToAHorizontalList() throws {
        let doc = try LoomCompiler.compile(Self.source)
        XCTAssertTrue(doc.nodes.contains { $0.kind == .hlist })
        XCTAssertFalse(doc.nodes.contains { $0.kind == .list })
        let lazy = try LoomCompiler.compile("ScrollView(.horizontal) { LazyHStack { for i in range(3) { Rect() } } }")
        XCTAssertTrue(lazy.nodes.contains { $0.kind == .hlist })
    }

    func testOnlyVisibleColumnsAreRealised() throws {
        let (view, window) = try make(Self.items(10_000))
        defer { window.close() }
        let fe = try columns(view)
        XCTAssertEqual(fe.rowCount, 10_000)
        XCTAssertLessThan(fe.children.count, 40)
        XCTAssertEqual(fe.rowOffsets[1], 64)
        let s = try strip(view)
        XCTAssertEqual(s.contentSize.width, 10_000 * 64 - 4, accuracy: 0.5)
        let row = try XCTUnwrap(fe.lazyRows?[2])
        XCTAssertEqual(row.children.first?.frame, CGRect(x: 128, y: 0, width: 60, height: 80))
    }

    func testScrollingRealisesAndReleasesColumns() throws {
        let (view, window) = try make(Self.items(10_000))
        defer { window.close() }
        let s = try strip(view)
        view.scroll(s, byX: 64 * 5_000)
        for _ in 0..<20 { view.scroll(s, byX: 1) }
        let deadline = Date().addingTimeInterval(5)
        while view.hasPendingPrefetch && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
        }
        XCTAssertFalse(view.hasPendingPrefetch)
        let fe = try columns(view)
        XCTAssertNotNil(fe.lazyRows?[5_002])
        XCTAssertNil(fe.lazyRows?[3])
        XCTAssertLessThan(fe.children.count, 60)
        let l = try XCTUnwrap(view.rustPage?.layers(id: "col5002").first)
        XCTAssertEqual(l.convert(l.bounds, to: view.layer).minX + s.scrollOffset.x, 64 * 5_002)
    }

    func testVariableWidthsAnchorTheScroll() throws {
        let (view, window) = try make(Self.items(2_000, width: { $0 % 3 == 0 ? 120 : 40 }))
        defer { window.close() }
        let s = try strip(view)
        view.scroll(s, byX: 20_000)
        for _ in 0..<5 { view.scroll(s, byX: 1) }
        let fe = try columns(view)
        let first = try XCTUnwrap((0..<2_000).first { i in fe.lazyRows?[i] != nil && fe.rowOffsets[i] + (fe.lazyRows?[i]?.children.first?.frame.width ?? 0) > s.scrollOffset.x })
        XCTAssertNotNil(fe.lazyRows?[first])
        XCTAssertEqual(fe.lazyRows?[first]?.children.first?.frame.width, first % 3 == 0 ? 120 : 40)
    }

    func testRightToLeftColumnsStayInPlaceWhileWidthsAreMeasured() throws {
        let (view, window) = try make(Self.items(2_000, width: { $0 % 3 == 0 ? 120 : 40 }), rightToLeft: true)
        defer { window.close() }
        let fe = try columns(view), s = try strip(view)
        func frame(_ i: Int) -> CGRect? { fe.lazyRows?[i]?.children.first?.frame }
        func check(_ delta: CGFloat) throws {
            let i = try XCTUnwrap((0..<2_000).first { i in frame(i).map { (100..<250).contains($0.minX - s.scrollOffset.x) } == true })
            let before = try XCTUnwrap(frame(i)).minX - s.scrollOffset.x
            view.scroll(s, byX: delta)
            _ = try columns(view)
            XCTAssertEqual(try XCTUnwrap(frame(i)).minX - s.scrollOffset.x, before - delta, accuracy: 0.5)
            for k in 0..<2_000 {
                guard let f = frame(k) else { continue }
                XCTAssertEqual(f.maxX, s.contentSize.width - fe.rowOffsets[k], accuracy: 0.5)
            }
        }
        for _ in 0..<10 { try check(-50) }
        view.scroll(s, byX: -20_000)
        view.scroll(s, byX: -1)
        _ = try columns(view)
        for _ in 0..<20 { try check(50) }
    }

    func testAStripScrollsBackToItsStartAwayFromTheTabItRevealed() throws {
        for alignment in ["", ", justify: .center"] {
            for tab in [12, 21, 39] {
                let view = try rendered("""
                state widths = [60, 180, 40, 100, 40, 120, 60, 40]
                ScrollView(.horizontal, reveal: "tab \(tab)"\(alignment)) {
                    List(.horizontal, spacing: 0) { for i in range(40) key i { Rect().frame(width: widths[i % 8], height: 20).id("tab \\(i)") } }.padding(8)
                }.frame(width: 200, height: 40)
                """, width: 200, height: 40)
                let strip = try strip(view)
                XCTAssertGreaterThan(strip.scrollOffset.x, 0)
                for _ in 0..<80 { view.scroll(strip, byX: -50) }
                XCTAssertEqual(strip.scrollOffset.x, 0, "\(tab)\(alignment)")
            }
        }
    }

    func testAScrolledStripKeepsItsColumnsWhenOthersArrive() throws {
        guard case let .list(items) = Self.items(110) else { return XCTFail() }
        for (rightToLeft, animation) in [(false, 0), (false, 0.2), (true, 0), (true, 0.2)] {
            for (pull, from, to) in [(nil, 0, 100), (30, 0, 100), (30, 10, 110)] as [(CGFloat?, Int, Int)] {
                let (view, window) = try make(.list(Array(items[10..<100])), rightToLeft: rightToLeft)
                defer { window.close() }
                view.structuralAnimation = animation
                let s = try strip(view), way: CGFloat = rightToLeft ? -1 : 1
                view.scroll(s, byX: way * (pull == nil ? 1_290 : 9_999))
                s.elasticOffsets = pull != nil
                s.scrollOffset.x += way * (pull ?? 0)
                view.updateNow()
                func shownColumns() throws -> [Int: (x: CGFloat, layer: CALayer)] {
                    var shown: [Int: (x: CGFloat, layer: CALayer)] = [:]
                    for case let row? in try columns(view).lazyRows ?? [] {
                        guard let id = view.runtime.rowKey(of: row)?.asInt, let e = row.children.first, (-59..<400).contains(e.frame.minX - s.scrollOffset.x) else { continue }
                        shown[id] = (e.frame.minX - s.scrollOffset.x, try XCTUnwrap(view.rustPage?.layers(id: "col\(id)").first))
                    }
                    return shown
                }
                let before = try shownColumns(), name = "\(rightToLeft) \(animation) \(String(describing: pull)) \(from)"
                view.runtime.set("items", .list(Array(items[from..<to])))
                view.updateNow()
                let after = try shownColumns()
                XCTAssertGreaterThan(before.count, 5, name)
                for (id, column) in before {
                    XCTAssertEqual(try XCTUnwrap(after[id], name).x, column.x, accuracy: 0.01, name)
                    XCTAssertTrue(after[id]?.layer.animationKeys()?.allSatisfy { !["position", "transform.translation.x"].contains($0) } ?? true, name)
                }
            }
        }
    }

    func testAnimatedInsertSlidesColumns() throws {
        let (view, window) = try make(Self.items(20))
        defer { window.close() }
        view.structuralAnimation = 0.2
        guard case var .list(items) = Self.items(20) else { return XCTFail() }
        items.insert(.record(["id": .int(100), "w": .double(60)]), at: 1)
        view.runtime.set("items", .list(items))
        view.updateNow()
        let moved = try XCTUnwrap(view.rustPage?.layers(id: "col1").first)
        XCTAssertEqual(try columns(view).lazyRows?[2]?.children.first?.frame.minX, 128)
        XCTAssertEqual((moved.animation(forKey: "transform.translation.x") as? CAKeyframeAnimation)?.values?.first as? CGFloat, -64)
        let inserted = try XCTUnwrap(view.rustPage?.layers(id: "col100").first)
        XCTAssertEqual((inserted.animation(forKey: "opacity") as? CAKeyframeAnimation)?.values?.first as? CGFloat, 0)
    }
}
