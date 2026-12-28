import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ChartRendererTests: LoomUITestCase {
    private func mount(_ source: String, state: [String: Value], size: NSSize = NSSize(width: 440, height: 420), theme: LoomTheme = .light) throws -> LoomView {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, theme: theme, initialState: state, frame: NSRect(origin: .zero, size: size))
        keepWindow(view, frame: NSRect(origin: .zero, size: size), deferred: true)
        view.updateNow()
        return view
    }

    func testSkeletonErrorAndCurrencyStatesRenderAndSizeCorrectly() throws {
        let source = """
        state loading = true
        state err = ""
        state x = [1704067200, 1704153600, 1704240000]
        state s = [["id": "y0", "name": "TON", "color": "#3497ED", "values": [1000000000, 2500000000, 1800000000]]]
        VStack(spacing: 0) {
            Chart(type: .stackedBars, series: s, x: x, currency: "TON", rate: 5.5, loading: loading, skeletonSeries: 3, error: err, animated: false).id("chart")
        }
        """
        let view = try mount(source, state: [:])
        let el = try XCTUnwrap(view.element(id: "chart"))
        XCTAssertGreaterThan(el.frame.height, 308)

        view.runtime.set("loading", .bool(false))
        set(view, "err", .string("Unavailable"))
        XCTAssertEqual(el.frame.height, 338)

        set(view, "err", .string(""))
        XCTAssertEqual(el.frame.height, 250)
    }
}
