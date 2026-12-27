import AppKit
import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class HiddenLoadMoreTests: XCTestCase {
    func testHiddenScrollDoesNotLoadPagesUntilItIsShown() throws {
        let (view, window) = try hosted(Self.fixture("hidden-scroll-load-more"))
        defer { window.close() }
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(0))

        view.runtime.set("hidden", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(1))

        view.runtime.set("hidden", .bool(true))
        view.runtime.set("loading", .bool(true))
        view.updateNow()
        view.runtime.set("loading", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(1))

        view.runtime.set("hidden", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(2))

        view.runtime.set("hidden", .bool(true))
        view.runtime.set("revision", .int(1))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(2))

        view.runtime.set("hidden", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(3))
    }

    private func hosted(_ source: String) throws -> (LoomView, NSWindow) {
        let frame = NSRect(x: 0, y: 0, width: 300, height: 240)
        let window = makeWindow(frame: frame, deferred: true)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame)
        window.contentView = view
        view.updateNow()
        return (view, window)
    }

    func testListsWithoutIdsInOneScrollViewLoadTogether() throws {
        for secondToken in ["rows", "rows + 100"] {
            let (view, window) = try hosted("""
            state rows = 1
            state loads = 0
            ScrollView {
                VStack {
                    VStack { Text("First") }.loadMore(token: rows)
                    VStack { Text("Second") }.loadMore(token: \(secondToken))
                }
            }
            on loadMore(id) { if id == "list" { loads = loads + 1 } }
            """)
            defer { window.close() }
            view.checkLoadMore()
            view.checkLoadMore()
            XCTAssertEqual(view.runtime.value(of: "loads"), .int(1), secondToken)
            view.runtime.set("rows", .int(2))
            view.updateNow()
            view.checkLoadMore()
            XCTAssertEqual(view.runtime.value(of: "loads"), .int(2), secondToken)
        }
    }

    func testAListKeepsItsPageWhenTheOneBeforeItLeaves() throws {
        let (view, window) = try hosted(Self.fixture("conditional-load-more"))
        defer { window.close() }
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(2))
        view.runtime.set("first", .bool(false))
        view.updateNow()
        view.checkLoadMore()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(2))
    }

    func testListsWithoutIdsEachLoadOnce() throws {
        let (view, window) = try hosted(Self.fixture("two-pages-load-more"))
        defer { window.close() }
        view.checkLoadMore()
        view.checkLoadMore()
        XCTAssertEqual(view.runtime.value(of: "loads"), .int(2))
    }
}
