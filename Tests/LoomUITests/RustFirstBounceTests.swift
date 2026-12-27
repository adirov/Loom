#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RustFirstBounceTests: XCTestCase {
    private func withList(rows: Int, opensAtEnd: Bool = false, rust: Bool = true, _ body: (LoomView, Element, () -> CGFloat?) throws -> Void) throws {
        let wasOn = LoomRustPage.isOn, old = getenv("TG_RUST_UI").map { String(cString: $0) }
        setenv("TG_RUST_UI", rust ? "1" : "0", 1)
        LoomRustPage.isOn = rust
        defer {
            LoomRustPage.isOn = wasOn
            if let old { setenv("TG_RUST_UI", old, 1) } else { unsetenv("TG_RUST_UI") }
        }
        let list = Value.list((0 ..< rows).map { .record(["id": .int($0), "height": .int(30 + $0 % 7 * 5)]) })
        let source = "state rows = []\nScrollView\(opensAtEnd ? "(anchor: .bottom)" : "") { List(spacing: 0) { for item in rows key item.id { Rect().fill(.accent).frame(height: item.height).fillWidth() } } }"
        let size = CGSize(width: 300, height: 400)
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: ["rows": list], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.orderFrontRegardless()
        defer { window.close() }
        view.updateNow()
        flush(view)
        func first(_ e: Element) -> Element? { e.kind == .scroll ? e : e.children.lazy.compactMap(first).first }
        let scroll = try XCTUnwrap(first(view.runtime.root))
        XCTAssertEqual(view.rustPage?.isLive == true, rust)
        try body(view, scroll) { view.rustPage?.firstVisibleRow()?.place }
    }

    private func flush(_ view: LoomView) {
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
    }

    private func pull(_ view: LoomView, _ scroll: Element, by distance: CGFloat, atEnd: Bool = false) {
        let edge = atEnd ? scroll.maxScrollOffset : 0
        view.layerScrollMotion.place(scroll, edge + distance)
        flush(view)
        XCTAssertEqual(scroll.overscroll, distance)
    }

    func testAFreshListFollowsAPullAtItsTop() throws {
        try withList(rows: 300) { view, scroll, place in
            let rest = try XCTUnwrap(place())
            for distance in [-2, -40, -182, -15, 0] as [CGFloat] {
                pull(view, scroll, by: distance)
                XCTAssertEqual(try XCTUnwrap(place()), rest - distance, "\(distance)")
            }
        }
    }

    func testAListOpenedAtItsEndFollowsAPullThere() throws {
        try withList(rows: 300, opensAtEnd: true) { view, scroll, place in
            XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
            XCTAssertGreaterThan(scroll.scrollOffset.y, 1000)
            let rest = try XCTUnwrap(place())
            for distance in [2, 40, 182, 15, 0] as [CGFloat] {
                pull(view, scroll, by: distance, atEnd: true)
                XCTAssertEqual(try XCTUnwrap(place()), rest - distance, "\(distance)")
            }
        }
    }

    func testAListShorterThanItsWindowFollowsAPullBothWays() throws {
        try withList(rows: 3) { view, scroll, place in
            XCTAssertEqual(scroll.maxScrollOffset, 0)
            let rest = try XCTUnwrap(place())
            for distance in [-40, 40, -7, 0] as [CGFloat] {
                pull(view, scroll, by: distance)
                XCTAssertEqual(try XCTUnwrap(place()), rest - distance, "\(distance)")
            }
        }
    }

    func testAPullThatGoesOverIntoAScrollEndsWhereTheScrollEnds() throws {
        try withList(rows: 300) { view, scroll, place in
            pull(view, scroll, by: -40)
            for offset in [10, 300, 25] as [CGFloat] {
                view.layerScrollMotion.place(scroll, offset)
                flush(view)
                let row = try XCTUnwrap(view.rustPage?.firstVisibleRow())
                let above = (0 ..< row.index).reduce(CGFloat(0)) { $0 + CGFloat(30 + $1 % 7 * 5) }
                XCTAssertEqual(row.place, above - offset, accuracy: 0.01, "\(offset)")
            }
        }
    }
}
#endif
