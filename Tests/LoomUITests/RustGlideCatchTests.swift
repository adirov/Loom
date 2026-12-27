#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
import LoomCore
@_spi(LoomBench) @testable import LoomUI
import XCTest

final class RustGlideCatchTests: XCTestCase {
    private var clock = 100.0

    private func withList(rust: Bool, _ body: (LoomView, Element) throws -> Void) throws {
        let wasOn = LoomRustPage.isOn, old = getenv("TG_RUST_UI").map { String(cString: $0) }
        setenv("TG_RUST_UI", rust ? "1" : "0", 1)
        LoomRustPage.isOn = rust
        defer {
            LoomRustPage.isOn = wasOn
            if let old { setenv("TG_RUST_UI", old, 1) } else { unsetenv("TG_RUST_UI") }
        }
        let rows = Value.list((0 ..< 900).map { .record(["id": .int($0), "height": .int($0 % 40 < 20 ? 30 + $0 % 7 * 5 : 160 + $0 % 11 * 20)]) })
        let source = "state rows = []\nScrollView { List(spacing: 0) { for item in rows key item.id { Rect().fill(.accent).frame(height: item.height).fillWidth() } } }"
        let size = CGSize(width: 300, height: 400)
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: ["rows": rows], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.orderFrontRegardless()
        defer { window.close() }
        view.setGlideReplayClock { [unowned self] in clock }
        view.updateNow()
        flush(view)
        func first(_ e: Element) -> Element? { e.kind == .scroll ? e : e.children.lazy.compactMap(first).first }
        let scroll = try XCTUnwrap(first(view.runtime.root))
        view.scroll(scroll, toOffset: scroll.maxScrollOffset * 0.6, animated: false)
        flush(view)
        XCTAssertEqual(view.rustPage?.isLive == true, rust)
        try body(view, scroll)
    }

    private func flush(_ view: LoomView) {
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
    }

    private func step(_ view: LoomView) {
        clock += 1.0 / 60
        view.stepGlideReplay(1.0 / 60)
        flush(view)
    }

    func testCatchingAGlideKeepsTheRowsWhereACorrectionPutThem() throws {
        try withList(rust: true) { view, scroll in
            var corrections = 0
            for _ in 0 ..< 60 where corrections < 5 {
                XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(scroll, velocity: -3000))
                for _ in 0 ..< 40 {
                    step(view)
                    let glide = view.layerScrollMotion.glide
                    guard glide.owned else { break }
                    guard abs(scroll.scrollOffset.y - glide.lastModel) > 2 else { continue }
                    XCTAssertNil((scroll.renderObject as? ScrollLayer)?.glideTrack)
                    let before = scroll.scrollOffset.y, row = try XCTUnwrap(view.rustPage?.firstVisibleRow())
                    view.layerScrollMotion.stopGlide(touching: true, reason: "test")
                    flush(view)
                    XCTAssertEqual(scroll.scrollOffset.y, before, accuracy: 0.01)
                    let after = try XCTUnwrap(view.rustPage?.firstVisibleRow())
                    XCTAssertEqual(after.index, row.index)
                    XCTAssertEqual(after.place, row.place, accuracy: 0.01)
                    corrections += 1
                    break
                }
            }
            XCTAssertGreaterThan(corrections, 0)
        }
    }

    func testCatchingAGlideOnItsOwnLayerStillAddsTheCorrection() throws {
        try withList(rust: false) { view, scroll in
            XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(scroll, velocity: 3000))
            for _ in 0 ..< 5 { step(view) }
            let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer), track = try XCTUnwrap(layer.glideTrack)
            clock += 1.0 / 120
            let shown = track.offset(at: layer.content.convertTime(clock, from: nil))
            let shift = scroll.scrollOffset.y - view.layerScrollMotion.glide.lastModel
            scroll.scrollOffset.y += 50
            view.layerScrollMotion.stopGlide(touching: true, reason: "test")
            XCTAssertEqual(scroll.scrollOffset.y, shown + shift + 50, accuracy: 0.01)
        }
    }
}
#endif
