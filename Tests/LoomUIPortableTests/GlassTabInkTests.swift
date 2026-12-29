import XCTest
@testable import LoomCore
@testable import LoomUI

final class GlassTabInkTests: XCTestCase {
    private func check(_ matrix: [Double], _ rows: [[Double]], file: StaticString = #filePath, line: UInt = #line) {
        for (row, expected) in rows.enumerated() {
            for (column, value) in zip([0, 1, 2, 4], expected) { XCTAssertEqual(matrix[row * 5 + column], value, accuracy: 1e-4, "\(row) \(column)", file: file, line: line) }
        }
    }

    func testSelectedInkFollowsTheAccentAsOniOS() {
        let blue = [36, 129, 204].map { Double($0) / 255 }
        check(GlassTabInk.selected(blue, dark: false), [[0.2067, 0.0682, 0.0276, -0.1613], [0.1564, 0.1782, 0.0364, 0.1349], [0.1869, 0.1075, 0.1318, 0.3738]])
        check(GlassTabInk.selected(blue, dark: true), [[0.1517, 0.2274, 0.3597, 0.1412], [0.0635, 0.3157, 0.3597, 0.5059], [0.0635, 0.2274, 0.4479, 0.8]])
        check(GlassTabInk.selected([1, 0, 0], dark: false), [[0, 0.15, 0.15, 0.7], [0, 0.075, 0.075, -0.15], [0, 0.075, 0.075, -0.15]])
        check(GlassTabInk.selected([1, 0, 0], dark: true), [[0.5, 0, 0, 1], [0.5, 0, 0, 0], [0.5, 0, 0, 0]])
    }

    func testGreyAccentsUseTheNeutralInk() {
        XCTAssertEqual(GlassTabInk.selected([0, 0, 0], dark: false), GlassTabInk.neutral(dark: false))
        XCTAssertEqual(GlassTabInk.selected([1, 1, 1], dark: true), GlassTabInk.neutral(dark: true))
        check(GlassTabInk.neutral(dark: false), [[0.3125, 0, 0, -0.25], [0, 0.3125, 0, -0.25], [0, 0, 0.3125, -0.25]])
        check(GlassTabInk.neutral(dark: true), [[0.3125, 0, 0, 0.9375]])
    }

    func testInkStartsAsTheIconsOwnColor() {
        let ink = GlassTabInk.neutral(dark: false)
        check(GlassTabInk.blend(ink, from: [0.2, 0.4, 0.6], by: 0), [[0, 0, 0, 0.2], [0, 0, 0, 0.4], [0, 0, 0, 0.6]])
        XCTAssertEqual(GlassTabInk.blend(ink, from: [0.2, 0.4, 0.6], by: 1), ink)
        check(GlassTabInk.blend(ink, from: [0.2, 0.4, 0.6], by: 0.5), [[0.15625, 0, 0, -0.025]])
    }

    func testOverlappingTabsMatchTheiOSBar() {
        let layout = LoomTabGroupLayout(size: CGSize(width: 360, height: 62), count: 5, scale: 4, overlap: 8.25)
        XCTAssertEqual(layout.itemFrames.map(\.midX), [42.5, 111.25, 180, 248.75, 317.5])
        XCTAssertEqual(layout.itemFrames.map(\.width), [77, 77, 77, 77, 77])
    }
}

final class TabInkMaskTests: XCTestCase {
    private final class Layer: TabInkLayer {
        weak var superlayer: Layer?
        var sublayers: [Layer]?
        var bounds = CGRect(x: 0, y: 0, width: 10, height: 20)
        var position = CGPoint.zero
        var isHidden = false
        var opacity: Float = 1
        var shownContents: AnyObject?
        var contentsRect = CGRect(x: 0, y: 0, width: 1, height: 1)
        var animatesGlass = false
    }

    private let canvas = CGRect(x: -10.5, y: 40, width: 120, height: 50)
    private let highlight = CGRect(x: 4, y: 38, width: 60, height: 16)

    private func plan(radius: Double = 20, scale: CGFloat = 2) -> TabInkMaskPlan {
        TabInkMaskPlan(canvas: canvas, capture: LoomCaptureCanvas(width: 240, height: 100, scale: scale), highlight: (highlight, radius))
    }

    func testBothPassesShareLocalGeometryAndOnlyTheOutsideCutsOutTheOutline() throws {
        let layout = plan()
        XCTAssertEqual(layout.outline, CGRect(x: 14.5, y: -2, width: 60, height: 16))
        XCTAssertEqual(layout.corner, CGSize(width: 20, height: 8))
        XCTAssertEqual(plan(radius: 40).corner, CGSize(width: 30, height: 8))
        let copy = layout.placement(frame: CGRect(x: 8, y: 42.5, width: 15, height: 10), bounds: Layer().bounds)
        XCTAssertEqual(copy.position, CGPoint(x: 18.5, y: 2.5))
        XCTAssertEqual(copy.scale, CGSize(width: 1.5, height: 0.5))
        let pair = try XCTUnwrap(layout.masks { pass, outer in
            XCTAssertEqual(outer, pass == .inside ? nil : CGRect(origin: .zero, size: self.canvas.size))
            return pass
        })
        XCTAssertEqual(pair.inside, .inside)
        XCTAssertEqual(pair.outside, .outside)
    }

    func testReuseRequiresMatchingGeometryAndTwoSuccessfulStationaryPasses() {
        var cache = TabInkMaskCache<Int>()
        var draws = 0
        func draw(_ layout: TabInkMaskPlan, active: Bool = false, fail: Bool = false) -> Int? {
            cache.resolve(layout, signature: 1, active: active) {
                layout.masks { pass, _ in
                    draws += 1
                    return fail && pass == .outside ? nil : draws
                }
            }?.outside
        }
        XCTAssertEqual(draw(plan()), 2)
        XCTAssertEqual(draw(plan()), 2)
        XCTAssertEqual(draw(plan(radius: 4)), 4)
        XCTAssertEqual(draw(plan(radius: 4, scale: 1)), 6)
        XCTAssertEqual(draw(plan(), active: true), 8)
        XCTAssertEqual(draw(plan(), active: true), 10)
        XCTAssertEqual(draw(plan()), 12)
        XCTAssertEqual(draw(plan()), 12)
        XCTAssertNil(draw(plan(radius: 5), fail: true))
        XCTAssertEqual(draw(plan()), 16)
    }

    func testSnapshotTracksBoundsDescendantsAndAncestorsAndSkipsEmptyIcons() {
        let root = Layer(), parent = Layer(), icon = Layer(), child = Layer(), empty = Layer()
        parent.superlayer = root
        icon.superlayer = parent
        icon.sublayers = [child]
        child.superlayer = icon
        empty.bounds.size.width = 0
        root.animatesGlass = true
        var frames = 0, observed = 0
        func snapshot() -> TabInkSnapshot<Layer> {
            TabInkSnapshot([empty, icon], root: root, frame: { _ in frames += 1; return self.highlight }, observe: { _ in observed += 1 })
        }
        let start = snapshot()
        XCTAssertEqual(start.icons.count, 1)
        XCTAssertTrue(start.icons.first?.layer === icon)
        XCTAssertEqual(frames, 1)
        XCTAssertEqual(observed, 2)
        XCTAssertFalse(start.active)
        icon.bounds.size.height = 10
        let resized = snapshot()
        XCTAssertNotEqual(resized.signature, start.signature)
        icon.bounds.origin.x = 1
        let moved = snapshot()
        XCTAssertNotEqual(moved.signature, resized.signature)
        child.position.y = 2
        XCTAssertNotEqual(snapshot().signature, moved.signature)
        child.animatesGlass = true
        let active = snapshot()
        XCTAssertTrue(active.active)
        child.animatesGlass = false
        parent.animatesGlass = true
        XCTAssertTrue(snapshot().active)
        parent.animatesGlass = false
        XCTAssertFalse(snapshot().active)
        XCTAssertNotEqual(snapshot().signature, active.signature)
    }
}
