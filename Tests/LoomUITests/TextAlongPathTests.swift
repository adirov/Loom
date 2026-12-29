import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextAlongPathTests: XCTestCase {
    override func tearDown() {
        TextLayer.reducesMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        super.tearDown()
    }

    func render(_ source: String) throws -> (LoomView, NSWindow, TextLayer) {
        let view = try loomView(source, width: 400, height: 400, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window, try XCTUnwrap(textLayers(in: view.rustPage?.shownContent).first))
    }

    private func textLayers(in layer: CALayer?) -> [TextLayer] { [layer as? TextLayer].compactMap { $0 } + (layer?.sublayers ?? []).flatMap { textLayers(in: $0) } }

    func testRoundedRectPathWalksThePerimeterClockwise() {
        let path = LoomRoundedRectPath(rect: CGRect(x: 0, y: 0, width: 284, height: 316), radius: 34)
        let straight: CGFloat = 2 * (284 - 68) + 2 * (316 - 68)
        let arcs: CGFloat = 2 * CGFloat.pi * 34
        XCTAssertEqual(path.length, straight + arcs, accuracy: 0.001)
        let start = path.point(at: 0)
        XCTAssertEqual(start.point.x, 34, accuracy: 0.001)
        XCTAssertEqual(start.point.y, 0, accuracy: 0.001)
        let quarter: CGFloat = CGFloat.pi * 17 / 2
        let corner = path.point(at: 216 + quarter)
        XCTAssertEqual(corner.angle, .pi / 4, accuracy: 0.001)
        let diagonal: CGFloat = 34 * sin(CGFloat.pi / 4)
        XCTAssertEqual(corner.point.x, 250 + diagonal, accuracy: 0.001)
        XCTAssertEqual(corner.point.y, 34 - diagonal, accuracy: 0.001)
        let right = path.point(at: 216 + quarter * 2 + 10)
        XCTAssertEqual(right.point.x, 284, accuracy: 0.001)
        XCTAssertEqual(right.point.y, 44, accuracy: 0.001)
        let wrapped = path.point(at: path.length + 5)
        XCTAssertEqual(wrapped.point.x, 39, accuracy: 0.001)
        let behind = path.point(at: -5)
        let back: CGFloat = 34 - 34 * sin(CGFloat(5) / 34)
        XCTAssertEqual(behind.point.x, back, accuracy: 0.01)
    }

    func testClustersSitOnThePathAtTheirShapedAdvances() throws {
        TextLayer.reducesMotion = { true }
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("office · WiW ffi").font(size: 15).id("ring").alongPath(rect: [10, 10, 284, 316], radius: 34, offset: 40)
        }
        """)
        let letters = try XCTUnwrap(layer.pathLetters)
        let box = try XCTUnwrap(layer.box)
        let path = LoomRoundedRectPath(rect: CGRect(x: 10, y: 10, width: 284, height: 316), radius: 34)
        let pens = TextPathLetters.pens(box)
        XCTAssertGreaterThan(letters.clusters.count, 8)
        let distances = letters.clusters.map(\.distance)
        XCTAssertEqual(distances, distances.sorted())
        let expected = pens.values.map { $0.x + $0.advance / 2 }.sorted()
        for d in distances { XCTAssertTrue(expected.contains { abs($0 - d) < 0.001 }) }
        for c in letters.clusters {
            let at = path.point(at: c.distance + 40)
            XCTAssertEqual(c.layer.position.x, at.point.x, accuracy: 0.001)
            XCTAssertEqual(c.layer.position.y, at.point.y, accuracy: 0.001)
            XCTAssertEqual(atan2(c.layer.transform.m12, c.layer.transform.m11), at.angle > .pi ? at.angle - 2 * .pi : at.angle, accuracy: 0.001)
            XCTAssertNil(c.layer.animation(forKey: TextPathLetters.animationKey))
        }
        XCTAssertEqual(layer.glyphs?.opacity, 0)
        _ = window
    }

    func testArabicKeepsShapedAdvances() throws {
        TextLayer.reducesMotion = { true }
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("مرحبا بالعالم").font(size: 15).id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34)
        }
        """)
        let letters = try XCTUnwrap(layer.pathLetters)
        let gaps = zip(letters.clusters.map(\.distance).sorted().dropFirst(), letters.clusters.map(\.distance).sorted()).map { $0 - $1 }
        XCTAssertGreaterThan(letters.clusters.count, 8)
        XCTAssertGreaterThan((gaps.max() ?? 0) - (gaps.min() ?? 0), 1)
        _ = window
    }

    func testSpeedRunsOnTheRenderServerFromEachClustersDistance() throws {
        TextLayer.reducesMotion = { false }
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, speed: 18)
        }
        """)
        let letters = try XCTUnwrap(layer.pathLetters)
        let path = LoomRoundedRectPath(rect: CGRect(x: 0, y: 0, width: 284, height: 316), radius: 34)
        for c in letters.clusters {
            let move = try XCTUnwrap(c.layer.animation(forKey: TextPathLetters.animationKey) as? CAKeyframeAnimation)
            XCTAssertEqual(move.duration, CFTimeInterval(path.length / 18), accuracy: 0.0001)
            XCTAssertEqual(move.timeOffset, CFTimeInterval(c.distance / 18), accuracy: 0.0001)
            XCTAssertEqual(move.repeatCount, .infinity)
            XCTAssertNotNil(c.layer.animation(forKey: TextPathLetters.animationKey + ".rotation"))
        }
        _ = window
    }

    func testTextWithoutAlongPathMakesNoPathLayers() throws {
        let view = try loomView("ZStack { Text(\"plain\").id(\"ring\") }", width: 400, height: 400, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        XCTAssertEqual(view.renderedTextSnapshot().matches("plain").count, 1)
        XCTAssertTrue(textLayers(in: try XCTUnwrap(view.rustPage?.shownContent)).allSatisfy { $0.pathLetters == nil })
        _ = window
    }

    func testCentreAnchorRepeatAndTrackingPlaceCopiesAroundTheRing() throws {
        TextLayer.reducesMotion = { true }
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).monospaced().id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, offset: 108, anchor: "center", repeat: 2, tracking: 3)
        }
        """)
        let letters = try XCTUnwrap(layer.pathLetters)
        let box = try XCTUnwrap(layer.box)
        let path = LoomRoundedRectPath(rect: CGRect(x: 0, y: 0, width: 284, height: 316), radius: 34)
        let first = letters.clusters.filter { $0.copy == 0 }
        let second = letters.clusters.filter { $0.copy == 1 }
        XCTAssertEqual(first.count, 8)
        XCTAssertEqual(second.count, 8)
        let sorted = first.map(\.distance).sorted()
        let pens = TextPathLetters.pens(box).values.map { $0.x + $0.advance / 2 }.sorted()
        XCTAssertEqual(sorted[0], pens[0] + 1.5, accuracy: 0.001)
        for c in second {
            let at = path.point(at: c.distance + 108 + path.length / 2)
            XCTAssertEqual(c.layer.position.x, at.point.x, accuracy: 0.001)
            XCTAssertEqual(c.layer.position.y, at.point.y, accuracy: 0.001)
        }
        let topCentre = try XCTUnwrap(first.min { $0.distance < $1.distance })
        XCTAssertEqual(topCentre.layer.position.x, 142 + topCentre.distance, accuracy: 0.001)
        let (_, baselineWindow, baselineLayer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).monospaced().id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, offset: 108, repeat: 2, tracking: 3)
        }
        """)
        let baseline = try XCTUnwrap(baselineLayer.pathLetters?.clusters.filter { $0.copy == 0 }.min { $0.distance < $1.distance })
        let lineBox = box.size.height / CGFloat(box.lines.count)
        let centredDrop = topCentre.layer.anchorPoint.y * topCentre.layer.bounds.height
        let baselineDrop = baseline.layer.anchorPoint.y * baseline.layer.bounds.height
        XCTAssertEqual(centredDrop - baselineDrop, lineBox / 2 - box.origins[0].y, accuracy: 0.001)
        _ = baselineWindow
        _ = window
    }

    func testRebuildKeepsTheDistanceAlreadyTravelled() throws {
        TextLayer.reducesMotion = { false }
        let (view, window, layer) = try render("""
        state tint = "#000000"
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).color(tint).id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, speed: 18)
        }
        on recolor() { tint = "#FF0000" }
        """)
        let old = try XCTUnwrap(layer.pathLetters)
        let spec = try XCTUnwrap(old.placed)
        Thread.sleep(forTimeInterval: 0.3)
        let travelled = try XCTUnwrap(old.travelled(spec))
        XCTAssertGreaterThan(travelled, 18 * 0.25)
        view.runtime.handle("recolor", [])
        view.updateNow()
        let rebuilt = try XCTUnwrap(layer.pathLetters)
        XCTAssertFalse(rebuilt === old)
        XCTAssertGreaterThanOrEqual(rebuilt.carried, travelled)
        XCTAssertLessThan(rebuilt.carried, travelled + 18)
        let move = try XCTUnwrap(rebuilt.clusters[0].layer.animation(forKey: TextPathLetters.animationKey))
        XCTAssertEqual(move.timeOffset, CFTimeInterval((rebuilt.clusters[0].distance + rebuilt.carried) / 18), accuracy: 0.0001)
        _ = window
    }

    func testAnimationsStartOnTheLayersOwnClock() throws {
        TextLayer.reducesMotion = { false }
        let (view, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("AB").id("ring").alongPath(rect: [0, 0, 100, 100], speed: 10)
        }
        """)
        let letters = try XCTUnwrap(layer.pathLetters)
        let move = try XCTUnwrap(letters.clusters[0].layer.animation(forKey: TextPathLetters.animationKey))
        let local = letters.container.convertTime(CACurrentMediaTime(), from: nil)
        XCTAssertEqual(move.beginTime, local, accuracy: 0.5)
        XCTAssertTrue(LoomView.repeatsForever(letters.clusters[0].layer))
        _ = (view, window)
    }

    func testTextStaysVisibleWhenThePathLettersCannotBeBuilt() throws {
        TextLayer.reducesMotion = { true }
        let long = String(repeating: "abcdefghij", count: 210)
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("\(long)").id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34)
        }
        """)
        XCTAssertNil(layer.pathLetters)
        XCTAssertNotEqual(layer.glyphs?.opacity ?? 1, 0)
        _ = window
    }

    func testPausingTheViewStopsTheDistanceAndResumesFromIt() throws {
        TextLayer.reducesMotion = { false }
        let (view, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR").id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, speed: 18)
        }
        """)
        let letters = try XCTUnwrap(layer.pathLetters)
        let spec = try XCTUnwrap(letters.placed)
        let root = try XCTUnwrap(view.layer)
        root.pauseAnimations()
        let paused = try XCTUnwrap(letters.travelled(spec))
        Thread.sleep(forTimeInterval: 0.3)
        XCTAssertEqual(try XCTUnwrap(letters.travelled(spec)), paused, accuracy: 0.01)
        root.resumeAnimations()
        XCTAssertEqual(try XCTUnwrap(letters.travelled(spec)), paused, accuracy: 0.5)
        _ = window
    }

    func testAnAbsurdPathRectFallsBackToTheBounds() throws {
        TextLayer.reducesMotion = { false }
        let (view, _, layer) = try render("""
        state width = 100.0
        ZStack(alignment: .topLeading) {
            Text("around").id("ring").frame(width: 200, height: 100).alongPath(rect: [0, 0, width, 100], speed: 20)
        }
        """)
        view.runtime.set("width", .double(1e300))
        view.updateNow()
        let letters = try XCTUnwrap(layer.pathLetters)
        XCTAssertFalse(letters.clusters.isEmpty)
        XCTAssertTrue(letters.clusters.allSatisfy { $0.layer.position.x.isFinite && $0.layer.position.x <= 200 })
    }
}
