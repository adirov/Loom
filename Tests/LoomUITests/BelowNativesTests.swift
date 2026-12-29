import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class BelowNativesTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomView {
        let view = try loomView(source, width: 300, height: 200, trust: .app)
        view.backgroundToken = "clear"
        view.media = { _, _ in EmptyControl() }
        keepWindow(view, deferred: true)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private let scene = """
    state under = true
    ZStack(alignment: .topLeading) {
        Rect().background("#336699").fillWidth().fillHeight().belowNatives(under).id("backdrop")
        Media("box").frame(width: 100, height: 80).margin(leading: 20, top: 30).id("video")
        Rect().background("#ff0000").frame(width: 40, height: 40).margin(leading: 150, top: 50).id("over")
    }
    """

    private func layer(_ view: LoomView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer)
    }

    func testABelowNativesViewDrawsInAPlaneUnderTheHostedNativeViews() throws {
        let view = try makeView(scene)
        let below = try XCTUnwrap(view.belowView)
        XCTAssertTrue(below.superview === view)
        XCTAssertTrue(view.subviews.first === below)
        XCTAssertEqual(below.layer?.zPosition, LoomView.belowPlaneZ)
        XCTAssertLessThan(LoomView.belowPlaneZ, -2)

        let backdrop = try layer(view, "backdrop")
        XCTAssertTrue(LoomLayerOrder.reaches(backdrop, below.content))
        XCTAssertEqual(backdrop.convert(backdrop.bounds, to: below.content), CGRect(x: 0, y: 0, width: 300, height: 200))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "backdrop"))), CGRect(x: 0, y: 0, width: 300, height: 200))

        let over = try layer(view, "over")
        XCTAssertTrue(LoomLayerOrder.reaches(over, view.content))
        XCTAssertFalse(LoomLayerOrder.reaches(over, below.content))

        let native = try XCTUnwrap(view.subviews.first { $0 !== below && $0.frame.size == CGSize(width: 100, height: 80) })
        XCTAssertEqual(native.frame.origin, CGPoint(x: 20, y: 30))
        XCTAssertEqual(native.layer?.zPosition ?? 0, 0)
    }

    func testTheBelowPlaneStaysUnderNativesThatAreSunkBelowTheDocument() throws {
        let view = try makeView(scene)
        let below = try XCTUnwrap(view.belowView)
        let native = try XCTUnwrap(view.subviews.first { $0 !== below && $0.frame.size == CGSize(width: 100, height: 80) })
        native.wantsLayer = true
        native.layer?.zPosition = -2
        let belowZ = try XCTUnwrap(below.layer?.zPosition)
        XCTAssertLessThan(belowZ, try XCTUnwrap(native.layer?.zPosition))
        XCTAssertLessThan(belowZ, view.content.zPosition)
    }

    func testHostedLayerDepthSinksItsView() {
        let view = LoomLayerView(SimpleLayer())
        XCTAssertFalse(DesktopStage.isSunk(view))
        view.hosted.zPosition = -1
        XCTAssertTrue(DesktopStage.isSunk(view))
    }

    func testTheBelowPlaneDrawsUnderASubviewTheHostAttachedAboveTheDocument() throws {
        let view = try makeView("""
        ZStack(alignment: .topLeading) {
            Rect().background("#336699").frame(width: 120, height: 60).belowNatives().id("underlay")
            Rect().background("#ff0000").frame(width: 20, height: 20).id("over")
        }
        """)
        let hosted = NSView(frame: NSRect(x: 10, y: 10, width: 100, height: 40))
        hosted.wantsLayer = true
        hosted.layer?.zPosition = 1
        view.addSubview(hosted)
        view.updateNow()
        CATransaction.flush()
        let below = try XCTUnwrap(view.belowView)
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "underlay"), below.content))
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "over"), view.content))
        let belowZ = try XCTUnwrap(below.layer?.zPosition)
        XCTAssertLessThan(belowZ, try XCTUnwrap(hosted.layer?.zPosition))
        XCTAssertLessThan(belowZ, view.content.zPosition)
        let siblings = try XCTUnwrap(view.layer?.sublayers)
        let belowIndex = try XCTUnwrap(siblings.firstIndex { $0 === below.layer })
        let hostedIndex = try XCTUnwrap(siblings.firstIndex { $0 === hosted.layer })
        XCTAssertLessThan(belowIndex, hostedIndex)
    }

    func testClicksOverTheBelowPlaneReachTheLoomView() throws {
        let view = try makeView(scene)
        XCTAssertTrue(view.hitTest(CGPoint(x: 250, y: 150)) === view)
        let below = try XCTUnwrap(view.belowView)
        XCTAssertNil(below.hitTest(CGPoint(x: 250, y: 150)))
        XCTAssertFalse(below.isAccessibilityElement())
    }

    func testTheConditionMovesTheSubtreeBetweenThePlanes() throws {
        let view = try makeView(scene)
        view.runtime.set("under", .bool(false))
        view.updateNow()
        CATransaction.flush()
        let drawn = try layer(view, "backdrop")
        XCTAssertTrue(LoomLayerOrder.reaches(drawn, view.content))
        XCTAssertNil(view.belowView)
        XCTAssertTrue(view.renderer.lowered.isEmpty)
        XCTAssertFalse(view.renderer.hostsLeaveTheirTree)

        view.runtime.set("under", .bool(true))
        view.updateNow()
        CATransaction.flush()
        let below = try XCTUnwrap(view.belowView)
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "backdrop"), below.content))
        XCTAssertEqual(view.renderer.lowered.count, 1)
        XCTAssertTrue(view.renderer.hostsLeaveTheirTree)
    }

    func testADocumentWithoutTheModifierPaysNothing() throws {
        let view = try makeView("""
        ZStack(alignment: .topLeading) {
            Rect().background("#336699").fillWidth().fillHeight().id("backdrop")
            Media("box").frame(width: 100, height: 80).id("video")
        }
        """)
        XCTAssertNil(view.belowView)
        XCTAssertTrue(view.renderer.lowered.isEmpty)
        XCTAssertFalse(view.subviews.contains { ($0 as? LoomRaisedView)?.plane == .below })
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "backdrop"), view.content))
    }

    func testTheModifierIsIgnoredInsideAScrollView() throws {
        let view = try makeView("""
        ScrollView {
            VStack(spacing: 0) {
                for i in range(30) { Rect().background("#336699").frame(height: 40).fillWidth().belowNatives().id("row\\(i)") }
            }
        }
        """)
        XCTAssertNil(view.belowView)
        XCTAssertTrue(view.renderer.lowered.isEmpty)
    }

    func testAnAboveNativesViewKeepsItsPlaneWhenBothAreSet() throws {
        let view = try makeView("""
        ZStack(alignment: .topLeading) {
            Rect().background("#336699").frame(width: 50, height: 50).aboveNatives().belowNatives().id("both")
            Media("box").frame(width: 100, height: 80).id("video")
        }
        """)
        XCTAssertNil(view.belowView)
        XCTAssertNotNil(view.raisedView)
    }

    func testSwitchingDirectlyBetweenPlanesReleasesTheOldAnchor() throws {
        let view = try makeView("""
        state above = true
        Rect().frame(width: 30, height: 20).background(.accent).aboveNatives(above).belowNatives().id("moving")
        """)
        for above in [false, true, false] {
            view.runtime.set("above", .bool(above))
            view.updateNow()
            XCTAssertEqual(view.renderer.raised.count, above ? 1 : 0)
            XCTAssertEqual(view.renderer.lowered.count, above ? 0 : 1)
            XCTAssertTrue(view.renderer.hostsLeaveTheirTree)
            let plane = try XCTUnwrap(above ? view.raisedView?.content : view.belowView?.content)
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "moving"), plane))
        }
    }

    func testTheSnapshotDrawsTheBelowPlane() throws {
        let view = try makeView(scene)
        let image = try XCTUnwrap(view.snapshotImage(scale: 1))
        let width = image.width
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: image.height))
        let data = try XCTUnwrap(ctx.makeImage()?.dataProvider?.data) as Data
        let x = width * 5 / 6
        let y = image.height / 6
        let offset = y * ctx.bytesPerRow + x * 4
        XCTAssertEqual(Int(data[offset]), 0x33, accuracy: 3)
        XCTAssertEqual(Int(data[offset + 1]), 0x66, accuracy: 3)
        XCTAssertEqual(Int(data[offset + 2]), 0x99, accuracy: 3)
    }
}
